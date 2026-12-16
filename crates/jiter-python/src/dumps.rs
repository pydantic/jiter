use std::rc::Rc;

use pyo3::PyTypeInfo;
use pyo3::exceptions::{PyMemoryError, PyRecursionError, PyRuntimeError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::sync::critical_section::with_critical_section;
use pyo3::types::{
    PyBool, PyBytes, PyDate, PyDateAccess, PyDateTime, PyDelta, PyDeltaAccess, PyDict, PyFloat, PyInt, PyList,
    PyString, PyTime, PyTimeAccess, PyTuple, PyType, PyTzInfoAccess,
};

use jiter::{JsonFormat, JsonWriter, LosslessFloat};

use crate::bytes_buffer::{AllocationError, BytesBuffer};

/// A writer of JSON to the `bytes` object that `to_json` returns.
type Writer<'a, 'py, F> = JsonWriter<'a, F, BytesBuffer<'py>>;

/// Containers nested deeper than this raise `RecursionError`, the same depth `from_json` accepts.
const MAX_DEPTH: usize = 200;

/// Serialize a Python object to JSON bytes.
///
/// # Arguments
///
/// * `value` - the object to serialize
/// * `indent` - pretty-print with this many spaces per level, `None` for compact output
/// * `allow_inf_nan` - write non-finite floats as `NaN`, `Infinity` and `-Infinity` instead of raising `ValueError`
/// * `fallback` - called with a value of a type that is not supported, to give one to write in its place
pub fn to_json<'py>(
    py: Python<'py>,
    value: &Bound<'py, PyAny>,
    indent: Option<usize>,
    allow_inf_nan: bool,
    fallback: Option<&Bound<'py, PyAny>>,
) -> Result<Bound<'py, PyBytes>, PyErr> {
    let mut state = State {
        allow_inf_nan,
        fallback,
        depth: 0,
        classes: Vec::new(),
    };
    let mut buf = BytesBuffer::new(py)?;
    if let Some(indent) = indent {
        // an indent that cannot be allocated once cannot be written at any depth
        Vec::<u8>::new()
            .try_reserve_exact(indent)
            .map_err(|_| PyMemoryError::new_err(format!("cannot allocate an indent of {indent} spaces")))?;
        write_all(&mut state, value, || JsonWriter::pretty(&mut buf, indent))?;
    } else {
        write_all(&mut state, value, || JsonWriter::new(&mut buf))?;
    }
    buf.finish()
}

/// Write `value` with the writer that `writer` makes, and return the error that Python raised if
/// the `bytes` could not be made longer. A `JsonWriter` has nowhere to return that to, when it is
/// made or when it writes, so [`BytesBuffer`] unwinds with it.
fn write_all<'a, 'py: 'a, F: JsonFormat>(
    state: &mut State<'_, 'py>,
    value: &Bound<'py, PyAny>,
    writer: impl FnOnce() -> Writer<'a, 'py, F>,
) -> Result<(), PyErr> {
    // nothing of the state or the writer is used again if this unwinds
    let written = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut writer = writer();
        state.write(value, &mut writer)?;
        writer.finish();
        Ok(())
    }));
    match written {
        Ok(result) => result,
        Err(payload) => match payload.downcast::<AllocationError>() {
            Ok(error) => Err(error.0),
            Err(payload) => std::panic::resume_unwind(payload),
        },
    }
}

struct State<'a, 'py> {
    allow_inf_nan: bool,
    fallback: Option<&'a Bound<'py, PyAny>>,
    depth: usize,
    /// The classes seen so far whose instances are not of a type looked for by its pointer.
    classes: Vec<Class<'py>>,
}

/// What is known about a class once one instance of it has been written.
struct Class<'py> {
    /// Kept so that the pointer it is found by is not that of another class.
    class: Bound<'py, PyType>,
    kind: Kind<'py>,
}

struct Field<'py> {
    name: Bound<'py, PyString>,
    /// The name as it is written for a key, read from `name` once.
    key: Box<str>,
    /// Whether `getattr` would give what the instance's `__dict__` holds for the name, which is
    /// quicker to read.
    in_dict: bool,
}

#[derive(Clone)]
enum Kind<'py> {
    Dataclass {
        /// The fields that `dataclasses.fields` gives.
        fields: Rc<[Field<'py>]>,
        /// Whether any field is read from the instance's `__dict__`.
        has_dict: bool,
    },
    Enum,
    Other,
}

impl<'py> State<'_, 'py> {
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

    fn write_float<F: JsonFormat>(&self, value: f64, writer: &mut Writer<'_, '_, F>) -> Result<(), PyErr> {
        if value.is_finite() {
            writer.write_f64(value);
        } else {
            writer.write_raw(self.inf_nan(value)?);
        }
        Ok(())
    }

    /// Write the text of a number unchanged, so big ints and long decimals keep every digit.
    fn write_number<F: JsonFormat>(&self, number: &str, writer: &mut Writer<'_, '_, F>) -> Result<(), PyErr> {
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

    fn write<F: JsonFormat>(&mut self, value: &Bound<'py, PyAny>, writer: &mut Writer<'_, '_, F>) -> Result<(), PyErr> {
        if value.is_exact_instance_of::<PyString>() {
            let s = value.cast_exact::<PyString>()?;
            writer.write_str(s.to_str()?);
        } else if value.is_exact_instance_of::<PyInt>() {
            let int = value.cast_exact::<PyInt>()?;
            self.write_int(int, writer)?;
        } else if value.is_exact_instance_of::<PyFloat>() {
            let float = value.cast_exact::<PyFloat>()?;
            self.write_float(float.value(), writer)?;
        } else if value.is_exact_instance_of::<PyBool>() {
            let b = value.cast_exact::<PyBool>()?;
            writer.write_bool(b.is_true());
        } else if value.is_none() {
            writer.write_null();
        } else if value.is_exact_instance_of::<PyDict>() {
            let dict = value.cast_exact::<PyDict>()?;
            if dict.is_empty() && self.depth < MAX_DEPTH {
                writer.write_raw("{}");
            } else {
                self.write_dict(dict, writer)?;
            }
        } else if value.is_exact_instance_of::<PyList>() {
            let list = value.cast_exact::<PyList>()?;
            if list.is_empty() && self.depth < MAX_DEPTH {
                writer.write_raw("[]");
            } else {
                self.write_seq(list.iter(), writer)?;
            }
        } else if value.is_exact_instance_of::<PyTuple>() {
            let tuple = value.cast_exact::<PyTuple>()?;
            if tuple.is_empty() && self.depth < MAX_DEPTH {
                writer.write_raw("[]");
            } else {
                self.write_tuple(tuple, writer)?;
            }
        } else {
            self.write_other(value, writer)?;
        }
        Ok(())
    }

    /// Write a value whose type is not exactly one of the JSON types.
    ///
    /// The types are looked for in the order `pydantic_core.to_json` has them: the exact type, a
    /// dataclass, an enum, then a subclass of a supported type.
    #[inline(never)]
    fn write_other<F: JsonFormat>(
        &mut self,
        value: &Bound<'py, PyAny>,
        writer: &mut Writer<'_, '_, F>,
    ) -> Result<(), PyErr> {
        let py = value.py();
        let types = Types::get(py)?;
        if value.get_type_ptr() as usize == types.decimal {
            self.write_number(value.str()?.to_str()?, writer)?;
        } else if let Some(text) = exact_text(value, types)? {
            // nothing in it has to be escaped
            writer.write_raw_ascii(text.quoted());
        } else {
            match self.kind(value)? {
                Kind::Dataclass { fields, has_dict } => self.write_dataclass(value, &fields, has_dict, writer)?,
                Kind::Enum => {
                    let member = enum_value(value)?;
                    self.write_in_place_of(&member, writer)?;
                }
                Kind::Other => self.write_subclass(value, writer)?,
            }
        }
        Ok(())
    }

    /// Write an instance of a subclass of a supported type, or what `fallback` gives for `value`.
    fn write_subclass<F: JsonFormat>(
        &mut self,
        value: &Bound<'py, PyAny>,
        writer: &mut Writer<'_, '_, F>,
    ) -> Result<(), PyErr> {
        let py = value.py();
        if let Ok(s) = value.cast::<PyString>() {
            writer.write_str(s.to_str()?);
        } else if let Ok(int) = value.cast::<PyInt>() {
            self.write_int(int, writer)?;
        } else if let Ok(list) = value.cast::<PyList>() {
            self.write_seq(list.iter(), writer)?;
        } else if let Ok(tuple) = value.cast::<PyTuple>() {
            self.write_tuple(tuple, writer)?;
        } else if let Ok(dict) = value.cast::<PyDict>() {
            self.write_dict(dict, writer)?;
        } else if let Ok(float) = value.cast::<PyFloat>() {
            self.write_float(float.value(), writer)?;
        } else if value.is_instance_of::<LosslessFloat>() {
            // a `LosslessFloat` may be built from bytes with JSON whitespace around the number
            let text = value.str()?;
            let number = text.to_str()?.trim_matches([' ', '\t', '\n', '\r']);
            self.write_number(number, writer)?;
        } else if value.is_instance(Types::get(py)?.decimal_type.bind(py))? {
            self.write_number(decimal_str(value)?.to_str()?, writer)?;
        } else if let Some(text) = subclass_text(value)? {
            writer.write_raw_ascii(text.quoted());
        } else if let Some(fallback) = self.fallback {
            let replacement = fallback.call1((value,))?;
            self.write_in_place_of(&replacement, writer)?;
        } else {
            let type_name = value.get_type().name()?;
            let msg = format!("Object of type {type_name} is not JSON serializable");
            return Err(PyTypeError::new_err(msg));
        }
        Ok(())
    }

    /// Write `value` where another value was, the member of an enum or what `fallback` returned.
    /// It counts towards the depth, so a `fallback` that never returns a supported type ends in
    /// `RecursionError`.
    fn write_in_place_of<F: JsonFormat>(
        &mut self,
        value: &Bound<'py, PyAny>,
        writer: &mut Writer<'_, '_, F>,
    ) -> Result<(), PyErr> {
        self.enter()?;
        self.write(value, writer)?;
        self.leave();
        Ok(())
    }

    /// Whether the class of `value` is a dataclass, an enum or neither, which is found once for a
    /// class in a call of `to_json`.
    fn kind(&mut self, value: &Bound<'py, PyAny>) -> Result<Kind<'py>, PyErr> {
        let pointer = value.get_type_ptr();
        if let Some(known) = self.classes.iter().find(|known| known.class.as_type_ptr() == pointer) {
            return Ok(known.kind.clone());
        }
        let py = value.py();
        let class = value.get_type();
        let kind = if let Some(fields) = class.getattr_opt(pyo3::intern!(py, "__dataclass_fields__"))? {
            let marker = field_marker(py)?;
            let has_dict = value.hasattr(pyo3::intern!(py, "__dict__"))? && usual_getattribute(&class)?;
            let mut names = Vec::new();
            for (name, field) in fields.cast_into::<PyDict>()? {
                if field.getattr(pyo3::intern!(py, "_field_type"))?.is(marker) {
                    let name = name.cast_into::<PyString>()?;
                    let key = name.to_str()?.into();
                    let in_dict = has_dict && !data_descriptor(&class, &name)?;
                    names.push(Field { name, key, in_dict });
                }
            }
            Kind::Dataclass {
                has_dict: names.iter().any(|field| field.in_dict),
                fields: Rc::from(names),
            }
        } else if value.is_instance(enum_type(py)?)? {
            Kind::Enum
        } else {
            Kind::Other
        };
        self.classes.push(Class {
            class,
            kind: kind.clone(),
        });
        Ok(kind)
    }

    /// Write an instance of a dataclass as an object of its fields.
    ///
    /// # Arguments
    ///
    /// * `value` - the instance
    /// * `fields` - the names of its fields
    /// * `has_dict` - whether any field is read from the instance's `__dict__`
    /// * `writer` - where to write it
    fn write_dataclass<F: JsonFormat>(
        &mut self,
        value: &Bound<'py, PyAny>,
        fields: &[Field<'py>],
        has_dict: bool,
        writer: &mut Writer<'_, '_, F>,
    ) -> Result<(), PyErr> {
        let py = value.py();
        let dict = if has_dict {
            let dict = value.getattr(pyo3::intern!(py, "__dict__"))?;
            dict.cast_into_exact::<PyDict>().ok()
        } else {
            None
        };
        self.enter()?;
        writer.start_object();
        for field in fields {
            writer.write_key(&field.key);
            let in_dict = match &dict {
                Some(dict) if field.in_dict => dict.get_item(&field.name)?,
                _ => None,
            };
            match in_dict {
                Some(in_dict) => self.write(&in_dict, writer)?,
                None => self.write(&value.getattr(&field.name)?, writer)?,
            }
        }
        writer.end_object();
        self.leave();
        Ok(())
    }

    fn write_int<F: JsonFormat>(&self, int: &Bound<'_, PyInt>, writer: &mut Writer<'_, '_, F>) -> Result<(), PyErr> {
        if let Ok(i) = int.extract::<i64>() {
            writer.write_i64(i);
            Ok(())
        } else {
            self.write_number(int_repr(int)?.to_str()?, writer)
        }
    }

    fn write_seq<F: JsonFormat>(
        &mut self,
        items: impl Iterator<Item = Bound<'py, PyAny>>,
        writer: &mut Writer<'_, '_, F>,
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

    /// Write a tuple as an array. Its items cannot change, so they are borrowed from it.
    fn write_tuple<F: JsonFormat>(
        &mut self,
        tuple: &Bound<'py, PyTuple>,
        writer: &mut Writer<'_, '_, F>,
    ) -> Result<(), PyErr> {
        self.enter()?;
        writer.start_array();
        for item in tuple.iter_borrowed() {
            self.write(&item, writer)?;
        }
        writer.end_array();
        self.leave();
        Ok(())
    }

    /// Write the key of a dict's entry, as a string.
    ///
    /// # Arguments
    ///
    /// * `key` - the key
    /// * `writer` - where to write it
    /// * `depth` - how many enum members and values that `fallback` returned led to `key`
    fn write_key<F: JsonFormat>(
        &self,
        key: &Bound<'_, PyAny>,
        writer: &mut Writer<'_, '_, F>,
        depth: usize,
    ) -> Result<(), PyErr> {
        let py = key.py();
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
                writer.write_key(int_repr(int)?.to_str()?);
            }
        } else if let Ok(float) = key.cast::<PyFloat>() {
            let float = float.value();
            if float.is_finite() {
                writer.write_key_f64(float);
            } else {
                writer.write_key(self.inf_nan(float)?);
            }
        } else if let Some(text) = exact_text(key, Types::get(py)?)? {
            writer.write_key(text.unquoted());
        } else if let Some(text) = subclass_text(key)? {
            writer.write_key(text.unquoted());
        } else {
            let in_its_place = if key.is_instance(enum_type(py)?)? {
                enum_value(key)?
            } else if let Some(fallback) = self.fallback {
                fallback.call1((key,))?
            } else {
                let type_name = key.get_type().name()?;
                let msg = format!(
                    "keys must be str, int, float, bool, None, datetime, date, time, UUID or Enum, not {type_name}"
                );
                return Err(PyTypeError::new_err(msg));
            };
            if depth == MAX_DEPTH {
                let msg = format!("a dict key is more than {MAX_DEPTH} enum members or `fallback` results deep");
                return Err(PyRecursionError::new_err(msg));
            }
            self.write_key(&in_its_place, writer, depth + 1)?;
        }
        Ok(())
    }

    fn write_dict<F: JsonFormat>(
        &mut self,
        dict: &Bound<'py, PyDict>,
        writer: &mut Writer<'_, '_, F>,
    ) -> Result<(), PyErr> {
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
                // most keys are a `str`
                if key.is_exact_instance_of::<PyString>() {
                    writer.write_key(key.cast_exact::<PyString>()?.to_str()?);
                } else {
                    self.write_key(&key, writer, 0)?;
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
fn int_repr<'py>(int: &Bound<'py, PyInt>) -> Result<Bound<'py, PyString>, PyErr> {
    let repr = int
        .py()
        .get_type::<PyInt>()
        .call_method1(pyo3::intern!(int.py(), "__repr__"), (int,))?;
    Ok(repr.cast_into::<PyString>()?)
}

/// `Decimal.__str__(value)`, which a subclass overriding `__str__` does not change.
fn decimal_str<'py>(value: &Bound<'py, PyAny>) -> Result<Bound<'py, PyString>, PyErr> {
    let py = value.py();
    let decimal = Types::get(py)?.decimal_type.bind(py);
    let str = decimal.call_method1(pyo3::intern!(py, "__str__"), (value,))?;
    Ok(str.cast_into::<PyString>()?)
}

/// The text of a value whose type is exactly `datetime`, `date`, `time` or `UUID`, read from the
/// fields of the object.
#[inline]
fn exact_text(value: &Bound<'_, PyAny>, types: &Types) -> Result<Option<Text>, PyErr> {
    let address = value.get_type_ptr() as usize;
    let mut text = Text::new();
    if address == types.datetime {
        let datetime = value.cast_exact::<PyDateTime>()?;
        text.date(
            datetime.get_year().unsigned_abs(),
            datetime.get_month(),
            datetime.get_day(),
        );
        text.push(b'T');
        text.time(
            datetime.get_hour(),
            datetime.get_minute(),
            datetime.get_second(),
            datetime.get_microsecond(),
        );
        if let Some(tzinfo) = datetime.get_tzinfo() {
            text.offset(&tzinfo, Some(value), types)?;
        }
    } else if address == types.date {
        let date = value.cast_exact::<PyDate>()?;
        text.date(date.get_year().unsigned_abs(), date.get_month(), date.get_day());
    } else if address == types.time {
        let time = value.cast_exact::<PyTime>()?;
        text.time(
            time.get_hour(),
            time.get_minute(),
            time.get_second(),
            time.get_microsecond(),
        );
        if let Some(tzinfo) = time.get_tzinfo() {
            text.offset(&tzinfo, None, types)?;
        }
    } else if address == types.uuid {
        text.uuid(value)?;
    } else {
        return Ok(None);
    }
    text.close();
    Ok(Some(text))
}

/// The text of an instance of a subclass of `datetime`, `date`, `time` or `UUID`, read from its
/// attributes, which the subclass may have replaced.
#[cold]
fn subclass_text(value: &Bound<'_, PyAny>) -> Result<Option<Text>, PyErr> {
    let py = value.py();
    let mut text = Text::new();
    // a `datetime` is a `date` too
    let (date, time) = if value.is_instance_of::<PyDateTime>() {
        (true, true)
    } else if value.is_instance_of::<PyDate>() {
        (true, false)
    } else if value.is_instance_of::<PyTime>() {
        (false, true)
    } else if value.is_instance(Types::get(py)?.uuid_type.bind(py))? {
        text.uuid(value)?;
        text.close();
        return Ok(Some(text));
    } else {
        return Ok(None);
    };
    if date {
        text.date(
            value.getattr(pyo3::intern!(py, "year"))?.extract::<u32>()?,
            value.getattr(pyo3::intern!(py, "month"))?.extract()?,
            value.getattr(pyo3::intern!(py, "day"))?.extract()?,
        );
    }
    if date && time {
        text.push(b'T');
    }
    if time {
        text.time(
            value.getattr(pyo3::intern!(py, "hour"))?.extract()?,
            value.getattr(pyo3::intern!(py, "minute"))?.extract()?,
            value.getattr(pyo3::intern!(py, "second"))?.extract()?,
            value.getattr(pyo3::intern!(py, "microsecond"))?.extract()?,
        );
        let tzinfo = value.getattr(pyo3::intern!(py, "tzinfo"))?;
        if !tzinfo.is_none() {
            text.offset(&tzinfo, date.then_some(value), Types::get(py)?)?;
        }
    }
    text.close();
    Ok(Some(text))
}

/// The text of a `datetime`, `date`, `time` or `UUID` as a JSON string, built without allocating.
struct Text {
    /// A `"`, the text and once it is [closed](Self::close) another `"`, all of it ASCII.
    bytes: [u8; Text::CAPACITY],
    len: usize,
}

impl Text {
    /// More than the longest there is: a `datetime` of a subclass, whose year and microseconds
    /// can have ten digits and whose other parts three, with an offset of six digits of hours.
    const CAPACITY: usize = 64;

    #[inline]
    fn new() -> Self {
        let mut bytes = [0; Self::CAPACITY];
        bytes[0] = b'"';
        Self { bytes, len: 1 }
    }

    #[inline]
    fn close(&mut self) {
        self.push(b'"');
    }

    /// The text with its quotes, which is a JSON value as none of it has to be escaped.
    #[inline]
    fn quoted(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    #[inline]
    fn unquoted(&self) -> &str {
        // every byte pushed is an ASCII digit, letter or punctuation
        std::str::from_utf8(&self.bytes[1..self.len - 1]).expect("ASCII")
    }

    #[inline]
    fn push(&mut self, byte: u8) {
        self.bytes[self.len] = byte;
        self.len += 1;
    }

    /// Add bytes whose number is known when this is compiled, with one check that they fit.
    #[inline]
    fn extend<const N: usize>(&mut self, bytes: [u8; N]) {
        self.bytes[self.len..self.len + N].copy_from_slice(&bytes);
        self.len += N;
    }

    /// Add `number` as two digits, or as many as it has if that is more.
    #[inline]
    fn two(&mut self, number: u32) {
        if number < 100 {
            self.extend(pair(number));
        } else {
            self.number(number, 2);
        }
    }

    /// Add `number` in decimal, with zeros before it to make at least `width` digits.
    #[cold]
    #[inline(never)]
    fn number(&mut self, number: u32, width: usize) {
        let mut digits = [b'0'; 10];
        let mut rest = number;
        let mut count = 0;
        while rest > 0 || count < width {
            count += 1;
            digits[10 - count] = b'0' + (rest % 10) as u8;
            rest /= 10;
        }
        for &digit in &digits[10 - count..] {
            self.push(digit);
        }
    }

    /// Add a date as `YYYY-MM-DD`.
    #[inline]
    fn date(&mut self, year: u32, month: u8, day: u8) {
        let (month, day) = (u32::from(month), u32::from(day));
        // which every `date` is, a subclass may give other numbers
        if year < 10_000 && month < 100 && day < 100 {
            let ([y1, y2], [y3, y4]) = (pair(year / 100), pair(year % 100));
            let ([m1, m2], [d1, d2]) = (pair(month), pair(day));
            self.extend([y1, y2, y3, y4, b'-', m1, m2, b'-', d1, d2]);
        } else {
            self.number(year, 4);
            self.push(b'-');
            self.two(month);
            self.push(b'-');
            self.two(day);
        }
    }

    /// Add a time as `HH:MM:SS`, with six digits of microseconds if there are any.
    #[inline]
    fn time(&mut self, hour: u8, minute: u8, second: u8, microsecond: u32) {
        let (hour, minute, second) = (u32::from(hour), u32::from(minute), u32::from(second));
        // as for a date
        if hour < 100 && minute < 100 && second < 100 && microsecond < 1_000_000 {
            let ([h1, h2], [m1, m2], [s1, s2]) = (pair(hour), pair(minute), pair(second));
            self.extend([h1, h2, b':', m1, m2, b':', s1, s2]);
            if microsecond != 0 {
                let [u1, u2] = pair(microsecond / 10_000);
                let [u3, u4] = pair(microsecond / 100 % 100);
                let [u5, u6] = pair(microsecond % 100);
                self.extend([b'.', u1, u2, u3, u4, u5, u6]);
            }
        } else {
            self.two(hour);
            self.push(b':');
            self.two(minute);
            self.push(b':');
            self.two(second);
            if microsecond != 0 {
                self.push(b'.');
                self.number(microsecond, 6);
            }
        }
    }

    /// Add the offset from UTC that a time zone gives: `Z` for zero, `+HH:MM` or `-HH:MM` for
    /// another and nothing if it gives none.
    ///
    /// # Arguments
    ///
    /// * `tzinfo` - the time zone
    /// * `datetime` - what to ask it for its offset at, `None` for a `time`
    /// * `types` - where `datetime.timezone.utc` is, which is not asked
    fn offset(
        &mut self,
        tzinfo: &Bound<'_, PyAny>,
        datetime: Option<&Bound<'_, PyAny>>,
        types: &Types,
    ) -> Result<(), PyErr> {
        if tzinfo.as_ptr() as usize == types.utc {
            self.push(b'Z');
            return Ok(());
        }
        let py = tzinfo.py();
        let offset = tzinfo.call_method1(pyo3::intern!(py, "utcoffset"), (datetime,))?;
        if offset.is_none() {
            return Ok(());
        }
        let (days, seconds, microseconds) = if let Ok(delta) = offset.cast_exact::<PyDelta>() {
            (
                i64::from(delta.get_days()),
                i64::from(delta.get_seconds()),
                i64::from(delta.get_microseconds()),
            )
        } else {
            (
                offset.getattr(pyo3::intern!(py, "days"))?.extract()?,
                offset.getattr(pyo3::intern!(py, "seconds"))?.extract()?,
                offset.getattr(pyo3::intern!(py, "microseconds"))?.extract()?,
            )
        };
        // the offset is rounded to a whole second, with a half going away from zero. `datetime`
        // only takes one of less than a day, but a `tzinfo` asked directly can return any
        // `timedelta`, which has its sign in `days` and `seconds` and `microseconds` not negative
        let whole = days.saturating_mul(86_400).saturating_add(seconds);
        let half = if whole < 0 { 500_001 } else { 500_000 };
        let seconds = whole
            .saturating_add(i64::from(microseconds >= half))
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX));
        if seconds == 0 {
            self.push(b'Z');
        } else {
            self.push(if seconds < 0 { b'-' } else { b'+' });
            // an `i32` of seconds is less than 2^32 minutes
            let minutes = u32::try_from(seconds.unsigned_abs() / 60).unwrap_or(u32::MAX);
            self.number(minutes / 60, 2);
            self.push(b':');
            self.number(minutes % 60, 2);
        }
        Ok(())
    }

    /// Add a `UUID` as lower case hex in groups of 8, 4, 4, 4 and 12 digits.
    fn uuid(&mut self, uuid: &Bound<'_, PyAny>) -> Result<(), PyErr> {
        /// How many hyphens come before each of the 16 bytes.
        const HYPHENS: [usize; 16] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 4, 4, 4, 4];
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let int: u128 = uuid.getattr(pyo3::intern!(uuid.py(), "int"))?.extract()?;
        let mut hex = [b'-'; 36];
        for (index, byte) in int.to_be_bytes().into_iter().enumerate() {
            let at = index * 2 + HYPHENS[index];
            hex[at] = HEX[usize::from(byte >> 4)];
            hex[at + 1] = HEX[usize::from(byte & 15)];
        }
        self.extend(hex);
        Ok(())
    }
}

/// The two digits of `number`, which is less than 100.
#[inline]
fn pair(number: u32) -> [u8; 2] {
    [b'0' + (number / 10 % 10) as u8, b'0' + (number % 10) as u8]
}

/// Whether `class` reads attributes as `object` does, so that an attribute which is not a data
/// descriptor comes from the instance's `__dict__`.
fn usual_getattribute(class: &Bound<'_, PyType>) -> Result<bool, PyErr> {
    let py = class.py();
    let name = pyo3::intern!(py, "__getattribute__");
    let usual = py.get_type::<PyAny>().getattr(name)?;
    Ok(class.getattr(name)?.is(&usual))
}

/// Whether `class` or a base of it has a data descriptor called `name`, such as a property or a
/// slot, which `getattr` on an instance calls in preference to the instance's `__dict__`.
fn data_descriptor(class: &Bound<'_, PyType>, name: &Bound<'_, PyString>) -> Result<bool, PyErr> {
    let py = class.py();
    for base in class.mro() {
        let found = base
            .getattr(pyo3::intern!(py, "__dict__"))?
            .call_method1(pyo3::intern!(py, "get"), (name, py.NotImplemented()))?;
        if !found.is(py.NotImplemented()) {
            let kind = found.get_type();
            // the first one found is the one `getattr` uses
            return Ok(kind.hasattr(pyo3::intern!(py, "__set__"))? || kind.hasattr(pyo3::intern!(py, "__delete__"))?);
        }
    }
    Ok(false)
}

/// The value of an enum member. `value` is a property which returns `_value_`, where it is kept.
fn enum_value<'py>(member: &Bound<'py, PyAny>) -> Result<Bound<'py, PyAny>, PyErr> {
    let py = member.py();
    match member.getattr_opt(pyo3::intern!(py, "_value_"))? {
        Some(value) => Ok(value),
        None => member.getattr(pyo3::intern!(py, "value")),
    }
}

/// `dataclasses._FIELD`, which marks the fields that `dataclasses.fields` gives, not a `ClassVar`
/// or an `InitVar`.
fn field_marker(py: Python<'_>) -> Result<&Bound<'_, PyAny>, PyErr> {
    static FIELD_MARKER: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
    FIELD_MARKER.import(py, "dataclasses", "_FIELD")
}

fn enum_type(py: Python<'_>) -> Result<&Bound<'_, PyType>, PyErr> {
    static ENUM_TYPE: PyOnceLock<Py<PyType>> = PyOnceLock::new();
    ENUM_TYPE.import(py, "enum", "Enum")
}

/// The types that are looked for by their address, which one comparison finds.
struct Types {
    decimal: usize,
    datetime: usize,
    date: usize,
    time: usize,
    uuid: usize,
    /// `datetime.timezone.utc`, whose offset is zero without asking it.
    utc: usize,
    /// These keep `decimal`, `uuid` and `utc` alive, and the types are what a subclass is tested
    /// against.
    decimal_type: Py<PyType>,
    uuid_type: Py<PyType>,
    _utc: Py<PyAny>,
}

impl Types {
    #[inline]
    fn get(py: Python<'_>) -> Result<&'static Self, PyErr> {
        static TYPES: PyOnceLock<Types> = PyOnceLock::new();
        TYPES.get_or_try_init(py, || {
            let decimal_type = py.import("decimal")?.getattr("Decimal")?.cast_into::<PyType>()?;
            let uuid_type = py.import("uuid")?.getattr("UUID")?.cast_into::<PyType>()?;
            let utc = py.import("datetime")?.getattr("timezone")?.getattr("utc")?;
            Ok(Self {
                decimal: decimal_type.as_ptr() as usize,
                datetime: PyDateTime::type_object_raw(py) as usize,
                date: PyDate::type_object_raw(py) as usize,
                time: PyTime::type_object_raw(py) as usize,
                uuid: uuid_type.as_ptr() as usize,
                utc: utc.as_ptr() as usize,
                decimal_type: decimal_type.unbind(),
                uuid_type: uuid_type.unbind(),
                _utc: utc.unbind(),
            })
        })
    }
}
