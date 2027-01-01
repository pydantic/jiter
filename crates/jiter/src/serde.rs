//! A [`serde`] [`Deserializer`](::serde::Deserializer) backed by jiter's parser.
//!
//! Unescaped strings are deserialized zero-copy: the parser leaves them in the input, so a borrowed
//! `&'de str` is handed to [`visit_borrowed_str`]. Escaped strings are decoded onto a scratch tape
//! and passed transiently to [`visit_str`]. Borrowing a string into the target therefore requires
//! the input to outlive the deserialized value.
//!
//! [`visit_borrowed_str`]: ::serde::de::Visitor::visit_borrowed_str
//! [`visit_str`]: ::serde::de::Visitor::visit_str
//!
//! ## Numbers
//!
//! Integers in the `i64` range deserialize losslessly. Larger integers need the `num-bigint`
//! feature (on by default): values widen to `u64`, then `i128`/`u128`, falling back to `f64` past
//! `u128`, and a typed `f64`/`f32` target gets the nearest float. Without it, integers outside the
//! `i64` range error with [`JsonErrorType::NumberOutOfRange`].
//!
//! A `deserialize_any` target sees an integer outside the `i64` and `u64` ranges as an `i128` or
//! `u128`, which serde's buffered formats (untagged and internally tagged enums, flattened fields)
//! do not accept.
//!
//! A number too large for an `f64`, or for an `f32` target, errors with
//! [`JsonErrorType::NumberOutOfRange`], as in `serde_json`.
//!
//! The non-JSON tokens `NaN`/`Infinity`/`-Infinity`, enabled via
//! [`JiterDeserializer::with_allow_inf_nan`], reach a typed `f64`/`f32` target as the real value,
//! but a `deserialize_any` target (which can't hold them) receives the canonical string
//! `"NaN"`/`"Infinity"`/`"-Infinity"`.
//!
//! ```rust
//! use serde::Deserialize;
//!
//! #[derive(Deserialize, PartialEq, Debug)]
//! struct Person<'a> {
//!     name: &'a str,
//!     age: u8,
//! }
//!
//! let person: Person = jiter::serde::from_str(r#"{"name": "John", "age": 43}"#).unwrap();
//! assert_eq!(person, Person { name: "John", age: 43 });
//! ```
//!
//! ## Serializing
//!
//! [`to_vec`], [`to_string`] and [`write_to_vec`] serialize any [`Serialize`](::serde::Serialize)
//! type as compact JSON, with the same output as `serde_json`. They are built on
//! [`JsonWriter`](crate::JsonWriter), which is itself a [`Serializer`](::serde::Serializer).
//!
//! [`to_vec_pretty`], [`to_string_pretty`] and [`write_to_vec_pretty`] do the same for JSON
//! indented by two spaces, with the same output as `serde_json`'s pretty functions.
//!
//! `serde_json`'s `RawValue`, and its `Number` under the `arbitrary_precision` feature, rely on
//! a private arrangement with `serde_json`'s own serializer and are not written as it writes them.

use std::collections::TryReserveError;
use std::fmt::{self, Display};

mod ser;

pub use ser::{to_string, to_string_pretty, to_vec, to_vec_pretty, write_to_vec, write_to_vec_pretty};

use serde::de::{self, Deserializer as _, EnumAccess, IntoDeserializer, MapAccess, SeqAccess, VariantAccess, Visitor};
use serde::forward_to_deserialize_any;

use crate::errors::{DEFAULT_RECURSION_LIMIT, JsonError, JsonErrorType, LinePosition, json_error};
use crate::number_decoder::{NumberAny, NumberFloat, NumberInt};
use crate::parse::{Json, Jsonc, Parser, Peek, Whitespace};
use crate::string_decoder::{StringDecoder, StringOutput, StringOutputType, Tape};
use crate::value::take_value_skip;

/// Ways a JSON value can fail to match an enum's expected shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnumError {
    /// neither a string (unit variant) nor a single-key object
    NotStringOrSingleKeyObject,
    /// the object did not contain exactly one key
    NotSingleKey,
}

impl Display for EnumError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotStringOrSingleKeyObject => "expected a string or single-key object for an enum",
            Self::NotSingleKey => "expected a single-key object for an enum",
        })
    }
}

/// An error from deserializing JSON with [`JiterDeserializer`], or from serializing a value as
/// JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A JSON syntax error from the parser.
    Syntax(JsonError),
    /// A `serde` error (type mismatch, missing field, …) whose byte position isn't yet known.
    Message(String),
    /// A `serde` error (type mismatch, missing field, …) at byte `index`.
    Data { message: String, index: usize },
    /// A malformed enum encoding.
    Enum { kind: EnumError, index: usize },
    /// The memory for the JSON being written could not be allocated.
    Allocation(TryReserveError),
}

impl From<TryReserveError> for Error {
    #[cold]
    fn from(error: TryReserveError) -> Self {
        Self::Allocation(error)
    }
}

impl Error {
    /// The byte index where the error occurred, if known.
    pub fn index(&self) -> Option<usize> {
        match self {
            Self::Syntax(err) => Some(err.index),
            Self::Data { index, .. } | Self::Enum { index, .. } => Some(*index),
            Self::Message(_) | Self::Allocation(_) => None,
        }
    }

    /// Line/column of the error within `data`, if the position is known.
    pub fn get_position(&self, data: &[u8]) -> Option<LinePosition> {
        self.index().map(|index| LinePosition::find(data, index))
    }

    /// The error with its line/column resolved against `data` (when known).
    pub fn description(&self, data: &[u8]) -> String {
        match self {
            Self::Syntax(err) => err.description(data),
            Self::Data { message, index } => format!("{message} at {}", LinePosition::find(data, *index)),
            Self::Enum { kind, index } => format!("{kind} at {}", LinePosition::find(data, *index)),
            Self::Message(message) => message.clone(),
            Self::Allocation(_) => self.to_string(),
        }
    }

    /// Position an as-yet-unpositioned [`Message`](Error::Message) at `index`; a no-op otherwise.
    ///
    /// Called as the error unwinds past the failing value (where the parser is frozen), and once
    /// more at the deserialization boundary to catch any error that bypassed the unwinding path.
    fn with_index(self, index: usize) -> Self {
        match self {
            Self::Message(message) => Self::Data { message, index },
            positioned => positioned,
        }
    }
}

impl Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax(err) => write!(f, "{err}"),
            Self::Data { message, index } => write!(f, "{message} at index {index}"),
            Self::Enum { kind, index } => write!(f, "{kind} at index {index}"),
            Self::Message(message) => f.write_str(message),
            Self::Allocation(err) => write!(f, "cannot allocate the memory for the JSON: {err}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Syntax(err) => Some(err),
            Self::Allocation(err) => Some(err),
            Self::Data { .. } | Self::Enum { .. } | Self::Message(_) => None,
        }
    }
}

impl From<JsonError> for Error {
    fn from(err: JsonError) -> Self {
        Self::Syntax(err)
    }
}

impl de::Error for Error {
    fn custom<T: Display>(msg: T) -> Self {
        // a visitor has only a message; `with_index` supplies the position as the error unwinds
        Self::Message(msg.to_string())
    }
}

/// Deserialize an instance of `T` from a slice of JSON bytes.
pub fn from_slice<'a, T>(data: &'a [u8]) -> Result<T, Error>
where
    T: serde::Deserialize<'a>,
{
    deserialize_complete(JiterDeserializer::new(data))
}

/// Deserialize an instance of `T` from a slice of JSON bytes with comments.
pub fn from_slice_jsonc<'a, T>(data: &'a [u8]) -> Result<T, Error>
where
    T: serde::Deserialize<'a>,
{
    deserialize_complete(JiterDeserializer::new(data).with_allow_comments())
}

fn deserialize_complete<'a, T, W: Whitespace>(mut de: JiterDeserializer<'a, W>) -> Result<T, Error>
where
    T: serde::Deserialize<'a>,
{
    let result = T::deserialize(&mut de);
    // position any error that reached the boundary unpositioned, at where the parser stopped
    let value = result.map_err(|e| e.with_index(de.parser.index))?;
    de.finish()?;
    Ok(value)
}

/// Deserialize an instance of `T` from a string of JSON.
pub fn from_str<'a, T>(data: &'a str) -> Result<T, Error>
where
    T: serde::Deserialize<'a>,
{
    from_slice(data.as_bytes())
}

/// Deserialize an instance of `T` from a string of JSON with comments.
pub fn from_str_jsonc<'a, T>(data: &'a str) -> Result<T, Error>
where
    T: serde::Deserialize<'a>,
{
    from_slice_jsonc(data.as_bytes())
}

/// A [`serde::Deserializer`] backed by jiter's parser.
#[derive(Debug)]
pub struct JiterDeserializer<'j, W: Whitespace = Json> {
    parser: Parser<'j, W>,
    tape: Tape,
    allow_inf_nan: bool,
    /// Max nesting depth; `None` disables the check.
    recursion_limit: Option<usize>,
    /// Current nesting depth.
    depth: usize,
}

impl<'j> JiterDeserializer<'j> {
    /// Construct a new `JiterDeserializer` from a slice of JSON bytes.
    pub fn new(data: &'j [u8]) -> Self {
        Self {
            parser: Parser::new(data),
            tape: Tape::new(),
            allow_inf_nan: false,
            recursion_limit: Some(usize::from(DEFAULT_RECURSION_LIMIT)),
            depth: 0,
        }
    }

    /// Allow `// line` and `/* block */` comments.
    pub fn with_allow_comments(self) -> JiterDeserializer<'j, Jsonc> {
        JiterDeserializer {
            parser: self.parser.into_whitespace(),
            tape: self.tape,
            allow_inf_nan: self.allow_inf_nan,
            recursion_limit: self.recursion_limit,
            depth: self.depth,
        }
    }
}

impl<W: Whitespace> JiterDeserializer<'_, W> {
    /// Allow the non-JSON tokens `NaN`, `Infinity` and `-Infinity` as numbers (off by default).
    pub fn with_allow_inf_nan(mut self) -> Self {
        self.allow_inf_nan = true;
        self
    }

    /// Whether the number at `start` is a `NaN`, `Infinity` or `-Infinity` token.
    fn is_non_finite_token(&self, start: usize) -> bool {
        matches!(
            self.parser.slice(start..start + 2),
            Some([b'N' | b'I', _] | [b'-', b'I'])
        )
    }

    /// Set the max nesting depth (default [`DEFAULT_RECURSION_LIMIT`]); deeper input errors with
    /// [`JsonErrorType::RecursionLimitExceeded`].
    ///
    /// A value that is skipped, such as an unknown field, can nest at most 255 levels below where
    /// the skip starts, whatever limit is set here.
    pub fn with_recursion_limit(mut self, limit: usize) -> Self {
        self.recursion_limit = Some(limit);
        self
    }

    /// Disable the recursion limit; deeply nested input may then overflow the stack.
    ///
    /// A value that is skipped, such as an unknown field, can still nest at most 255 levels below
    /// where the skip starts.
    pub fn disable_recursion_limit(mut self) -> Self {
        self.recursion_limit = None;
        self
    }

    /// Error unless all input has been consumed.
    pub fn finish(&mut self) -> Result<(), Error> {
        self.parser.finish().map_err(Error::from)
    }

    /// Enter a nested array/object, enforcing the recursion limit.
    fn enter(&mut self) -> Result<(), Error> {
        self.depth += 1;
        match self.recursion_limit {
            Some(limit) if self.depth > limit => Err(Error::Syntax(JsonError::new(
                JsonErrorType::RecursionLimitExceeded,
                self.parser.index,
            ))),
            _ => Ok(()),
        }
    }

    /// Leave a nested array/object.
    fn leave(&mut self) {
        self.depth -= 1;
    }

    /// Remaining depth budget for [`take_value_skip`] (`u8`-limited); `u8::MAX` when disabled.
    fn skip_recursion_budget(&self) -> u8 {
        match self.recursion_limit {
            None => u8::MAX,
            Some(limit) => limit.saturating_sub(self.depth).try_into().unwrap_or(u8::MAX),
        }
    }
}

impl<'de, W: Whitespace> de::Deserializer<'de> for &mut JiterDeserializer<'de, W> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        let peek = self.parser.peek()?;
        // value start, used to position a serde error raised by the visitor
        let start = self.parser.index;
        match peek {
            Peek::Null => {
                self.parser.consume_null()?;
                visitor.visit_unit()
            }
            Peek::True => {
                self.parser.consume_true()?;
                visitor.visit_bool(true)
            }
            Peek::False => {
                self.parser.consume_false()?;
                visitor.visit_bool(false)
            }
            Peek::String => {
                let output = self.parser.consume_string::<StringDecoder>(&mut self.tape, false)?;
                visit_str_output(&output, visitor)
            }
            Peek::Array => {
                self.enter()?;
                let mut seq = JiterSeqAccess {
                    de: &mut *self,
                    first: true,
                    ended: false,
                };
                let value = visitor.visit_seq(&mut seq)?;
                // consume `]`, rejecting any elements a fixed-size consumer left behind
                seq.finish()?;
                self.leave();
                Ok(value)
            }
            Peek::Object => {
                self.enter()?;
                let mut map = JiterMapAccess {
                    de: &mut *self,
                    first: true,
                    ended: false,
                    pending_value: false,
                };
                let value = visitor.visit_map(&mut map)?;
                map.finish()?;
                self.leave();
                Ok(value)
            }
            // otherwise a number, or a byte no value starts with
            _ => match self
                .parser
                .consume_number::<NumberAny>(peek.into_inner(), self.allow_inf_nan)
                .map_err(|e| {
                    if peek.is_num() {
                        e
                    } else {
                        json_error!(ExpectedSomeValue, self.parser.index)
                    }
                })? {
                NumberAny::Int(int) => visit_int(int, visitor, start),
                NumberAny::Float(f) if f.is_finite() => visitor.visit_f64(f),
                NumberAny::Float(_) if !self.is_non_finite_token(start) => Err(number_out_of_range(start)),
                // this target can't hold a non-finite float; emit the canonical string instead.
                // typed `f64`/`f32` bypass this via `deserialize_number` and get the real value.
                NumberAny::Float(f) => visitor.visit_borrowed_str(non_finite_str(f)),
            },
        }
        .map_err(|e| e.with_index(start))
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        if self.parser.peek()? == Peek::Null {
            self.parser.consume_null()?;
            visitor.visit_none()
        } else {
            visitor.visit_some(self)
        }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        match self.parser.peek()? {
            // bare string: unit variant
            Peek::String => visitor.visit_enum(JiterEnumAccess { de: self, unit: true }),
            // single-key object: the wrapper counts toward the recursion limit like any nesting,
            // otherwise a recursive enum could bypass the limit and overflow the stack
            Peek::Object => {
                self.enter()?;
                let value = visitor.visit_enum(JiterEnumAccess {
                    de: &mut *self,
                    unit: false,
                })?;
                self.leave();
                Ok(value)
            }
            _ => Err(Error::Enum {
                kind: EnumError::NotStringOrSingleKeyObject,
                index: self.parser.index,
            }),
        }
    }

    /// Typed float target: receives the real value, including non-finite (unlike `deserialize_any`).
    fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        deserialize_number(self, visitor, false)
    }

    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        deserialize_number(self, visitor, true)
    }

    /// Skip the next value without decoding it.
    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        let peek = self.parser.peek()?;
        let recursion_limit = self.skip_recursion_budget();
        take_value_skip(
            peek,
            &mut self.parser,
            &mut self.tape,
            recursion_limit,
            self.allow_inf_nan,
        )?;
        visitor.visit_unit()
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 char str string
        bytes byte_buf unit unit_struct seq tuple tuple_struct map struct identifier
    }
}

/// Deserialize a number for a typed float target, keeping non-finite values as real `f64`s.
///
/// # Arguments
/// - `narrow`: Whether the target is an `f32`.
#[allow(clippy::cast_possible_truncation)]
fn deserialize_number<'de, W: Whitespace, V: Visitor<'de>>(
    de: &mut JiterDeserializer<'de, W>,
    visitor: V,
    narrow: bool,
) -> Result<V::Value, Error> {
    let peek = de.parser.peek()?;
    if peek.is_num() {
        let start = de.parser.index;
        let float = match de
            .parser
            .consume_number::<NumberAny>(peek.into_inner(), de.allow_inf_nan)?
        {
            #[cfg(feature = "num-bigint")]
            NumberAny::Int(NumberInt::BigInt(big)) => {
                use num_traits::ToPrimitive;
                big.to_f64().unwrap_or(f64::NAN)
            }
            // `-0` is read as the integer 0, but its float is negative zero
            NumberAny::Int(NumberInt::Int(0)) if matches!(de.parser.slice(start..start + 1), Some(b"-")) => -0.0,
            NumberAny::Int(int) => return visit_int(int, visitor, start),
            NumberAny::Float(f) => f,
        };
        if float.is_finite() {
            if narrow && (float as f32).is_infinite() {
                // too large for an `f32` is an error, which matches serde_json with its
                // `float_roundtrip` feature; without it serde_json gives infinity
                visit_f32_near_max(de, visitor, start)
            } else {
                visitor.visit_f64(float)
            }
        } else if de.is_non_finite_token(start) {
            visitor.visit_f64(float)
        } else {
            Err(number_out_of_range(start))
        }
    } else {
        // not a number: let `deserialize_any` produce the type error
        (&mut *de).deserialize_any(visitor)
    }
}

/// Visit a number that narrows from `f64` to an infinite `f32`, parsing its text as an `f32`:
/// rounding to `f64` first can turn a number whose nearest `f32` is `f32::MAX` into infinity.
#[cold]
fn visit_f32_near_max<'de, W: Whitespace, V: Visitor<'de>>(
    de: &JiterDeserializer<'de, W>,
    visitor: V,
    start: usize,
) -> Result<V::Value, Error> {
    let nearest = de
        .parser
        .slice(start..de.parser.index)
        .and_then(|number| std::str::from_utf8(number).ok())
        .and_then(|number| number.parse::<f32>().ok());
    match nearest {
        Some(float) if float.is_finite() => visitor.visit_f32(float),
        _ => Err(number_out_of_range(start)),
    }
}

#[cold]
fn number_out_of_range(start: usize) -> Error {
    Error::Syntax(JsonError::new(JsonErrorType::NumberOutOfRange, start))
}

/// Canonical text for a non-finite float.
fn non_finite_str(f: f64) -> &'static str {
    if f.is_nan() {
        "NaN"
    // mutants-equivalent: `< with <=` an infinity is never zero
    } else if f < 0.0 {
        "-Infinity"
    } else {
        "Infinity"
    }
}

/// Visit a decoded string, borrowing from the input when it wasn't escaped.
fn visit_str_output<'de, V: Visitor<'de>>(output: &StringOutput<'_, 'de>, visitor: V) -> Result<V::Value, Error> {
    match &output.data {
        // unescaped: borrow `&'de str`
        StringOutputType::Data(s) => visitor.visit_borrowed_str(s),
        // escaped: transient tape borrow
        StringOutputType::Tape(s) => visitor.visit_str(s),
    }
}

/// Visit an integer, narrowing big ints to the smallest primitive that fits.
#[cfg_attr(not(feature = "num-bigint"), allow(unused_variables))]
fn visit_int<'de, V: Visitor<'de>>(int: NumberInt, visitor: V, start: usize) -> Result<V::Value, Error> {
    match int {
        NumberInt::Int(i) => visitor.visit_i64(i),
        #[cfg(feature = "num-bigint")]
        NumberInt::BigInt(big) => {
            use num_traits::ToPrimitive;
            if let Some(u) = big.to_u64() {
                visitor.visit_u64(u)
            } else if let Some(i) = big.to_i128() {
                visitor.visit_i128(i)
            } else if let Some(u) = big.to_u128() {
                visitor.visit_u128(u)
            } else {
                match big.to_f64() {
                    Some(float) if float.is_finite() => visitor.visit_f64(float),
                    _ => Err(number_out_of_range(start)),
                }
            }
        }
    }
}

struct JiterSeqAccess<'a, 'de, W: Whitespace> {
    de: &'a mut JiterDeserializer<'de, W>,
    first: bool,
    /// `true` once the closing `]` has been consumed.
    ended: bool,
}

impl<W: Whitespace> JiterSeqAccess<'_, '_, W> {
    /// The next element's [`Peek`], or `None` (consuming `]`) at the end.
    fn step(&mut self) -> Result<Option<Peek>, Error> {
        // mutants-timeout: `with Ok(None)` the parser never finishes
        let peek = if std::mem::take(&mut self.first) {
            self.de.parser.array_first()?
        } else {
            self.de.parser.array_step()?
        };
        if peek.is_none() {
            self.ended = true;
        }
        Ok(peek)
    }

    /// Consume `]`; error if elements remain (a fixed-size target took fewer than the array holds).
    fn finish(&mut self) -> Result<(), Error> {
        while !self.ended {
            if self.step()?.is_some() {
                return Err(Error::Syntax(JsonError::new(
                    JsonErrorType::TrailingCharacters,
                    self.de.parser.index,
                )));
            }
        }
        Ok(())
    }
}

impl<'de, W: Whitespace> SeqAccess<'de> for &mut JiterSeqAccess<'_, 'de, W> {
    type Error = Error;

    fn next_element_seed<T: de::DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>, Self::Error> {
        // the parser is left at the next value, which `deserialize_any`'s `peek` reads idempotently
        match self.step()? {
            Some(_) => seed.deserialize(&mut *self.de).map(Some),
            None => Ok(None),
        }
    }
}

struct JiterMapAccess<'a, 'de, W: Whitespace> {
    de: &'a mut JiterDeserializer<'de, W>,
    first: bool,
    /// `true` once the closing `}` has been consumed.
    ended: bool,
    /// `true` while a key has been read and its value has not.
    pending_value: bool,
}

impl<'de, W: Whitespace> JiterMapAccess<'_, 'de, W> {
    /// The next key, with its colon consumed, or `None` (consuming `}`) at the end.
    fn step(&mut self) -> Result<Option<StringOutput<'_, 'de>>, Error> {
        if std::mem::take(&mut self.pending_value) {
            <de::IgnoredAny as de::Deserialize>::deserialize(&mut *self.de)?;
        }
        let output = if std::mem::take(&mut self.first) {
            self.de.parser.object_first::<StringDecoder>(&mut self.de.tape)?
        } else {
            self.de.parser.object_step::<StringDecoder>(&mut self.de.tape)?
        };
        self.ended = output.is_none();
        self.pending_value = output.is_some();
        Ok(output)
    }

    /// Consume `}`; error if a value or members remain (the visitor took fewer than the object holds).
    fn finish(&mut self) -> Result<(), Error> {
        let unread_value = self.pending_value;
        if !self.ended && (self.step()?.is_some() || unread_value) {
            return Err(Error::Syntax(JsonError::new(
                JsonErrorType::TrailingCharacters,
                self.de.parser.index,
            )));
        }
        Ok(())
    }
}

impl<'de, W: Whitespace> MapAccess<'de> for &mut JiterMapAccess<'_, 'de, W> {
    type Error = Error;

    fn next_key_seed<K: de::DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Self::Error> {
        // the key parse also consumes the colon; the key is fully deserialized here, before the
        // value reuses the tape, so a tape-backed key is safe
        match self.step()? {
            Some(output) => seed.deserialize(MapKeyDeserializer { key: output.data }).map(Some),
            None => Ok(None),
        }
    }

    fn next_value_seed<V: de::DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Self::Error> {
        if !std::mem::take(&mut self.pending_value) {
            return Err(de::Error::custom("map value requested without a key"));
        }
        seed.deserialize(&mut *self.de)
    }
}

/// Deserializer for object keys: borrows the key string, or parses it for primitive targets.
struct MapKeyDeserializer<'t, 'de> {
    key: StringOutputType<'t, 'de>,
}

impl MapKeyDeserializer<'_, '_> {
    fn as_str(&self) -> &str {
        match self.key {
            StringOutputType::Tape(s) | StringOutputType::Data(s) => s,
        }
    }
}

/// Whether `key` is spelled as a JSON integer, `-?(0|[1-9][0-9]*)` other than `-0`.
fn is_json_int(key: &str) -> bool {
    let digits = key.strip_prefix('-').unwrap_or(key).as_bytes();
    match digits {
        [b'0'] => digits.len() == key.len(),
        [b'1'..=b'9', rest @ ..] => rest.iter().all(u8::is_ascii_digit),
        _ => false,
    }
}

/// Whether `key` is spelled as a JSON number.
fn is_json_number(key: &str) -> bool {
    NumberFloat::from_bytes(key.as_bytes(), false).is_ok()
}

/// Whether `key` is spelled as a JSON number and `value`, parsed from it, did not overflow.
fn is_finite_json_number<T: Into<f64> + Copy>(key: &str, value: &T) -> bool {
    Into::<f64>::into(*value).is_finite() && is_json_number(key)
}

macro_rules! deserialize_key_parsed {
    ($method:ident, $visit:ident, $ty:ty, $is_json:expr) => {
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            let key = self.as_str();
            match key.parse::<$ty>() {
                Ok(value) if $is_json(key, &value) => visitor.$visit(value),
                _ => self.deserialize_any(visitor),
            }
        }
    };
}

impl<'de> de::Deserializer<'de> for MapKeyDeserializer<'_, 'de> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        match self.key {
            StringOutputType::Data(s) => visitor.visit_borrowed_str(s),
            StringOutputType::Tape(s) => visitor.visit_str(s),
        }
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        // the key string is the (unit) variant name
        let de: de::value::StrDeserializer<Error> = self.as_str().into_deserializer();
        de.deserialize_enum(name, variants, visitor)
    }

    // parse the key string for primitive targets (e.g. integer keys); fall back to the string on
    // failure so the visitor reports the type error
    deserialize_key_parsed!(deserialize_bool, visit_bool, bool, |_, _| true);
    deserialize_key_parsed!(deserialize_i8, visit_i8, i8, |key, _| is_json_int(key));
    deserialize_key_parsed!(deserialize_i16, visit_i16, i16, |key, _| is_json_int(key));
    deserialize_key_parsed!(deserialize_i32, visit_i32, i32, |key, _| is_json_int(key));
    deserialize_key_parsed!(deserialize_i64, visit_i64, i64, |key, _| is_json_int(key));
    deserialize_key_parsed!(deserialize_i128, visit_i128, i128, |key, _| is_json_int(key));
    deserialize_key_parsed!(deserialize_u8, visit_u8, u8, |key, _| is_json_int(key));
    deserialize_key_parsed!(deserialize_u16, visit_u16, u16, |key, _| is_json_int(key));
    deserialize_key_parsed!(deserialize_u32, visit_u32, u32, |key, _| is_json_int(key));
    deserialize_key_parsed!(deserialize_u64, visit_u64, u64, |key, _| is_json_int(key));
    deserialize_key_parsed!(deserialize_u128, visit_u128, u128, |key, _| is_json_int(key));
    deserialize_key_parsed!(deserialize_f32, visit_f32, f32, is_finite_json_number);
    deserialize_key_parsed!(deserialize_f64, visit_f64, f64, is_finite_json_number);

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_some(self)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        visitor.visit_newtype_struct(self)
    }

    forward_to_deserialize_any! {
        char str string bytes byte_buf unit unit_struct
        seq tuple tuple_struct map struct identifier ignored_any
    }
}

struct JiterEnumAccess<'a, 'de, W: Whitespace> {
    de: &'a mut JiterDeserializer<'de, W>,
    /// `true` for the bare-string (unit variant) form.
    unit: bool,
}

impl<'a, 'de, W: Whitespace> EnumAccess<'de> for JiterEnumAccess<'a, 'de, W> {
    type Error = Error;
    type Variant = JiterVariantAccess<'a, 'de, W>;

    fn variant_seed<V: de::DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self::Variant), Self::Error> {
        let key = if self.unit {
            self.de
                .parser
                .consume_string::<StringDecoder>(&mut self.de.tape, false)?
                .data
        } else {
            let start = self.de.parser.index;
            // consumes `{` and the variant key, leaving the parser at the variant's value
            match self.de.parser.object_first::<StringDecoder>(&mut self.de.tape)? {
                Some(output) => output.data,
                None => {
                    return Err(Error::Enum {
                        kind: EnumError::NotSingleKey,
                        index: start,
                    });
                }
            }
        };
        let value = seed.deserialize(MapKeyDeserializer { key })?;
        Ok((
            value,
            JiterVariantAccess {
                de: self.de,
                unit: self.unit,
            },
        ))
    }
}

struct JiterVariantAccess<'a, 'de, W: Whitespace> {
    de: &'a mut JiterDeserializer<'de, W>,
    unit: bool,
}

impl<W: Whitespace> JiterVariantAccess<'_, '_, W> {
    /// Error if the variant was a bare string, which carries no content for `expected` to read.
    fn content(&self, expected: &'static str) -> Result<(), Error> {
        if self.unit {
            Err(de::Error::invalid_type(de::Unexpected::UnitVariant, &expected))
        } else {
            Ok(())
        }
    }

    /// Consume the closing `}` of an object variant, erroring on extra keys.
    fn finish(&mut self) -> Result<(), Error> {
        if self.unit {
            Ok(())
        } else {
            match self.de.parser.object_step::<StringDecoder>(&mut self.de.tape)? {
                None => Ok(()),
                Some(_) => Err(Error::Enum {
                    kind: EnumError::NotSingleKey,
                    index: self.de.parser.index,
                }),
            }
        }
    }
}

impl<'de, W: Whitespace> VariantAccess<'de> for JiterVariantAccess<'_, 'de, W> {
    type Error = Error;

    fn unit_variant(mut self) -> Result<(), Self::Error> {
        if self.unit {
            // bare-string form
            Ok(())
        } else {
            // object form: the content must be `()` (i.e. `null`); consume it, then close the object
            <() as de::Deserialize>::deserialize(&mut *self.de)?;
            self.finish()
        }
    }

    fn newtype_variant_seed<T: de::DeserializeSeed<'de>>(mut self, seed: T) -> Result<T::Value, Self::Error> {
        self.content("newtype variant")?;
        let value = seed.deserialize(&mut *self.de)?;
        self.finish()?;
        Ok(value)
    }

    fn tuple_variant<V: Visitor<'de>>(mut self, _len: usize, visitor: V) -> Result<V::Value, Self::Error> {
        self.content("tuple variant")?;
        let value = (&mut *self.de).deserialize_seq(visitor)?;
        self.finish()?;
        Ok(value)
    }

    fn struct_variant<V: Visitor<'de>>(
        mut self,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.content("struct variant")?;
        let value = (&mut *self.de).deserialize_map(visitor)?;
        self.finish()?;
        Ok(value)
    }
}
