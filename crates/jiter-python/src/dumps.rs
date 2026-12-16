use pyo3::PyTypeInfo;
use pyo3::exceptions::{PyMemoryError, PyRecursionError, PyRuntimeError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::sync::critical_section::with_critical_section;
use pyo3::types::{PyBool, PyBytes, PyDict, PyFloat, PyInt, PyList, PyString, PyTuple, PyType};

use jiter::{JsonFormat, JsonWriter, LosslessFloat};

/// Containers nested deeper than this raise `RecursionError`, the same depth `from_json` accepts.
const MAX_DEPTH: usize = 200;

/// Serialize a Python object to JSON bytes.
///
/// # Arguments
///
/// * `value` - the object to serialize
/// * `indent` - pretty-print with this many spaces per level, `None` for compact output
/// * `allow_inf_nan` - write non-finite floats as `NaN`, `Infinity` and `-Infinity` instead of raising `ValueError`
pub fn to_json<'py>(
    py: Python<'py>,
    value: &Bound<'py, PyAny>,
    indent: Option<usize>,
    allow_inf_nan: bool,
) -> Result<Bound<'py, PyBytes>, PyErr> {
    let mut state = State {
        allow_inf_nan,
        depth: 0,
    };
    let mut buf = Vec::with_capacity(1024);
    if let Some(indent) = indent {
        // an indent that cannot be allocated once cannot be written at any depth
        Vec::<u8>::new()
            .try_reserve_exact(indent)
            .map_err(|_| PyMemoryError::new_err(format!("cannot allocate an indent of {indent} spaces")))?;
        let mut writer = JsonWriter::pretty(&mut buf, indent);
        state.write(value, &mut writer)?;
        writer.finish();
    } else {
        let mut writer = JsonWriter::new(&mut buf);
        state.write(value, &mut writer)?;
        writer.finish();
    }
    Ok(PyBytes::new(py, &buf))
}

struct State {
    allow_inf_nan: bool,
    depth: usize,
}

impl State {
    fn enter(&mut self) -> Result<(), PyErr> {
        if self.depth == MAX_DEPTH {
            return Err(PyRecursionError::new_err(format!(
                "containers nested more than {MAX_DEPTH} deep, or a circular reference"
            )));
        }
        self.depth += 1;
        Ok(())
    }

    fn leave(&mut self) {
        self.depth -= 1;
    }

    /// The JSON constant for a non-finite float, or the `ValueError` raised when they are not allowed.
    fn inf_nan(&self, value: f64) -> Result<&'static str, PyErr> {
        if !self.allow_inf_nan {
            let repr = if value.is_nan() {
                "nan".to_owned()
            } else {
                value.to_string()
            };
            let msg = format!("Out of range float values are not JSON compliant: {repr}");
            Err(PyValueError::new_err(msg))
        } else if value.is_nan() {
            Ok("NaN")
        } else if value > 0.0 {
            Ok("Infinity")
        } else {
            Ok("-Infinity")
        }
    }

    fn write_float<F: JsonFormat>(&self, value: f64, writer: &mut JsonWriter<F>) -> Result<(), PyErr> {
        if value.is_finite() {
            writer.write_f64(value);
        } else {
            writer.write_raw(self.inf_nan(value)?);
        }
        Ok(())
    }

    /// Write the text of a number unchanged, so big ints and long decimals keep every digit.
    fn write_number<F: JsonFormat>(&self, number: &str, writer: &mut JsonWriter<F>) -> Result<(), PyErr> {
        if is_json_number(number.as_bytes()) {
            if number.contains('E') {
                writer.write_raw(&number.replace('E', "e"));
            } else {
                writer.write_raw(number);
            }
            Ok(())
        } else {
            match number {
                "NaN" => self.write_float(f64::NAN, writer),
                "Infinity" => self.write_float(f64::INFINITY, writer),
                "-Infinity" => self.write_float(f64::NEG_INFINITY, writer),
                _ => Err(PyValueError::new_err(format!("{number:?} is not a JSON number"))),
            }
        }
    }

    fn write<F: JsonFormat>(&mut self, value: &Bound<'_, PyAny>, writer: &mut JsonWriter<F>) -> Result<(), PyErr> {
        let py = value.py();
        let ob_type = value.get_type_ptr();
        if ob_type == PyString::type_object_raw(py) {
            // SAFETY: here and below, the object's type is exactly the one cast to
            let s = unsafe { value.cast_unchecked::<PyString>() };
            writer.write_str(s.to_str()?);
        } else if ob_type == PyInt::type_object_raw(py) {
            let int = unsafe { value.cast_unchecked::<PyInt>() };
            self.write_int(int, writer)?;
        } else if ob_type == PyFloat::type_object_raw(py) {
            let float = unsafe { value.cast_unchecked::<PyFloat>() };
            self.write_float(float.value(), writer)?;
        } else if ob_type == PyBool::type_object_raw(py) {
            let b = unsafe { value.cast_unchecked::<PyBool>() };
            writer.write_bool(b.is_true());
        } else if value.is_none() {
            writer.write_null();
        } else if ob_type == PyDict::type_object_raw(py) {
            let dict = unsafe { value.cast_unchecked::<PyDict>() };
            if dict.is_empty() && self.depth < MAX_DEPTH {
                writer.write_raw("{}");
            } else {
                self.write_dict(dict, writer)?;
            }
        } else if ob_type == PyList::type_object_raw(py) {
            let list = unsafe { value.cast_unchecked::<PyList>() };
            if list.is_empty() && self.depth < MAX_DEPTH {
                writer.write_raw("[]");
            } else {
                self.write_seq(list.iter(), writer)?;
            }
        } else if ob_type == PyTuple::type_object_raw(py) {
            let tuple = unsafe { value.cast_unchecked::<PyTuple>() };
            if tuple.is_empty() && self.depth < MAX_DEPTH {
                writer.write_raw("[]");
            } else {
                self.write_seq(tuple.iter(), writer)?;
            }
        } else {
            self.write_other(value, writer)?;
        }
        Ok(())
    }

    /// Write a value whose type is not exactly one of the JSON types: a subclass of one, a
    /// `LosslessFloat` or a `Decimal`.
    #[inline(never)]
    fn write_other<F: JsonFormat>(
        &mut self,
        value: &Bound<'_, PyAny>,
        writer: &mut JsonWriter<F>,
    ) -> Result<(), PyErr> {
        if let Ok(s) = value.cast::<PyString>() {
            writer.write_str(s.to_str()?);
        } else if let Ok(int) = value.cast::<PyInt>() {
            self.write_int(int, writer)?;
        } else if let Ok(list) = value.cast::<PyList>() {
            self.write_seq(list.iter(), writer)?;
        } else if let Ok(tuple) = value.cast::<PyTuple>() {
            self.write_seq(tuple.iter(), writer)?;
        } else if let Ok(dict) = value.cast::<PyDict>() {
            self.write_dict(dict, writer)?;
        } else if let Ok(float) = value.cast::<PyFloat>() {
            self.write_float(float.value(), writer)?;
        } else if value.is_instance_of::<LosslessFloat>() {
            // a `LosslessFloat` may be built from bytes with JSON whitespace around the number
            let text = value.str()?;
            let number = text.to_str()?.trim_matches([' ', '\t', '\n', '\r']);
            self.write_number(number, writer)?;
        } else if value.is_instance(decimal_type(value.py())?)? {
            self.write_number(&decimal_str(value)?, writer)?;
        } else {
            let type_name = value.get_type().name()?;
            let msg = format!("Object of type {type_name} is not JSON serializable");
            return Err(PyTypeError::new_err(msg));
        }
        Ok(())
    }

    fn write_int<F: JsonFormat>(&self, int: &Bound<'_, PyInt>, writer: &mut JsonWriter<F>) -> Result<(), PyErr> {
        if let Ok(i) = int.extract::<i64>() {
            writer.write_i64(i);
            Ok(())
        } else {
            self.write_number(&int_repr(int)?, writer)
        }
    }

    fn write_seq<'py, F: JsonFormat>(
        &mut self,
        items: impl Iterator<Item = Bound<'py, PyAny>>,
        writer: &mut JsonWriter<F>,
    ) -> Result<(), PyErr> {
        self.enter()?;
        writer.start_array();
        for item in items {
            self.write(&item, writer)?;
        }
        writer.end_array();
        self.leave();
        Ok(())
    }

    fn write_dict<F: JsonFormat>(&mut self, dict: &Bound<'_, PyDict>, writer: &mut JsonWriter<F>) -> Result<(), PyErr> {
        self.enter()?;
        writer.start_object();
        with_critical_section(dict, || {
            let len = dict.len();
            let mut entries = dict.iter();
            for _ in 0..len {
                if dict.len() != len {
                    let msg = "dictionary changed size during iteration";
                    return Err(PyRuntimeError::new_err(msg));
                }
                let Some((key, value)) = entries.next() else {
                    let msg = "dictionary keys changed during iteration";
                    return Err(PyRuntimeError::new_err(msg));
                };
                if let Ok(s) = key.cast::<PyString>() {
                    writer.write_key(s.to_str()?);
                } else if key.is_none() {
                    writer.write_key("null");
                } else if let Ok(b) = key.cast::<PyBool>() {
                    writer.write_key(if b.is_true() { "true" } else { "false" });
                } else if let Ok(int) = key.cast::<PyInt>() {
                    if let Ok(i) = int.extract::<i64>() {
                        writer.write_key_i64(i);
                    } else {
                        writer.write_key(&int_repr(int)?);
                    }
                } else if let Ok(float) = key.cast::<PyFloat>() {
                    let float = float.value();
                    if float.is_finite() {
                        writer.write_key_f64(float);
                    } else {
                        writer.write_key(self.inf_nan(float)?);
                    }
                } else {
                    let type_name = key.get_type().name()?;
                    let msg = format!("keys must be str, int, float, bool or None, not {type_name}");
                    return Err(PyTypeError::new_err(msg));
                }
                self.write(&value, writer)?;
            }
            Ok(())
        })?;
        writer.end_object();
        self.leave();
        Ok(())
    }
}

/// Whether `text` is a number as JSON has them: `-`, digits with no leading zero, then optionally a
/// fraction and an exponent.
fn is_json_number(text: &[u8]) -> bool {
    fn digits(text: &[u8]) -> Option<&[u8]> {
        let count = text.iter().take_while(|b| b.is_ascii_digit()).count();
        (count > 0).then(|| &text[count..])
    }

    let text = text.strip_prefix(b"-").unwrap_or(text);
    let rest = match text {
        [b'0', rest @ ..] => Some(rest),
        _ => digits(text),
    };
    let Some(mut rest) = rest else {
        return false;
    };
    if let [b'.', fraction @ ..] = rest {
        match digits(fraction) {
            Some(after) => rest = after,
            None => return false,
        }
    }
    if let [b'e' | b'E', exponent @ ..] = rest {
        let exponent = match exponent {
            [b'+' | b'-', exponent @ ..] => exponent,
            _ => exponent,
        };
        match digits(exponent) {
            Some(after) => rest = after,
            None => return false,
        }
    }
    rest.is_empty()
}

/// `int.__repr__(value)`, which a subclass overriding `__repr__` or `__str__` does not change.
fn int_repr(int: &Bound<'_, PyInt>) -> Result<String, PyErr> {
    int.py()
        .get_type::<PyInt>()
        .call_method1(pyo3::intern!(int.py(), "__repr__"), (int,))?
        .extract()
}

/// `Decimal.__str__(value)`, which a subclass overriding `__str__` does not change.
fn decimal_str(value: &Bound<'_, PyAny>) -> Result<String, PyErr> {
    let py = value.py();
    decimal_type(py)?
        .call_method1(pyo3::intern!(py, "__str__"), (value,))?
        .extract()
}

fn decimal_type(py: Python<'_>) -> Result<&Bound<'_, PyType>, PyErr> {
    static DECIMAL_TYPE: PyOnceLock<Py<PyType>> = PyOnceLock::new();
    DECIMAL_TYPE.import(py, "decimal", "Decimal")
}
