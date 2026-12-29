---
description: "Use jiter with serde in Rust to deserialize JSON into your own types and serialize them back, with the same function names and arguments as serde_json."
---

# serde

With the `serde` feature, [`jiter::serde`](api/serde.md) deserializes JSON into any type which implements
[serde](https://serde.rs)'s `Deserialize`, and serializes any type which implements `Serialize`.
The functions have the names and arguments of their `serde_json` equivalents.

```bash
cargo add jiter --features serde
cargo add serde --features derive
```

## Deserializing

`from_str` and `from_slice` parse a whole document into a value:

```rust
use serde::Deserialize;

#[derive(Deserialize, Debug, PartialEq)]
struct Person {
    name: String,
    age: u8,
    #[serde(default)]
    phones: Vec<String>,
}

let person: Person = jiter::serde::from_str(r#"{"name": "John", "age": 43}"#).unwrap();
assert_eq!(person, Person { name: "John".to_owned(), age: 43, phones: vec![] });
```

Anything after the value except whitespace is an error, and so is a trailing comma.
A field the type does not have is skipped, unless the type says `#[serde(deny_unknown_fields)]`.

### Borrowing strings

A `&str` field borrows from the input when the string has no escape sequences, so no string is copied.
A string with an escape sequence cannot be borrowed, and a `&str` field then fails.
`Cow<str>` with `#[serde(borrow)]` takes both:

```rust
use std::borrow::Cow;

use serde::Deserialize;

#[derive(Deserialize)]
struct Message<'a> {
    #[serde(borrow)]
    text: Cow<'a, str>,
}

let plain: Message = jiter::serde::from_str(r#"{"text": "hello"}"#).unwrap();
assert!(matches!(plain.text, Cow::Borrowed("hello")));

let escaped: Message = jiter::serde::from_str(r#"{"text": "hello\nworld"}"#).unwrap();
assert!(matches!(escaped.text, Cow::Owned(_)));
```

### Numbers

An integer in the range of an `i64` or a `u64` deserializes into any integer type it fits.
With the `num-bigint` feature, which is on by default, larger integers deserialize into `i128` and `u128`.
An integer too big for a `u128` is given to the type as an `f64`.

A number too large for an `f64`, or for an `f32` field, is an error, `JsonErrorType::NumberOutOfRange`, as it is in
`serde_json`.

### Options

[`JiterDeserializer`](api/serde.md#jiterdeserializer) is the deserializer itself, for the options that
`from_str` and `from_slice` leave at their defaults:

- `with_allow_inf_nan()` accepts `NaN`, `Infinity` and `-Infinity` for an `f64` or `f32`.
- `with_recursion_limit(limit)` sets how deep arrays and objects can nest, 200 by default.
- `disable_recursion_limit()` removes the limit.
  Deeply nested input can then overflow the stack.

Call `finish` afterwards to check that nothing follows the value, which `from_str` and `from_slice` do for you.

```rust
use jiter::serde::JiterDeserializer;
use serde::Deserialize;

let mut deserializer = JiterDeserializer::new(b"[1.5, NaN]").with_allow_inf_nan();
let values = Vec::<f64>::deserialize(&mut deserializer).unwrap();
deserializer.finish().unwrap();
assert_eq!(values[0], 1.5);
assert!(values[1].is_nan());
```

### Errors

[`jiter::serde::Error`](api/serde.md#error) is either a syntax error from the parser or a message from serde,
such as a wrong type or a missing field.
`index` is the byte offset of the error, and `description` adds the line and column, given the input:

```rust
use serde::Deserialize;

#[derive(Deserialize, Debug)]
struct Person {
    name: String,
    age: u8,
}

let json = r#"{"name": "John", "age": "old"}"#;
let error = jiter::serde::from_str::<Person>(json).unwrap_err();
assert_eq!(error.to_string(), r#"invalid type: string "old", expected u8 at index 24"#);
assert_eq!(error.index(), Some(24));
assert_eq!(
    error.description(json.as_bytes()),
    r#"invalid type: string "old", expected u8 at line 1 column 25"#
);
```

`serde_json` puts the line and column in the error itself, which it works out by counting newlines up to the error.
jiter keeps the byte index, and only counts when you ask for the position.

## Serializing

`to_vec` and `to_string` serialize a value as compact JSON.
`write_to_vec` appends to a `Vec<u8>` you already have, and leaves it as it was if serialization fails.

```rust
use serde::Serialize;

#[derive(Serialize)]
struct Person<'a> {
    name: &'a str,
    age: u8,
    phones: Vec<&'a str>,
}

let person = Person { name: "John", age: 43, phones: vec!["+44 1234567"] };
let json = jiter::serde::to_string(&person).unwrap();
assert_eq!(json, r#"{"name":"John","age":43,"phones":["+44 1234567"]}"#);

let mut buffer = b"data: ".to_vec();
jiter::serde::write_to_vec(&mut buffer, &person).unwrap();
assert!(buffer.starts_with(br#"data: {"name":"John""#));
```

The output is the same, byte for byte, as `serde_json::to_vec` gives.
That includes writing `NaN` and infinite floats as `null`, and failing for a map whose keys are not strings, numbers
or booleans.

Two of `serde_json`'s own types are the exceptions: `RawValue`, and `Number` when `serde_json`'s
`arbitrary_precision` feature is on.
They are written by a private arrangement between those types and `serde_json`'s serializer, which another serializer
cannot take part in.

### Indented output

`to_vec_pretty`, `to_string_pretty` and `write_to_vec_pretty` write the same JSON indented by two spaces, as
`serde_json::to_vec_pretty` does, with the same two exceptions.

```rust
use serde::Serialize;

#[derive(Serialize)]
struct Person<'a> {
    name: &'a str,
    phones: Vec<&'a str>,
}

let person = Person { name: "John", phones: vec!["+44 1234567"] };
let json = jiter::serde::to_string_pretty(&person).unwrap();
let expected = r#"{
  "name": "John",
  "phones": [
    "+44 1234567"
  ]
}"#;
assert_eq!(json, expected);
```

For another indentation, serialize into a [`JsonWriter::pretty`](writing.md#indented-output), which is a serde
`Serializer`:

```rust
use jiter::JsonWriter;
use serde::Serialize;

let mut json = Vec::new();
let mut writer = JsonWriter::pretty(&mut json, 4);
[1, 2].serialize(&mut writer).unwrap();
writer.finish();
assert_eq!(json, b"[\n    1,\n    2\n]");
```

## Differences from `serde_json`

- The input is a `&str` or a `&[u8]`.
  There is no `from_reader`, and no `to_writer`.
- There is no `Value` type that implements `Deserialize`.
  [`JsonValue`](json-value.md) is parsed with `JsonValue::parse`, not through serde.
- Errors carry a byte index, not a line and column, as [above](#errors).
- `NaN` and `Infinity` can be accepted, with `with_allow_inf_nan()`.
