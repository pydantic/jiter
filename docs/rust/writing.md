---
description: "Write JSON in Rust one value at a time with JsonWriter, appending to a byte vector without building a tree, with compact, indented or custom layouts."
---

# Writing JSON

[`JsonWriter`](api/writer.md#jsonwriter) appends JSON to a `Vec<u8>`, one value at a time.
It is the mirror of [`Jiter`](iterator.md): you make the calls in the order of the document, and nothing is built in
between.

```rust
use jiter::JsonWriter;

let mut json = Vec::new();
let mut writer = JsonWriter::new(&mut json);
writer.start_object().unwrap();
writer.write_key("name").unwrap();
writer.write_str("John Doe").unwrap();
writer.write_key("age").unwrap();
writer.write_u64(43).unwrap();
writer.write_key("phones").unwrap();
writer.start_array().unwrap();
writer.write_str("+44 1234567").unwrap();
writer.write_str("+44 2345678").unwrap();
writer.end_array().unwrap();
writer.end_object().unwrap();
writer.finish();

assert_eq!(json, br#"{"name":"John Doe","age":43,"phones":["+44 1234567","+44 2345678"]}"#);
```

To serialize a type which implements serde's `Serialize`, use [`jiter::serde::to_vec`](serde.md#serializing).
To serialize a [`JsonValue`](json-value.md#writing-a-value-back), use [`JsonValue::to_json`](api/value.md#to_json) or [`to_json_pretty`](api/value.md#to_json_pretty).

## The rules

- Call [`write_key`](api/writer.md#write_key) before each value of an object, and put the items of an array between
  [`start_array`](api/writer.md#start_array) and [`end_array`](api/writer.md#end_array).
  The writer adds the commas and colons.
- Call [`finish`](api/writer.md#finish) when the value is complete.
  Until then the contents of the `Vec` are not specified.
- The writer does not check that the calls describe a valid document.
  A value in an object with no key before it, or an `end_array` with no `start_array`, gives malformed JSON and no
  error.

[`JsonWriter::new`](api/writer.md#new) appends, so anything already in the `Vec` is kept in front of the JSON.

## Errors

Every method that writes returns a `Result`, and the only error is that the buffer could not be made longer.
For a `Vec<u8>` that is a [`TryReserveError`](https://doc.rust-lang.org/std/collections/struct.TryReserveError.html),
when the memory cannot be allocated.
[Another buffer](#other-buffers) has an error type of its own, and can refuse to grow for a reason of its own, such
as a limit on its size.

After an error the document is incomplete, and the writer should not be written to again.
`finish` can still be called, and leaves the buffer holding what was in it before the writer was made, followed by
some part of the JSON.

[`JsonValue::to_json`](api/value.md#to_json) and [`to_json_pretty`](api/value.md#to_json_pretty) have no error to return, and panic if the memory
cannot be allocated.
[`JsonValue::write_json`](api/value.md#write_json) returns the error.

## Values

| Method                                                                                                                                                             | Writes                               |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------ |
| [`write_null`](api/writer.md#write_null)                                                                                                                           | `null`                               |
| [`write_bool`](api/writer.md#write_bool)                                                                                                                           | `true` or `false`                    |
| [`write_i64`](api/writer.md#write_i64), [`write_u64`](api/writer.md#write_u64), [`write_i128`](api/writer.md#write_i128), [`write_u128`](api/writer.md#write_u128) | an integer                           |
| [`write_f64`](api/writer.md#write_f64), [`write_f32`](api/writer.md#write_f32)                                                                                     | a float                              |
| [`write_str`](api/writer.md#write_str)                                                                                                                             | a string, with quotes and escapes    |
| [`write_raw`](api/writer.md#write_raw)                                                                                                                             | text which is already JSON, as it is |

A float is written as the shortest decimal which parses back to the same value.

`NaN` and the infinities are not JSON, and `write_f64` and `write_f32` write them as `null`.

```rust
use jiter::JsonWriter;

let mut json = Vec::new();
let mut writer = JsonWriter::new(&mut json);
writer.start_array().unwrap();
writer.write_f64(0.1 + 0.2).unwrap();
writer.write_f64(1e21).unwrap();
writer.write_f64(f64::NAN).unwrap();
writer.write_str("tab\t \"quoted\" é").unwrap();
writer.end_array().unwrap();
writer.finish();

assert_eq!(String::from_utf8(json).unwrap(), r#"[0.30000000000000004,1e+21,null,"tab\t \"quoted\" é"]"#);
```

Strings are escaped as `serde_json` escapes them: quotes, backslashes and control characters, and nothing else.
Characters outside ASCII are written as UTF-8, not as `\u` escapes.

### Raw JSON

[`write_raw`](api/writer.md#write_raw) copies text into the output without looking at it, for JSON you already have as text.
It has to be one complete JSON value.

```rust
use jiter::JsonWriter;

let cached = r#"{"id":7,"tags":["a","b"]}"#;

let mut json = Vec::new();
let mut writer = JsonWriter::new(&mut json);
writer.start_object().unwrap();
writer.write_key("count").unwrap();
writer.write_u64(1).unwrap();
writer.write_key("item").unwrap();
writer.write_raw(cached).unwrap();
writer.end_object().unwrap();
writer.finish();

assert_eq!(json, br#"{"count":1,"item":{"id":7,"tags":["a","b"]}}"#);
```

### Integer keys

JSON object keys are strings.
[`write_key_u64`](api/writer.md#write_key_u64) and [`write_key_i64`](api/writer.md#write_key_i64) write an integer as a key, in quotes, without making a `String` of it
first.

```rust
use jiter::JsonWriter;

let mut json = Vec::new();
let mut writer = JsonWriter::new(&mut json);
writer.start_object().unwrap();
writer.write_key_u64(404).unwrap();
writer.write_str("not found").unwrap();
writer.end_object().unwrap();
writer.finish();

assert_eq!(json, br#"{"404":"not found"}"#);
```

## Empty containers

[`end_array`](api/writer.md#end_array) and [`end_object`](api/writer.md#end_object) find out for themselves whether anything was written since the
matching start.
[`end_array_of(empty)`](api/writer.md#end_array_of) and [`end_object_of(empty)`](api/writer.md#end_object_of) take that from you instead, which saves the check when you already
know, for example from the length of the collection you are writing.
Passing the wrong value gives malformed JSON.

## Indented output

[`JsonWriter::new`](api/writer.md#new) writes compact JSON, with no whitespace anywhere.
[`JsonWriter::pretty(buf, indent)`](api/writer.md#pretty) writes each array item and object member on a line of its own, indented by `indent`
spaces for each level of nesting, with a space after the colon of a key.
The calls are the same.

```rust
use jiter::JsonWriter;

let mut json = Vec::new();
let mut writer = JsonWriter::pretty(&mut json, 2);
writer.start_object().unwrap();
writer.write_key("name").unwrap();
writer.write_str("jiter").unwrap();
writer.write_key("versions").unwrap();
writer.start_array().unwrap();
writer.write_u64(1).unwrap();
writer.write_f64(2.5).unwrap();
writer.end_array().unwrap();
writer.write_key("tags").unwrap();
writer.start_array().unwrap();
writer.end_array().unwrap();
writer.end_object().unwrap();
writer.finish();

let expected = r#"{
  "name": "jiter",
  "versions": [
    1,
    2.5
  ],
  "tags": []
}"#;
assert_eq!(String::from_utf8(json).unwrap(), expected);
```

Empty arrays and objects are written as `[]` and `{}`.
`write_raw` copies its text as it is, so the whitespace inside it is not changed.

The two kinds of writer are different types: `JsonWriter<'a>` is the compact one, and `pretty` returns a
`JsonWriter<'a, PrettyFormat>`.
A function which takes either is generic over [`JsonFormat`](api/writer.md#jsonformat).

## Another layout

[`CustomFormat`](api/writer.md#customformat) changes how the JSON is written: the separators, the indentation and the escaping.
[`CustomFormat::new()`](api/writer.md#new_3) writes compact JSON, and each of its methods changes one thing:

- [`separators(item, key)`](api/writer.md#separators) sets what goes between two items, and between a key and its value.
- [`indent(indent)`](api/writer.md#indent) puts each item on a line of its own, after `indent` repeated once for each level of
  nesting. It can be any string, a tab for example.
- [`ensure_ascii(true)`](api/writer.md#ensure_ascii) writes each character of a string that is not ASCII as a `\uXXXX` escape, or a
  pair of them for a character outside the basic multilingual plane.
- [`escape_delete(true)`](api/writer.md#escape_delete_1) also writes U+007F as `\u007f` when `ensure_ascii` is on.

Make a writer from it with [`JsonWriter::with_format`](api/writer.md#with_format).
This writes what Python's `json.dumps` writes by default:

```rust
use jiter::{CustomFormat, JsonWriter};

let format = CustomFormat::new().separators(", ", ": ").ensure_ascii(true).escape_delete(true);

let mut json = Vec::new();
let mut writer = JsonWriter::with_format(&mut json, format);
writer.start_object().unwrap();
writer.write_key("name").unwrap();
writer.write_str("Zoë").unwrap();
writer.write_key("ids").unwrap();
writer.start_array().unwrap();
writer.write_u64(1).unwrap();
writer.write_u64(2).unwrap();
writer.end_array().unwrap();
writer.end_object().unwrap();
writer.finish();

assert_eq!(json, br#"{"name": "Zo\u00eb", "ids": [1, 2]}"#);
```

The separators are written exactly as given, and nothing checks that the result is valid JSON.
Numbers are written the same way in every format. To write a float differently, format it yourself and write it with
[`write_raw`](api/writer.md#write_raw).

A `CustomFormat` writer is slower than one from [`JsonWriter::new`](api/writer.md#new) or [`JsonWriter::pretty`](api/writer.md#pretty), so use
those when they give the output you want.

### ASCII output

When only the escaping needs to change, wrap the compact or indented format in an
[`AsciiFormat`](api/writer.md#asciiformat).
The JSON is laid out exactly as the wrapped format lays it out, and every character that is not ASCII is written as a
`\uXXXX` escape.
Strings that are already ASCII are written almost as fast as without the wrapper.
[`escape_delete(true)`](api/writer.md#escape_delete) escapes U+007F as well.

```rust
use jiter::{AsciiFormat, CompactFormat, JsonWriter, PrettyFormat};

let mut json = Vec::new();
let mut writer = JsonWriter::with_format(&mut json, AsciiFormat::new(CompactFormat));
writer.write_str("Zoë").unwrap();
writer.finish();
assert_eq!(json, br#""Zo\u00eb""#);

let mut json = Vec::new();
let mut writer = JsonWriter::with_format(&mut json, AsciiFormat::new(PrettyFormat::new(2)));
writer.start_array().unwrap();
writer.write_str("Zoë").unwrap();
writer.end_array().unwrap();
writer.finish();
assert_eq!(json, b"[\n  \"Zo\\u00eb\"\n]");
```

## Nested writers

Code that writes the items of an array or object in a loop is quicker with a writer of its own for the loop.
A writer held in a local variable keeps its position in a register, where one behind a `&mut` reads and stores it
for every value.

[`nested`](api/writer.md#nested) gives a writer which carries on from where another is.
When the loop is done, give its [`position`](api/writer.md#position) back to the first writer with [`resume`](api/writer.md#resume).
[`JsonValue::to_json`](api/value.md#to_json) and the serde serializer are written this way.

```rust
use jiter::JsonWriter;

fn write_all(writer: &mut JsonWriter, values: &[u64]) -> Result<(), std::collections::TryReserveError> {
    let mut nested = writer.nested();
    nested.start_array()?;
    for value in values {
        nested.write_u64(*value)?;
    }
    nested.end_array_of(values.is_empty())?;
    let position = nested.position();
    writer.resume(position);
    Ok(())
}

let mut json = Vec::new();
let mut writer = JsonWriter::new(&mut json);
write_all(&mut writer, &[1, 2, 3]).unwrap();
writer.finish();

assert_eq!(json, b"[1,2,3]");
```

The nested writer has to end every array and object it starts, and is not finished.
If its position is not given back, what it wrote is overwritten by the next value.
[`split`](api/writer.md#split) is `nested` with a reference to store the position through, for a nested writer kept in a struct.

## Buffers

A writer keeps a few bytes of the `Vec` ahead of the JSON it has written, and `finish` cuts the `Vec` back to the
JSON.
A `Vec` whose spare capacity holds the JSON and [`JsonBuffer::ROOM`](api/writer.md#jsonbuffer) bytes more, which is
64, is not reallocated.
One with less than `ROOM` bytes of spare capacity is reallocated when the writer is created.

```rust
use jiter::{JsonBuffer, JsonWriter};

let mut json = Vec::with_capacity(b"[1,2]".len() + <Vec<u8> as JsonBuffer>::ROOM);
let allocation = json.as_ptr();

let mut writer = JsonWriter::new(&mut json);
writer.start_array().unwrap();
writer.write_u64(1).unwrap();
writer.write_u64(2).unwrap();
writer.end_array().unwrap();
writer.finish();

assert_eq!(json, b"[1,2]");
assert_eq!(json.as_ptr(), allocation);
```

To write many documents, clear one `Vec` between them and write into it again.
It keeps its capacity, so after the first few documents nothing is allocated.

```rust
use jiter::JsonWriter;

let mut json = Vec::new();
let mut lengths = Vec::new();
for id in [1, 22, 333] {
    json.clear();
    let mut writer = JsonWriter::new(&mut json);
    writer.start_object().unwrap();
    writer.write_key("id").unwrap();
    writer.write_u64(id).unwrap();
    writer.end_object().unwrap();
    writer.finish();
    lengths.push(json.len());
}

assert_eq!(json, br#"{"id":333}"#);
assert_eq!(lengths, [8, 9, 10]);
```

### Other buffers

A writer can append to any type which implements [`JsonBuffer`](api/writer.md#jsonbuffer), not only a `Vec<u8>`.
The trait is for a buffer whose bytes are all initialized and which can be made longer, so that JSON can be written
where it is wanted without a copy.
The Python package uses it to write straight into the `bytes` object that `to_json` returns.

An implementation dereferences to its bytes, and has an error type and two methods:

- [`Error`](api/writer.md#error) is what the writer's methods return when the buffer cannot be made longer.
- [`extend_zeroed(len)`](api/writer.md#extend_zeroed) makes the buffer `len` bytes long, with zeros in the new bytes, or returns an
  error and leaves the buffer as it was.
- [`truncate(len)`](api/writer.md#truncate) makes it shorter.

This buffer holds no more than a limit it is given:

```rust
use std::ops::{Deref, DerefMut};

use jiter::{JsonBuffer, JsonWriter};

/// Bytes that are not made longer than `limit`.
struct Limited {
    bytes: Vec<u8>,
    limit: usize,
}

#[derive(Debug, PartialEq)]
struct TooLong;

impl Deref for Limited {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes
    }
}

impl DerefMut for Limited {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.bytes
    }
}

impl JsonBuffer for Limited {
    type Error = TooLong;

    const MIN_LEN: usize = 16;

    fn extend_zeroed(&mut self, len: usize) -> Result<(), TooLong> {
        if len > self.limit {
            return Err(TooLong);
        }
        self.bytes.resize(len, 0);
        Ok(())
    }

    fn truncate(&mut self, len: usize) {
        self.bytes.truncate(len);
    }
}

let mut buffer = Limited { bytes: Vec::new(), limit: 32 };
let mut writer = JsonWriter::new(&mut buffer);
writer.write_str("hello").unwrap();
writer.finish();
assert_eq!(buffer.bytes, br#""hello""#);

let mut writer = JsonWriter::new(&mut buffer);
assert_eq!(writer.write_str(&"long ".repeat(10)), Err(TooLong));
```

The trait's other items have defaults, and set how the buffer grows:

- [`MIN_LEN`](api/writer.md#min_len), 1024 by default, is the least length the buffer is made when it has to be longer.
  A `Vec<u8>` which has to be reallocated is given at least that much more capacity.
- [`MAX_STEP`](api/writer.md#max_step) is the most it is made longer by at a time, beyond what a write needs.
  Up to that the length doubles.
  It has no limit by default, and is 8 kB for a `Vec<u8>`.
  With a limit, `extend_zeroed` is called once for each step, so it has to allocate ahead of the length it is given, as
  `Vec::resize` does.
- [`capacity`](api/writer.md#capacity) returns the length the buffer can be given without allocating.
  While it writes, the writer does not make the buffer longer than that if the JSON fits.
  The default returns the buffer's length.
- [`make_room`](api/writer.md#make_room) is called when a writer is created, and makes the buffer longer by `ROOM` bytes or more, so that a
  writer of one number or a short string does not have to make it longer again.
  The default makes the buffer at least `MIN_LEN` long whatever `capacity` returns, so a buffer with a `capacity` of
  its own should have a `make_room` of its own, as `Vec<u8>` has.
  A writer made with a buffer that fails here is still usable, and a method that writes returns an error only if the
  buffer still cannot be made longer when that method needs the room.

## Matching `serde_json`

Compact output is the same, byte for byte, as `serde_json::to_vec` writes for the same values.
Output indented by two spaces is the same as `serde_json::to_vec_pretty` writes.
Two of `serde_json`'s own types are exceptions when written through [`jiter::serde`](serde.md#serializing).
