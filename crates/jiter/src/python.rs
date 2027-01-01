use std::marker::PhantomData;

use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::ffi;
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyBytes, PyDict, PyList, PyString};

use smallvec::SmallVec;

use crate::errors::{DEFAULT_RECURSION_LIMIT, JsonError, json_err, json_error};
use crate::number_decoder::{AbstractNumberDecoder, NumberAny, NumberRange};
use crate::parse::{Parser, Peek};
use crate::py_lossless_float::{FloatMode, get_decimal_type};
use crate::py_string_cache::{
    StringCacheAll, StringCacheGuard, StringCacheKeys, StringCacheMode, StringMaybeCache, StringNoCache,
};
use crate::string_decoder::{AbstractStringDecoder, StringDecoder, StringDecoderRange, StringOutput, Tape};
use crate::{JsonErrorType, LosslessFloat, PartialMode};

#[derive(Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct PythonParse {
    /// Whether to allow `(-)Infinity` and `NaN` values.
    pub allow_inf_nan: bool,
    /// Whether to cache strings to avoid constructing new Python objects,
    pub cache_mode: StringCacheMode,
    /// Whether to allow partial JSON data.
    pub partial_mode: PartialMode,
    /// Whether to catch duplicate keys in objects.
    pub catch_duplicate_keys: bool,
    /// How to return floats: as a `float` (`'float'`), `Decimal` (`'decimal'`) or
    /// [`LosslessFloat`] (`'lossless-float'`)
    pub float_mode: FloatMode,
}

impl PythonParse {
    /// Parse a JSON value from a byte slice and return a Python object.
    ///
    /// # Arguments
    ///
    /// - `py`: [Python](https://docs.rs/pyo3/latest/pyo3/marker/struct.Python.html) marker token.
    /// - `json_data`: The JSON data to parse.
    ///   this should have a significant improvement on performance but increases memory slightly.
    ///
    /// # Returns
    ///
    /// A [PyObject](https://docs.rs/pyo3/latest/pyo3/type.PyObject.html) representing the parsed JSON value.
    pub fn python_parse<'py>(&self, py: Python<'py>, json_data: &[u8]) -> Result<Bound<'py, PyAny>, JsonError> {
        macro_rules! ppp {
            ($string_cache:ident, $key_check:ident, $parse_number:ident) => {
                PythonParser::<$string_cache, $key_check, $parse_number>::parse(
                    py,
                    json_data,
                    self.allow_inf_nan,
                    self.partial_mode,
                )
            };
        }
        macro_rules! ppp_group {
            ($string_cache:ident) => {
                match (self.catch_duplicate_keys, self.float_mode) {
                    (true, FloatMode::Float) => ppp!($string_cache, DuplicateKeyCheck, ParseNumberLossy),
                    (true, FloatMode::Decimal) => ppp!($string_cache, DuplicateKeyCheck, ParseNumberDecimal),
                    (true, FloatMode::LosslessFloat) => ppp!($string_cache, DuplicateKeyCheck, ParseNumberLossless),
                    (false, FloatMode::Float) => ppp!($string_cache, NoopKeyCheck, ParseNumberLossy),
                    (false, FloatMode::Decimal) => ppp!($string_cache, NoopKeyCheck, ParseNumberDecimal),
                    (false, FloatMode::LosslessFloat) => ppp!($string_cache, NoopKeyCheck, ParseNumberLossless),
                }
            };
        }

        match self.cache_mode {
            StringCacheMode::All => ppp_group!(StringCacheAll),
            StringCacheMode::Keys => ppp_group!(StringCacheKeys),
            StringCacheMode::None => ppp_group!(StringNoCache),
        }
    }
}

/// Map a `JsonError` to a `PyErr` which can be raised as an exception in Python as a `ValueError`.
pub fn map_json_error(json_data: &[u8], json_error: &JsonError) -> PyErr {
    if let JsonErrorType::DuplicateKey(key) = &json_error.error_type
        && key.contains("\\u")
        && key_has_lone_surrogate(json_data, json_error.index)
    {
        // The key has already been escaped. Debug formatting would double its backslashes.
        let position = json_error.get_position(json_data);
        return PyValueError::new_err(format!("Detected duplicate key \"{key}\" at {position}"));
    }
    PyValueError::new_err(json_error.description(json_data))
}

/// A literal backslash followed by `u` can look like an escaped surrogate in `DuplicateKey(String)`.
/// Only on this error path, check the original key with the strict decoder.
fn key_has_lone_surrogate(data: &[u8], index: usize) -> bool {
    // The parser has just consumed the colon. Only the opening quote can follow a non-backslash
    // before the closing quote, since every quote in a key must be escaped.
    let Some(body) = data
        .get(..index)
        .and_then(|s| s.strip_suffix(b":"))
        .and_then(|s| s.trim_ascii_end().strip_suffix(b"\""))
    else {
        return false;
    };
    let Some(start) = body.windows(2).rposition(|w| w[0] != b'\\' && w[1] == b'"') else {
        return false;
    };
    StringDecoderRange::decode(data, start + 1, &mut Tape::new(), false).is_err()
}

struct PythonParser<'j, StringCache, KeyCheck, ParseNumber> {
    _string_cache: PhantomData<StringCache>,
    _key_check: PhantomData<KeyCheck>,
    _parse_number: PhantomData<ParseNumber>,
    parser: Parser<'j>,
    tape: Tape,
    string_cache: StringCacheGuard,
    recursion_limit: u8,
    allow_inf_nan: bool,
    partial_mode: PartialMode,
}

impl<StringCache: StringMaybeCache, KeyCheck: MaybeKeyCheck, ParseNumber: MaybeParseNumber>
    PythonParser<'_, StringCache, KeyCheck, ParseNumber>
{
    fn parse<'py>(
        py: Python<'py>,
        json_data: &[u8],
        allow_inf_nan: bool,
        partial_mode: PartialMode,
    ) -> Result<Bound<'py, PyAny>, JsonError> {
        let mut slf = PythonParser {
            _string_cache: PhantomData::<StringCache>,
            _key_check: PhantomData::<KeyCheck>,
            _parse_number: PhantomData::<ParseNumber>,
            parser: Parser::new(json_data),
            tape: Tape::default(),
            string_cache: StringCacheGuard::default(),
            recursion_limit: DEFAULT_RECURSION_LIMIT,
            allow_inf_nan,
            partial_mode,
        };

        let peek = slf.parser.peek()?;
        let v = slf.py_take_value(py, peek)?;
        if !slf.partial_mode.is_active() {
            slf.parser.finish()?;
        }
        Ok(v)
    }

    fn py_take_value<'py>(&mut self, py: Python<'py>, peek: Peek) -> Result<Bound<'py, PyAny>, JsonError> {
        match peek {
            Peek::Null => {
                self.parser.consume_null()?;
                Ok(py.None().into_bound(py))
            }
            Peek::True => {
                self.parser.consume_true()?;
                Ok(PyBool::new(py, true).to_owned().into_any())
            }
            Peek::False => {
                self.parser.consume_false()?;
                Ok(PyBool::new(py, false).to_owned().into_any())
            }
            Peek::String => {
                let s = self
                    .parser
                    .consume_string::<PyStringDecoder>(&mut self.tape, self.partial_mode.allow_trailing_str())?;
                let s = match s {
                    PyStringOutput::Utf8(s) => StringCache::get_value(py, &mut self.string_cache, s),
                    PyStringOutput::Wtf8(s) => wtf8_py_string(py, s, self.parser.index)?,
                };
                Ok(s.into_any())
            }
            Peek::Array => {
                let peek_first = match self.parser.array_first() {
                    Ok(Some(peek)) => peek,
                    Err(e) if !self.allow_partial_err(&e) => return Err(e),
                    Ok(None) | Err(_) => return Ok(PyList::empty(py).into_any()),
                };

                let mut vec: SmallVec<[Bound<'_, PyAny>; 8]> = SmallVec::with_capacity(8);
                if let Err(e) = self.parse_array(py, peek_first, &mut vec)
                    && !self.allow_partial_err(&e)
                {
                    return Err(e);
                }

                Ok(PyList::new(py, vec)
                    .map_err(|e| py_err_to_json_err(&e, self.parser.index))?
                    .into_any())
            }
            Peek::Object => {
                let dict = PyDict::new(py);
                if let Err(e) = self.parse_object(py, &dict)
                    && !self.allow_partial_err(&e)
                {
                    return Err(e);
                }
                Ok(dict.into_any())
            }
            _ => ParseNumber::parse_number(py, &mut self.parser, peek, self.allow_inf_nan),
        }
    }

    fn parse_array<'py>(
        &mut self,
        py: Python<'py>,
        peek_first: Peek,
        vec: &mut SmallVec<[Bound<'py, PyAny>; 8]>,
    ) -> Result<(), JsonError> {
        let v = self.check_take_value(py, peek_first)?;
        vec.push(v);
        while let Some(peek) = self.parser.array_step()? {
            let v = self.check_take_value(py, peek)?;
            vec.push(v);
        }
        Ok(())
    }

    fn parse_object<'py>(&mut self, py: Python<'py>, dict: &Bound<'py, PyDict>) -> Result<(), JsonError> {
        let set_item = |key: Bound<'py, PyString>, value: Bound<'py, PyAny>| {
            // SAFETY: all pointers come from live `Bound` objects, the GIL is held, and
            // `PyDict_SetItem` does not steal references to the key or value.
            let r = unsafe { ffi::PyDict_SetItem(dict.as_ptr(), key.as_ptr(), value.as_ptr()) };
            // The key is always a hashable string, so this can only realistically fail on allocation.
            // We panic rather than returning a result and using `?` below as it's up to 14% faster,
            // presumably because there are fewer branches.
            assert_ne!(r, -1, "PyDict_SetItem failed");
        };
        if let Some(first_key) = self.parser.object_first::<PyStringDecoder>(&mut self.tape)? {
            let first_key = match first_key {
                PyStringOutput::Utf8(s) => StringCache::get_key(py, &mut self.string_cache, s),
                PyStringOutput::Wtf8(s) => wtf8_py_string(py, s, self.parser.index)?,
            };
            let peek = self.parser.peek()?;
            let first_value = self.check_take_value(py, peek)?;
            set_item(first_key, first_value);
            while let Some(key) = self.parser.object_step::<PyStringDecoder>(&mut self.tape)? {
                let key = match key {
                    PyStringOutput::Utf8(s) => StringCache::get_key(py, &mut self.string_cache, s),
                    PyStringOutput::Wtf8(s) => wtf8_py_string(py, s, self.parser.index)?,
                };
                KeyCheck::check(dict, &key, self.parser.index)?;
                let peek = self.parser.peek()?;
                let value = self.check_take_value(py, peek)?;
                set_item(key, value);
            }
        }
        Ok(())
    }

    fn allow_partial_err(&mut self, e: &JsonError) -> bool {
        if self.partial_mode.is_active() && e.allowed_if_partial() {
            // A truncated token can leave the cursor before EOF. From the end of the input, each
            // enclosing container finds its end and nothing more is read.
            self.parser.skip_to_end();
            true
        } else {
            false
        }
    }

    fn check_take_value<'py>(&mut self, py: Python<'py>, peek: Peek) -> Result<Bound<'py, PyAny>, JsonError> {
        self.recursion_limit = match self.recursion_limit.checked_sub(1) {
            Some(limit) => limit,
            None => return json_err!(RecursionLimitExceeded, self.parser.index),
        };

        let r = self.py_take_value(py, peek);

        self.recursion_limit += 1;
        r
    }
}

const PARTIAL_ERROR: &str = "Invalid partial mode, should be `'off'`, `'on'`, `'trailing-strings'` or a `bool`";

impl<'py> FromPyObject<'_, 'py> for PartialMode {
    type Error = PyErr;
    fn extract(ob: Borrowed<'_, 'py, PyAny>) -> Result<Self, PyErr> {
        if let Ok(bool_mode) = ob.cast::<PyBool>() {
            Ok(bool_mode.is_true().into())
        } else if let Ok(str_mode) = ob.extract::<&str>() {
            match str_mode {
                "off" => Ok(Self::Off),
                "on" => Ok(Self::On),
                "trailing-strings" => Ok(Self::TrailingStrings),
                _ => Err(PyValueError::new_err(PARTIAL_ERROR)),
            }
        } else {
            Err(PyTypeError::new_err(PARTIAL_ERROR))
        }
    }
}

/// A string decoder for a Python `str`, which unlike a Rust one can hold a lone surrogate: half of a UTF-16 surrogate
/// pair without the other half.
struct PyStringDecoder;

impl<'t, 'j: 't> AbstractStringDecoder<'t, 'j> for PyStringDecoder {
    type Output = PyStringOutput<'t, 'j>;

    fn decode(
        data: &'j [u8],
        index: usize,
        tape: &'t mut Tape,
        allow_partial: bool,
    ) -> Result<(Self::Output, usize), JsonError> {
        StringDecoder::decode_as(data, index, tape, allow_partial, Some(PyStringOutput::Wtf8))
    }
}

#[derive(Debug)]
enum PyStringOutput<'t, 'j> {
    Utf8(StringOutput<'t, 'j>),
    /// A string with a lone surrogate, as [WTF-8](https://simonsapin.github.io/wtf-8/), UTF-8 extended to surrogates.
    Wtf8(&'t [u8]),
}

impl<'t, 'j> From<StringOutput<'t, 'j>> for PyStringOutput<'t, 'j> {
    fn from(s: StringOutput<'t, 'j>) -> Self {
        Self::Utf8(s)
    }
}

/// Make a Python `str` from WTF-8. It is not cached, since the string cache looks strings up by a Rust `str`.
#[cold]
#[inline(never)]
fn wtf8_py_string<'py>(py: Python<'py>, s: &[u8], index: usize) -> Result<Bound<'py, PyString>, JsonError> {
    PyString::from_encoded_object(&PyBytes::new(py, s), Some(c"utf-8"), Some(c"surrogatepass"))
        .map_err(|e| py_err_to_json_err(&e, index))
}

trait MaybeKeyCheck {
    /// Check a key, other than an object's first, against the ones before it, which are in `dict`.
    fn check(dict: &Bound<'_, PyDict>, key: &Bound<'_, PyString>, index: usize) -> Result<(), JsonError>;
}

struct NoopKeyCheck;

impl MaybeKeyCheck for NoopKeyCheck {
    fn check(_dict: &Bound<'_, PyDict>, _key: &Bound<'_, PyString>, _index: usize) -> Result<(), JsonError> {
        Ok(())
    }
}

struct DuplicateKeyCheck;

impl MaybeKeyCheck for DuplicateKeyCheck {
    fn check(dict: &Bound<'_, PyDict>, key: &Bound<'_, PyString>, index: usize) -> Result<(), JsonError> {
        if dict.contains(key).map_err(|e| py_err_to_json_err(&e, index))? {
            let key = duplicate_key(key).map_err(|e| py_err_to_json_err(&e, index))?;
            Err(JsonError::new(JsonErrorType::DuplicateKey(key), index))
        } else {
            Ok(())
        }
    }
}

/// Keep the decoded key in the error unless it cannot be represented as a Rust string.
#[cold]
#[inline(never)]
fn duplicate_key(key: &Bound<'_, PyString>) -> Result<String, PyErr> {
    if let Ok(s) = key.to_str() {
        return Ok(s.to_owned());
    }
    let escaped = key
        .call_method1("encode", ("unicode_escape",))?
        .call_method0("decode")?;
    Ok(escaped.cast::<PyString>()?.to_str()?.replace('"', "\\\""))
}

trait MaybeParseNumber {
    fn parse_number<'py>(
        py: Python<'py>,
        parser: &mut Parser,
        peek: Peek,
        allow_inf_nan: bool,
    ) -> Result<Bound<'py, PyAny>, JsonError>;
}

struct ParseNumberLossy;

impl MaybeParseNumber for ParseNumberLossy {
    fn parse_number<'py>(
        py: Python<'py>,
        parser: &mut Parser,
        peek: Peek,
        allow_inf_nan: bool,
    ) -> Result<Bound<'py, PyAny>, JsonError> {
        match parser.consume_number::<NumberAny>(peek.into_inner(), allow_inf_nan) {
            Ok(number) => Ok(number
                .into_pyobject(py)
                .map_err(|e| py_err_to_json_err(&e, parser.index))?
                .into_any()),
            Err(e) => {
                if !peek.is_num() {
                    Err(json_error!(ExpectedSomeValue, parser.index))
                } else {
                    Err(e)
                }
            }
        }
    }
}

struct ParseNumberLossless;

impl MaybeParseNumber for ParseNumberLossless {
    fn parse_number<'py>(
        py: Python<'py>,
        parser: &mut Parser,
        peek: Peek,
        allow_inf_nan: bool,
    ) -> Result<Bound<'py, PyAny>, JsonError> {
        match parser.consume_number::<NumberRange>(peek.into_inner(), allow_inf_nan) {
            Ok(number_range) => {
                let bytes = parser.slice(number_range.range).unwrap();
                let obj = if number_range.is_int {
                    NumberAny::decode(bytes, 0, peek.into_inner(), allow_inf_nan)?
                        .0
                        .into_pyobject(py)
                        .map_err(|e| py_err_to_json_err(&e, parser.index))?
                } else {
                    LosslessFloat::new_unchecked(bytes.to_vec())
                        .into_pyobject(py)
                        .map_err(|e| py_err_to_json_err(&e, parser.index))?
                        .into_any()
                };
                Ok(obj)
            }
            Err(e) => {
                if !peek.is_num() {
                    Err(json_error!(ExpectedSomeValue, parser.index))
                } else {
                    Err(e)
                }
            }
        }
    }
}

struct ParseNumberDecimal;

impl MaybeParseNumber for ParseNumberDecimal {
    fn parse_number<'py>(
        py: Python<'py>,
        parser: &mut Parser,
        peek: Peek,
        allow_inf_nan: bool,
    ) -> Result<Bound<'py, PyAny>, JsonError> {
        match parser.consume_number::<NumberRange>(peek.into_inner(), allow_inf_nan) {
            Ok(number_range) => {
                let bytes = parser.slice(number_range.range).unwrap();
                if number_range.is_int {
                    let obj = NumberAny::decode(bytes, 0, peek.into_inner(), allow_inf_nan)?
                        .0
                        .into_pyobject(py)
                        .map_err(|e| py_err_to_json_err(&e, parser.index))?;
                    Ok(obj.into_any())
                } else {
                    let decimal_type = get_decimal_type(py).map_err(|e| py_err_to_json_err(&e, parser.index))?;
                    // SAFETY: NumberRange::decode has already confirmed that bytes are a valid JSON number,
                    // and therefore valid str
                    let float_str = unsafe { std::str::from_utf8_unchecked(bytes) };
                    decimal_type
                        .call1((float_str,))
                        .map_err(|e| py_err_to_json_err(&e, parser.index))
                }
            }
            Err(e) => {
                if !peek.is_num() {
                    Err(json_error!(ExpectedSomeValue, parser.index))
                } else {
                    Err(e)
                }
            }
        }
    }
}

fn py_err_to_json_err(e: &PyErr, index: usize) -> JsonError {
    JsonError::new(JsonErrorType::InternalError(e.to_string()), index)
}

/// Values for `cargo mutants` to return in place of a function's body: it tries
/// `Bound::from_iter([Default::default()])` for a function returning a `Bound`.
#[cfg(mutants)]
mod mutant_values {
    use pyo3::prelude::*;
    use pyo3::types::{PyString, PyType};

    #[derive(Default)]
    pub struct Seed;

    impl FromIterator<Seed> for Bound<'_, PyAny> {
        fn from_iter<I: IntoIterator<Item = Seed>>(_: I) -> Self {
            // SAFETY: only called in place of a function that was itself called with the GIL held
            let py = unsafe { Python::assume_attached() };
            py.None().into_bound(py)
        }
    }

    impl FromIterator<Seed> for Bound<'_, PyString> {
        fn from_iter<I: IntoIterator<Item = Seed>>(_: I) -> Self {
            // SAFETY: as above
            let py = unsafe { Python::assume_attached() };
            PyString::new(py, "xyzzy")
        }
    }

    impl FromIterator<Seed> for Bound<'_, PyType> {
        fn from_iter<I: IntoIterator<Item = Seed>>(_: I) -> Self {
            // SAFETY: as above
            let py = unsafe { Python::assume_attached() };
            py.get_type::<PyString>()
        }
    }
}
