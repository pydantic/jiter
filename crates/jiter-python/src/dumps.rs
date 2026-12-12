use std::cell::{Cell, RefCell};
use std::io;
use std::str::FromStr;

use pyo3::exceptions::{PyMemoryError, PyRecursionError, PyRuntimeError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::sync::critical_section::with_critical_section;
use pyo3::types::{PyBool, PyBytes, PyDict, PyFloat, PyInt, PyList, PyString, PyTuple, PyType};
use serde::ser::{Serialize, SerializeMap, SerializeSeq, Serializer};
use serde_json::ser::{CompactFormatter, Formatter, PrettyFormatter};

use jiter::LosslessFloat;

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
) -> PyResult<Bound<'py, PyBytes>> {
    let state = State {
        allow_inf_nan,
        depth: Cell::new(0),
        constant: Cell::new(None),
        error: RefCell::new(None),
    };
    let root = PyValue { value, state: &state };
    let mut buf = Vec::with_capacity(1024);
    let result = if let Some(indent) = indent {
        let mut spaces = Vec::new();
        spaces
            .try_reserve_exact(indent)
            .map_err(|_| PyMemoryError::new_err(format!("cannot allocate an indent of {indent} spaces")))?;
        spaces.resize(indent, b' ');
        let formatter = ConstantFormatter {
            inner: PrettyFormatter::with_indent(&spaces),
            state: &state,
        };
        root.serialize(&mut serde_json::Serializer::with_formatter(&mut buf, formatter))
    } else {
        let formatter = ConstantFormatter {
            inner: CompactFormatter,
            state: &state,
        };
        root.serialize(&mut serde_json::Serializer::with_formatter(&mut buf, formatter))
    };
    match result {
        Ok(()) => Ok(PyBytes::new(py, &buf)),
        Err(e) => Err(state
            .error
            .take()
            .unwrap_or_else(|| PyValueError::new_err(e.to_string()))),
    }
}

struct State {
    allow_inf_nan: bool,
    depth: Cell<usize>,
    /// Text [`ConstantFormatter`] writes in place of the next `null`.
    constant: Cell<Option<&'static str>>,
    /// The Python exception behind a serde error, which can only carry a message.
    error: RefCell<Option<PyErr>>,
}

impl State {
    fn fail<E: serde::ser::Error>(&self, error: impl Into<PyErr>) -> E {
        *self.error.borrow_mut() = Some(error.into());
        E::custom("python error")
    }

    fn enter<E: serde::ser::Error>(&self) -> Result<(), E> {
        let depth = self.depth.get() + 1;
        if depth > MAX_DEPTH {
            return Err(self.fail(PyRecursionError::new_err(format!(
                "containers nested more than {MAX_DEPTH} deep, or a circular reference"
            ))));
        }
        self.depth.set(depth);
        Ok(())
    }

    fn leave(&self) {
        self.depth.set(self.depth.get() - 1);
    }

    /// The JSON constant for a non-finite float, or the `ValueError` raised when they are not allowed.
    fn inf_nan<E: serde::ser::Error>(&self, value: f64) -> Result<&'static str, E> {
        if !self.allow_inf_nan {
            let repr = if value.is_nan() {
                "nan".to_owned()
            } else {
                value.to_string()
            };
            let msg = format!("Out of range float values are not JSON compliant: {repr}");
            Err(self.fail(PyValueError::new_err(msg)))
        } else if value.is_nan() {
            Ok("NaN")
        } else if value > 0.0 {
            Ok("Infinity")
        } else {
            Ok("-Infinity")
        }
    }

    fn serialize_float<S: Serializer>(&self, value: f64, serializer: S) -> Result<S::Ok, S::Error> {
        if !value.is_finite() {
            self.constant.set(Some(self.inf_nan(value)?));
        }
        serializer.serialize_f64(value)
    }

    /// Write the text of a number unchanged, so big ints and long decimals keep every digit.
    fn serialize_number<S: Serializer>(&self, number: &str, serializer: S) -> Result<S::Ok, S::Error> {
        match serde_json::Number::from_str(number) {
            Ok(number) => number.serialize(serializer),
            Err(_) => match number {
                "NaN" => self.serialize_float(f64::NAN, serializer),
                "Infinity" => self.serialize_float(f64::INFINITY, serializer),
                "-Infinity" => self.serialize_float(f64::NEG_INFINITY, serializer),
                _ => Err(self.fail(PyValueError::new_err(format!("{number:?} is not a JSON number")))),
            },
        }
    }
}

struct PyValue<'a, 'py> {
    value: &'a Bound<'py, PyAny>,
    state: &'a State,
}

impl Serialize for PyValue<'_, '_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let Self { value, state } = *self;
        let py = value.py();
        if value.is_none() {
            serializer.serialize_unit()
        } else if let Ok(b) = value.cast::<PyBool>() {
            serializer.serialize_bool(b.is_true())
        } else if let Ok(s) = value.cast::<PyString>() {
            serializer.serialize_str(s.to_str().map_err(|e| state.fail(e))?)
        } else if let Ok(int) = value.cast::<PyInt>() {
            if let Ok(i) = int.extract::<i64>() {
                serializer.serialize_i64(i)
            } else {
                let repr = int_repr(int).map_err(|e| state.fail(e))?;
                state.serialize_number(&repr, serializer)
            }
        } else if let Ok(float) = value.cast::<PyFloat>() {
            state.serialize_float(float.value(), serializer)
        } else if let Ok(list) = value.cast::<PyList>() {
            self.serialize_seq(list.iter(), serializer)
        } else if let Ok(tuple) = value.cast::<PyTuple>() {
            self.serialize_seq(tuple.iter(), serializer)
        } else if let Ok(dict) = value.cast::<PyDict>() {
            self.serialize_dict(dict, serializer)
        } else if value.is_instance_of::<LosslessFloat>() {
            let s = value.str().map_err(|e| state.fail(e))?;
            state.serialize_number(s.to_str().map_err(|e| state.fail(e))?, serializer)
        } else if value
            .is_instance(decimal_type(py).map_err(|e| state.fail(e))?)
            .map_err(|e| state.fail(e))?
        {
            let s = decimal_str(value).map_err(|e| state.fail(e))?;
            state.serialize_number(&s, serializer)
        } else {
            let type_name = value.get_type().name().map_err(|e| state.fail(e))?;
            let msg = format!("Object of type {type_name} is not JSON serializable");
            Err(state.fail(PyTypeError::new_err(msg)))
        }
    }
}

impl<'py> PyValue<'_, 'py> {
    fn serialize_seq<S: Serializer>(
        &self,
        items: impl Iterator<Item = Bound<'py, PyAny>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let state = self.state;
        state.enter()?;
        let mut seq = serializer.serialize_seq(None)?;
        for item in items {
            seq.serialize_element(&PyValue { value: &item, state })?;
        }
        state.leave();
        seq.end()
    }

    fn serialize_dict<S: Serializer>(&self, dict: &Bound<'py, PyDict>, serializer: S) -> Result<S::Ok, S::Error> {
        let state = self.state;
        state.enter()?;
        let map = with_critical_section(dict, || {
            let len = dict.len();
            let mut map = serializer.serialize_map(Some(len))?;
            let mut entries = dict.iter();
            for _ in 0..len {
                if dict.len() != len {
                    let msg = "dictionary changed size during iteration";
                    return Err(state.fail(PyRuntimeError::new_err(msg)));
                }
                let Some((key, value)) = entries.next() else {
                    let msg = "dictionary keys changed during iteration";
                    return Err(state.fail(PyRuntimeError::new_err(msg)));
                };
                if let Ok(s) = key.cast::<PyString>() {
                    map.serialize_key(s.to_str().map_err(|e| state.fail(e))?)?;
                } else if key.is_none() {
                    map.serialize_key("null")?;
                } else if let Ok(b) = key.cast::<PyBool>() {
                    map.serialize_key(if b.is_true() { "true" } else { "false" })?;
                } else if let Ok(int) = key.cast::<PyInt>() {
                    map.serialize_key(&int_repr(int).map_err(|e| state.fail(e))?)?;
                } else if let Ok(float) = key.cast::<PyFloat>() {
                    let float = float.value();
                    if float.is_finite() {
                        map.serialize_key(&float)?;
                    } else {
                        map.serialize_key(state.inf_nan(float)?)?;
                    }
                } else {
                    let type_name = key.get_type().name().map_err(|e| state.fail(e))?;
                    let msg = format!("keys must be str, int, float, bool or None, not {type_name}");
                    return Err(state.fail(PyTypeError::new_err(msg)));
                }
                map.serialize_value(&PyValue { value: &value, state })?;
            }
            Ok(map)
        })?;
        state.leave();
        map.end()
    }
}

/// `int.__repr__(value)`, which a subclass overriding `__repr__` or `__str__` does not change.
fn int_repr(int: &Bound<'_, PyInt>) -> PyResult<String> {
    int.py()
        .get_type::<PyInt>()
        .call_method1(pyo3::intern!(int.py(), "__repr__"), (int,))?
        .extract()
}

/// `Decimal.__str__(value)`, which a subclass overriding `__str__` does not change.
fn decimal_str(value: &Bound<'_, PyAny>) -> PyResult<String> {
    let py = value.py();
    decimal_type(py)?
        .call_method1(pyo3::intern!(py, "__str__"), (value,))?
        .extract()
}

fn decimal_type(py: Python<'_>) -> PyResult<&Bound<'_, PyType>> {
    static DECIMAL_TYPE: PyOnceLock<Py<PyType>> = PyOnceLock::new();
    DECIMAL_TYPE.import(py, "decimal", "Decimal")
}

/// Writes [`State::constant`] in place of `null` when it is set, and otherwise formats as `inner`.
///
/// `serde_json` writes a non-finite float by calling `write_null`, which is where `NaN` and `Infinity` go instead.
struct ConstantFormatter<'a, F> {
    inner: F,
    state: &'a State,
}

macro_rules! delegate {
    ($($name:ident($($arg:ident: $ty:ty),*);)*) => {
        $(
            fn $name<W: ?Sized + io::Write>(&mut self, writer: &mut W $(, $arg: $ty)*) -> io::Result<()> {
                self.inner.$name(writer $(, $arg)*)
            }
        )*
    };
}

impl<F: Formatter> Formatter for ConstantFormatter<'_, F> {
    fn write_null<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        match self.state.constant.take() {
            Some(constant) => writer.write_all(constant.as_bytes()),
            None => self.inner.write_null(writer),
        }
    }

    delegate! {
        begin_array();
        end_array();
        begin_array_value(first: bool);
        end_array_value();
        begin_object();
        end_object();
        begin_object_key(first: bool);
        end_object_key();
        begin_object_value();
        end_object_value();
    }
}
