use std::fmt::Display;

use serde::ser::{self, Impossible, Serialize};

use super::Error;
use crate::JsonWriter;

impl ser::Error for Error {
    fn custom<T: Display>(msg: T) -> Self {
        Self::Message(msg.to_string())
    }
}

/// Serialize `value` as compact JSON.
///
/// The output is the same, byte for byte, as that of `serde_json::to_vec`. That includes writing
/// `NaN` and infinite floats as `null`, and failing for a map whose keys are not strings, numbers
/// or booleans.
///
/// The exceptions are two types of `serde_json`'s own, which rely on a private arrangement with
/// its serializer: `RawValue`, and `Number` under its `arbitrary_precision` feature.
///
/// ```
/// use serde::Serialize;
///
/// #[derive(Serialize)]
/// struct Person<'a> {
///     name: &'a str,
///     age: u8,
/// }
///
/// let json = jiter::serde::to_vec(&Person { name: "John", age: 43 }).unwrap();
/// assert_eq!(json, br#"{"name":"John","age":43}"#);
/// ```
pub fn to_vec<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, Error> {
    let mut json = Vec::with_capacity(1024);
    write_to_vec(&mut json, value)?;
    Ok(json)
}

/// Serialize `value` as compact JSON, see [`to_vec`].
pub fn to_string<T: Serialize + ?Sized>(value: &T) -> Result<String, Error> {
    to_vec(value).map(into_string)
}

/// The JSON written by a [`JsonWriter`] as a `String`, without checking that it is UTF-8.
fn into_string(json: Vec<u8>) -> String {
    debug_assert!(std::str::from_utf8(&json).is_ok());
    // SAFETY: a `JsonWriter` writes ASCII of its own and bytes copied from a `&str`, each `&str`
    // whole or as the escapes of its characters, so what it writes into an empty `Vec` is UTF-8
    unsafe { String::from_utf8_unchecked(json) }
}

/// Serialize `value` as compact JSON onto the end of `buf`, see [`to_vec`].
///
/// `buf` is left as it was if serialization fails.
pub fn write_to_vec<T: Serialize + ?Sized>(buf: &mut Vec<u8>, value: &T) -> Result<(), Error> {
    let len = buf.len();
    let mut writer = JsonWriter::new(buf);
    let result = value.serialize(&mut writer);
    writer.finish();
    if result.is_err() {
        buf.truncate(len);
    }
    result
}

/// A [`JsonWriter`] is a `serde` serializer, each value serialized into it is written as the
/// next JSON value.
impl<'a> ser::Serializer for &'a mut JsonWriter<'_> {
    type Ok = ();
    type Error = Error;

    type SerializeSeq = Compound<'a>;
    type SerializeTuple = Compound<'a>;
    type SerializeTupleStruct = Compound<'a>;
    type SerializeTupleVariant = Variant<'a>;
    type SerializeMap = Compound<'a>;
    type SerializeStruct = Compound<'a>;
    type SerializeStructVariant = Variant<'a>;

    #[inline]
    fn serialize_bool(self, v: bool) -> Result<(), Error> {
        self.write_bool(v);
        Ok(())
    }

    #[inline]
    fn serialize_i8(self, v: i8) -> Result<(), Error> {
        self.write_i64(v.into());
        Ok(())
    }

    #[inline]
    fn serialize_i16(self, v: i16) -> Result<(), Error> {
        self.write_i64(v.into());
        Ok(())
    }

    #[inline]
    fn serialize_i32(self, v: i32) -> Result<(), Error> {
        self.write_i64(v.into());
        Ok(())
    }

    #[inline]
    fn serialize_i64(self, v: i64) -> Result<(), Error> {
        self.write_i64(v);
        Ok(())
    }

    fn serialize_i128(self, v: i128) -> Result<(), Error> {
        self.write_i128(v);
        Ok(())
    }

    #[inline]
    fn serialize_u8(self, v: u8) -> Result<(), Error> {
        self.write_u64(v.into());
        Ok(())
    }

    #[inline]
    fn serialize_u16(self, v: u16) -> Result<(), Error> {
        self.write_u64(v.into());
        Ok(())
    }

    #[inline]
    fn serialize_u32(self, v: u32) -> Result<(), Error> {
        self.write_u64(v.into());
        Ok(())
    }

    #[inline]
    fn serialize_u64(self, v: u64) -> Result<(), Error> {
        self.write_u64(v);
        Ok(())
    }

    fn serialize_u128(self, v: u128) -> Result<(), Error> {
        self.write_u128(v);
        Ok(())
    }

    #[inline]
    fn serialize_f32(self, v: f32) -> Result<(), Error> {
        self.write_f32(v);
        Ok(())
    }

    #[inline]
    fn serialize_f64(self, v: f64) -> Result<(), Error> {
        self.write_f64(v);
        Ok(())
    }

    #[inline]
    fn serialize_char(self, v: char) -> Result<(), Error> {
        self.write_str(v.encode_utf8(&mut [0; 4]));
        Ok(())
    }

    #[inline]
    fn serialize_str(self, v: &str) -> Result<(), Error> {
        self.write_str(v);
        Ok(())
    }

    fn serialize_bytes(self, v: &[u8]) -> Result<(), Error> {
        self.start_array();
        for byte in v {
            self.write_u64((*byte).into());
        }
        self.end_array();
        Ok(())
    }

    #[inline]
    fn serialize_none(self) -> Result<(), Error> {
        self.write_null();
        Ok(())
    }

    #[inline]
    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<(), Error> {
        value.serialize(self)
    }

    #[inline]
    fn serialize_unit(self) -> Result<(), Error> {
        self.write_null();
        Ok(())
    }

    #[inline]
    fn serialize_unit_struct(self, _name: &'static str) -> Result<(), Error> {
        self.write_null();
        Ok(())
    }

    #[inline]
    fn serialize_unit_variant(self, _name: &'static str, _index: u32, variant: &'static str) -> Result<(), Error> {
        self.write_str(variant);
        Ok(())
    }

    #[inline]
    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, _name: &'static str, value: &T) -> Result<(), Error> {
        value.serialize(self)
    }

    #[inline]
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        self.start_object();
        self.write_key(variant);
        value.serialize(&mut *self)?;
        self.end_object();
        Ok(())
    }

    #[inline]
    fn serialize_seq(self, _len: Option<usize>) -> Result<Compound<'a>, Error> {
        self.start_array();
        Ok(Compound::new(self))
    }

    #[inline]
    fn serialize_tuple(self, _len: usize) -> Result<Compound<'a>, Error> {
        self.start_array();
        Ok(Compound::new(self))
    }

    #[inline]
    fn serialize_tuple_struct(self, _name: &'static str, _len: usize) -> Result<Compound<'a>, Error> {
        self.start_array();
        Ok(Compound::new(self))
    }

    #[inline]
    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        _len: usize,
    ) -> Result<Variant<'a>, Error> {
        self.start_object();
        self.write_key(variant);
        self.start_array();
        Ok(Variant(Compound::new(self)))
    }

    #[inline]
    fn serialize_map(self, _len: Option<usize>) -> Result<Compound<'a>, Error> {
        self.start_object();
        Ok(Compound::new(self))
    }

    #[inline]
    fn serialize_struct(self, _name: &'static str, _len: usize) -> Result<Compound<'a>, Error> {
        self.start_object();
        Ok(Compound::new(self))
    }

    #[inline]
    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        _len: usize,
    ) -> Result<Variant<'a>, Error> {
        self.start_object();
        self.write_key(variant);
        self.start_object();
        Ok(Variant(Compound::new(self)))
    }
}

/// An array or object being written, which knows whether anything has been written in it.
///
/// It has a writer of its own, see [`JsonWriter::nested`].
pub struct Compound<'a> {
    parent: &'a mut usize,
    writer: JsonWriter<'a>,
    empty: bool,
}

impl<'a> Compound<'a> {
    #[inline(always)]
    fn new(parent: &'a mut JsonWriter<'_>) -> Self {
        let (writer, parent) = parent.split();
        Self {
            parent,
            writer,
            empty: true,
        }
    }

    #[inline(always)]
    fn finish(self) {
        *self.parent = self.writer.position();
    }
}

/// The contents of a tuple or struct variant, which are inside the object naming the variant.
pub struct Variant<'a>(Compound<'a>);

impl ser::SerializeSeq for Compound<'_> {
    type Ok = ();
    type Error = Error;

    #[inline]
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.empty = false;
        value.serialize(&mut self.writer)
    }

    #[inline]
    fn end(mut self) -> Result<(), Error> {
        self.writer.end_array_of(self.empty);
        self.finish();
        Ok(())
    }
}

impl ser::SerializeTuple for Compound<'_> {
    type Ok = ();
    type Error = Error;

    #[inline]
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.empty = false;
        value.serialize(&mut self.writer)
    }

    #[inline]
    fn end(mut self) -> Result<(), Error> {
        self.writer.end_array_of(self.empty);
        self.finish();
        Ok(())
    }
}

impl ser::SerializeTupleStruct for Compound<'_> {
    type Ok = ();
    type Error = Error;

    #[inline]
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.empty = false;
        value.serialize(&mut self.writer)
    }

    #[inline]
    fn end(mut self) -> Result<(), Error> {
        self.writer.end_array_of(self.empty);
        self.finish();
        Ok(())
    }
}

impl ser::SerializeMap for Compound<'_> {
    type Ok = ();
    type Error = Error;

    #[inline]
    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), Error> {
        self.empty = false;
        key.serialize(KeySerializer(&mut self.writer))
    }

    #[inline]
    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        value.serialize(&mut self.writer)
    }

    #[inline]
    fn end(mut self) -> Result<(), Error> {
        self.writer.end_object_of(self.empty);
        self.finish();
        Ok(())
    }
}

impl ser::SerializeStruct for Compound<'_> {
    type Ok = ();
    type Error = Error;

    #[inline]
    fn serialize_field<T: Serialize + ?Sized>(&mut self, key: &'static str, value: &T) -> Result<(), Error> {
        self.empty = false;
        self.writer.write_key(key);
        value.serialize(&mut self.writer)
    }

    #[inline]
    fn end(mut self) -> Result<(), Error> {
        self.writer.end_object_of(self.empty);
        self.finish();
        Ok(())
    }
}

impl ser::SerializeTupleVariant for Variant<'_> {
    type Ok = ();
    type Error = Error;

    #[inline]
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.0.empty = false;
        value.serialize(&mut self.0.writer)
    }

    #[inline]
    fn end(mut self) -> Result<(), Error> {
        self.0.writer.end_array_of(self.0.empty);
        self.0.writer.end_object_of(false);
        self.0.finish();
        Ok(())
    }
}

impl ser::SerializeStructVariant for Variant<'_> {
    type Ok = ();
    type Error = Error;

    #[inline]
    fn serialize_field<T: Serialize + ?Sized>(&mut self, key: &'static str, value: &T) -> Result<(), Error> {
        self.0.empty = false;
        self.0.writer.write_key(key);
        value.serialize(&mut self.0.writer)
    }

    #[inline]
    fn end(mut self) -> Result<(), Error> {
        self.0.writer.end_object_of(self.0.empty);
        self.0.writer.end_object_of(false);
        self.0.finish();
        Ok(())
    }
}

/// Writes the key of a map, JSON only has strings for those so numbers and booleans are quoted.
struct KeySerializer<'a, 'b>(&'a mut JsonWriter<'b>);

fn key_must_be_a_string() -> Error {
    Error::Message("key must be a string".to_owned())
}

fn float_key_must_be_finite() -> Error {
    Error::Message("float key must be finite (got NaN or +/-inf)".to_owned())
}

impl ser::Serializer for KeySerializer<'_, '_> {
    type Ok = ();
    type Error = Error;

    type SerializeSeq = Impossible<(), Error>;
    type SerializeTuple = Impossible<(), Error>;
    type SerializeTupleStruct = Impossible<(), Error>;
    type SerializeTupleVariant = Impossible<(), Error>;
    type SerializeMap = Impossible<(), Error>;
    type SerializeStruct = Impossible<(), Error>;
    type SerializeStructVariant = Impossible<(), Error>;

    #[inline]
    fn serialize_str(self, v: &str) -> Result<(), Error> {
        self.0.write_key(v);
        Ok(())
    }

    fn serialize_bool(self, v: bool) -> Result<(), Error> {
        self.0.write_key(if v { "true" } else { "false" });
        Ok(())
    }

    fn serialize_i8(self, v: i8) -> Result<(), Error> {
        self.0.write_key_i64(v.into());
        Ok(())
    }

    fn serialize_i16(self, v: i16) -> Result<(), Error> {
        self.0.write_key_i64(v.into());
        Ok(())
    }

    fn serialize_i32(self, v: i32) -> Result<(), Error> {
        self.0.write_key_i64(v.into());
        Ok(())
    }

    fn serialize_i64(self, v: i64) -> Result<(), Error> {
        self.0.write_key_i64(v);
        Ok(())
    }

    fn serialize_i128(self, v: i128) -> Result<(), Error> {
        self.0.write_key(&v.to_string());
        Ok(())
    }

    fn serialize_u8(self, v: u8) -> Result<(), Error> {
        self.0.write_key_u64(v.into());
        Ok(())
    }

    fn serialize_u16(self, v: u16) -> Result<(), Error> {
        self.0.write_key_u64(v.into());
        Ok(())
    }

    fn serialize_u32(self, v: u32) -> Result<(), Error> {
        self.0.write_key_u64(v.into());
        Ok(())
    }

    fn serialize_u64(self, v: u64) -> Result<(), Error> {
        self.0.write_key_u64(v);
        Ok(())
    }

    fn serialize_u128(self, v: u128) -> Result<(), Error> {
        self.0.write_key(&v.to_string());
        Ok(())
    }

    fn serialize_f32(self, v: f32) -> Result<(), Error> {
        if v.is_finite() {
            self.0.write_key_float(v);
            Ok(())
        } else {
            Err(float_key_must_be_finite())
        }
    }

    fn serialize_f64(self, v: f64) -> Result<(), Error> {
        if v.is_finite() {
            self.0.write_key_float(v);
            Ok(())
        } else {
            Err(float_key_must_be_finite())
        }
    }

    fn serialize_char(self, v: char) -> Result<(), Error> {
        self.0.write_key(v.encode_utf8(&mut [0; 4]));
        Ok(())
    }

    fn serialize_bytes(self, _v: &[u8]) -> Result<(), Error> {
        Err(key_must_be_a_string())
    }

    fn serialize_none(self) -> Result<(), Error> {
        Err(key_must_be_a_string())
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<(), Error> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<(), Error> {
        Err(key_must_be_a_string())
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<(), Error> {
        Err(key_must_be_a_string())
    }

    fn serialize_unit_variant(self, _name: &'static str, _index: u32, variant: &'static str) -> Result<(), Error> {
        self.0.write_key(variant);
        Ok(())
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, _name: &'static str, value: &T) -> Result<(), Error> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        _index: u32,
        _variant: &'static str,
        _value: &T,
    ) -> Result<(), Error> {
        Err(key_must_be_a_string())
    }

    fn serialize_seq(self, _len: Option<usize>) -> Result<Self::SerializeSeq, Error> {
        Err(key_must_be_a_string())
    }

    fn serialize_tuple(self, _len: usize) -> Result<Self::SerializeTuple, Error> {
        Err(key_must_be_a_string())
    }

    fn serialize_tuple_struct(self, _name: &'static str, _len: usize) -> Result<Self::SerializeTupleStruct, Error> {
        Err(key_must_be_a_string())
    }

    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleVariant, Error> {
        Err(key_must_be_a_string())
    }

    fn serialize_map(self, _len: Option<usize>) -> Result<Self::SerializeMap, Error> {
        Err(key_must_be_a_string())
    }

    fn serialize_struct(self, _name: &'static str, _len: usize) -> Result<Self::SerializeStruct, Error> {
        Err(key_must_be_a_string())
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStructVariant, Error> {
        Err(key_must_be_a_string())
    }
}
