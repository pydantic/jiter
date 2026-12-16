use std::fmt::Write;

use pyo3::PyTypeInfo;
use pyo3::exceptions::{PyMemoryError, PyRecursionError, PyRuntimeError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::sync::critical_section::with_critical_section;
use pyo3::types::{PyBool, PyBytes, PyDict, PyFloat, PyInt, PyList, PyString, PyTuple, PyType};

use jiter::{JsonFormat, JsonWriter, LosslessFloat};

use crate::bytes_buffer::BytesBuffer;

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
    };
    let mut buf = BytesBuffer::new(py)?;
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
    buf.finish()
}

struct State<'a, 'py> {
    allow_inf_nan: bool,
    fallback: Option<&'a Bound<'py, PyAny>>,
    depth: usize,
}

impl State<'_, '_> {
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

    fn write<F: JsonFormat>(&mut self, value: &Bound<'_, PyAny>, writer: &mut Writer<'_, '_, F>) -> Result<(), PyErr> {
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

    /// Write a value whose type is not exactly one of the JSON types.
    ///
    /// The types are looked for in the order `pydantic_core.to_json` has them: the exact type, a
    /// dataclass, an enum, then a subclass of a supported type.
    #[inline(never)]
    fn write_other<F: JsonFormat>(
        &mut self,
        value: &Bound<'_, PyAny>,
        writer: &mut Writer<'_, '_, F>,
    ) -> Result<(), PyErr> {
        let py = value.py();
        let ob_type = value.get_type_ptr();
        let exactly = |ty: &Bound<'_, PyType>| ob_type == ty.as_type_ptr();
        if exactly(decimal_type(py)?) {
            self.write_number(&decimal_str(value)?, writer)?;
        } else if exactly(datetime_type(py)?) {
            writer.write_str(&datetime_text(value)?);
        } else if exactly(date_type(py)?) {
            writer.write_str(&date_text(value)?);
        } else if exactly(time_type(py)?) {
            writer.write_str(&time_text(value)?);
        } else if exactly(uuid_type(py)?) {
            writer.write_str(&uuid_text(value)?);
        } else if let Some(fields) = dataclass_fields(value)? {
            self.write_dataclass(value, &fields, writer)?;
        } else if value.is_instance(enum_type(py)?)? {
            let member = value.getattr(pyo3::intern!(py, "value"))?;
            self.write_in_place_of(&member, writer)?;
        } else if let Ok(s) = value.cast::<PyString>() {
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
        } else if value.is_instance(decimal_type(py)?)? {
            self.write_number(&decimal_str(value)?, writer)?;
        } else if let Some(text) = temporal_or_uuid_text(value)? {
            writer.write_str(&text);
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
        value: &Bound<'_, PyAny>,
        writer: &mut Writer<'_, '_, F>,
    ) -> Result<(), PyErr> {
        self.enter()?;
        self.write(value, writer)?;
        self.leave();
        Ok(())
    }

    /// Write a dataclass as an object of its fields, which are those `dataclasses.fields` gives.
    fn write_dataclass<F: JsonFormat>(
        &mut self,
        value: &Bound<'_, PyAny>,
        fields: &Bound<'_, PyDict>,
        writer: &mut Writer<'_, '_, F>,
    ) -> Result<(), PyErr> {
        let py = value.py();
        let marker = field_marker(py)?;
        // reading a field can run code, which must not find the dict of fields being iterated
        let fields: Vec<_> = fields.iter().collect();
        self.enter()?;
        writer.start_object();
        for (name, field) in fields {
            if field.getattr(pyo3::intern!(py, "_field_type"))?.is(marker) {
                let name = name.cast::<PyString>()?;
                writer.write_key(name.to_str()?);
                self.write(&value.getattr(name)?, writer)?;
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
            self.write_number(&int_repr(int)?, writer)
        }
    }

    fn write_seq<'py, F: JsonFormat>(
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

    /// Write the key of a dict's entry, as a string.
    ///
    /// # Arguments
    ///
    /// * `key` - the key
    /// * `writer` - where to write it
    /// * `members` - how many enums in a row `key` is the member of
    fn write_key<F: JsonFormat>(
        &self,
        key: &Bound<'_, PyAny>,
        writer: &mut Writer<'_, '_, F>,
        members: usize,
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
                writer.write_key(&int_repr(int)?);
            }
        } else if let Ok(float) = key.cast::<PyFloat>() {
            let float = float.value();
            if float.is_finite() {
                writer.write_key_f64(float);
            } else {
                writer.write_key(self.inf_nan(float)?);
            }
        } else if let Some(text) = temporal_or_uuid_text(key)? {
            writer.write_key(&text);
        } else if key.is_instance(enum_type(py)?)? {
            if members == MAX_DEPTH {
                let msg = format!("a dict key is an enum member more than {MAX_DEPTH} enums deep");
                return Err(PyRecursionError::new_err(msg));
            }
            let member = key.getattr(pyo3::intern!(py, "value"))?;
            self.write_key(&member, writer, members + 1)?;
        } else {
            let type_name = key.get_type().name()?;
            let msg = format!(
                "keys must be str, int, float, bool, None, datetime, date, time, UUID or Enum, not {type_name}"
            );
            return Err(PyTypeError::new_err(msg));
        }
        Ok(())
    }

    fn write_dict<F: JsonFormat>(
        &mut self,
        dict: &Bound<'_, PyDict>,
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
                self.write_key(&key, writer, 0)?;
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

/// The text of a `datetime`, `date`, `time` or `UUID`, or of an instance of a subclass of one.
fn temporal_or_uuid_text(value: &Bound<'_, PyAny>) -> Result<Option<String>, PyErr> {
    let py = value.py();
    // a `datetime` is a `date` too
    let text = if value.is_instance(datetime_type(py)?)? {
        datetime_text(value)?
    } else if value.is_instance(date_type(py)?)? {
        date_text(value)?
    } else if value.is_instance(time_type(py)?)? {
        time_text(value)?
    } else if value.is_instance(uuid_type(py)?)? {
        uuid_text(value)?
    } else {
        return Ok(None);
    };
    Ok(Some(text))
}

/// A `datetime` as `pydantic_core` writes it: ISO 8601, see [`push_time`] for the time.
fn datetime_text(datetime: &Bound<'_, PyAny>) -> Result<String, PyErr> {
    let mut text = date_text(datetime)?;
    text.push('T');
    push_time(&mut text, datetime, Some(datetime))?;
    Ok(text)
}

/// A `date` as `YYYY-MM-DD`.
fn date_text(date: &Bound<'_, PyAny>) -> Result<String, PyErr> {
    let py = date.py();
    let year: u32 = date.getattr(pyo3::intern!(py, "year"))?.extract()?;
    let month: u8 = date.getattr(pyo3::intern!(py, "month"))?.extract()?;
    let day: u8 = date.getattr(pyo3::intern!(py, "day"))?.extract()?;
    Ok(format!("{year:04}-{month:02}-{day:02}"))
}

fn time_text(time: &Bound<'_, PyAny>) -> Result<String, PyErr> {
    let mut text = String::new();
    push_time(&mut text, time, None)?;
    Ok(text)
}

/// Add a time to `text` as `HH:MM:SS`, with six digits of microseconds if there are any, then
/// `Z` for an offset of zero from UTC, `+HH:MM` or `-HH:MM` for another and nothing for none.
///
/// # Arguments
///
/// * `text` - what to add to
/// * `time` - a `time` or a `datetime`
/// * `datetime` - what to ask the time zone for its offset at: `time` if it is a `datetime`
fn push_time(text: &mut String, time: &Bound<'_, PyAny>, datetime: Option<&Bound<'_, PyAny>>) -> Result<(), PyErr> {
    let py = time.py();
    let hour: u8 = time.getattr(pyo3::intern!(py, "hour"))?.extract()?;
    let minute: u8 = time.getattr(pyo3::intern!(py, "minute"))?.extract()?;
    let second: u8 = time.getattr(pyo3::intern!(py, "second"))?.extract()?;
    let microsecond: u32 = time.getattr(pyo3::intern!(py, "microsecond"))?.extract()?;
    // writing to a `String` does not fail
    let _ = write!(text, "{hour:02}:{minute:02}:{second:02}");
    if microsecond != 0 {
        let _ = write!(text, ".{microsecond:06}");
    }
    let tzinfo = time.getattr(pyo3::intern!(py, "tzinfo"))?;
    if tzinfo.is_none() {
        return Ok(());
    }
    let offset = tzinfo.call_method1(pyo3::intern!(py, "utcoffset"), (datetime,))?;
    if offset.is_none() {
        return Ok(());
    }
    // the offset is rounded to a whole second, with a half going away from zero. `datetime` only
    // takes one of less than a day, but a `tzinfo` asked directly can return any `timedelta`
    let days: i64 = offset.getattr(pyo3::intern!(py, "days"))?.extract()?;
    let seconds: i64 = offset.getattr(pyo3::intern!(py, "seconds"))?.extract()?;
    let microseconds: i64 = offset.getattr(pyo3::intern!(py, "microseconds"))?.extract()?;
    // a `timedelta` has its sign in `days`, and `seconds` and `microseconds` are not negative
    let whole = days.saturating_mul(86_400).saturating_add(seconds);
    let half = if whole < 0 { 500_001 } else { 500_000 };
    let seconds = whole
        .saturating_add(i64::from(microseconds >= half))
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX));
    if seconds == 0 {
        text.push('Z');
    } else {
        let sign = if seconds < 0 { '-' } else { '+' };
        let minutes = seconds.unsigned_abs() / 60;
        let _ = write!(text, "{sign}{:02}:{:02}", minutes / 60, minutes % 60);
    }
    Ok(())
}

/// A `UUID` as lower case hex in groups of 8, 4, 4, 4 and 12 digits.
fn uuid_text(uuid: &Bound<'_, PyAny>) -> Result<String, PyErr> {
    let int: u128 = uuid.getattr(pyo3::intern!(uuid.py(), "int"))?.extract()?;
    let hex = format!("{int:032x}");
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    ))
}

/// The `__dataclass_fields__` of an instance of a dataclass, `None` for anything else.
fn dataclass_fields<'py>(value: &Bound<'py, PyAny>) -> Result<Option<Bound<'py, PyDict>>, PyErr> {
    let Some(fields) = value.getattr_opt(pyo3::intern!(value.py(), "__dataclass_fields__"))? else {
        return Ok(None);
    };
    // the class has the attribute as well
    if value.is_instance_of::<PyType>() {
        return Ok(None);
    }
    Ok(Some(fields.cast_into::<PyDict>()?))
}

/// `dataclasses._FIELD`, which marks the fields that `dataclasses.fields` gives, not a `ClassVar`
/// or an `InitVar`.
fn field_marker(py: Python<'_>) -> Result<&Bound<'_, PyAny>, PyErr> {
    static FIELD_MARKER: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
    FIELD_MARKER.import(py, "dataclasses", "_FIELD")
}

fn datetime_type(py: Python<'_>) -> Result<&Bound<'_, PyType>, PyErr> {
    static DATETIME_TYPE: PyOnceLock<Py<PyType>> = PyOnceLock::new();
    DATETIME_TYPE.import(py, "datetime", "datetime")
}

fn date_type(py: Python<'_>) -> Result<&Bound<'_, PyType>, PyErr> {
    static DATE_TYPE: PyOnceLock<Py<PyType>> = PyOnceLock::new();
    DATE_TYPE.import(py, "datetime", "date")
}

fn time_type(py: Python<'_>) -> Result<&Bound<'_, PyType>, PyErr> {
    static TIME_TYPE: PyOnceLock<Py<PyType>> = PyOnceLock::new();
    TIME_TYPE.import(py, "datetime", "time")
}

fn uuid_type(py: Python<'_>) -> Result<&Bound<'_, PyType>, PyErr> {
    static UUID_TYPE: PyOnceLock<Py<PyType>> = PyOnceLock::new();
    UUID_TYPE.import(py, "uuid", "UUID")
}

fn enum_type(py: Python<'_>) -> Result<&Bound<'_, PyType>, PyErr> {
    static ENUM_TYPE: PyOnceLock<Py<PyType>> = PyOnceLock::new();
    ENUM_TYPE.import(py, "enum", "Enum")
}

fn decimal_type(py: Python<'_>) -> Result<&Bound<'_, PyType>, PyErr> {
    static DECIMAL_TYPE: PyOnceLock<Py<PyType>> = PyOnceLock::new();
    DECIMAL_TYPE.import(py, "decimal", "Decimal")
}
