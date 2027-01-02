# jiter in Rust

## Installation

```bash
cargo add jiter
```

The minimum supported Rust version is 1.88.

The crate has four features:

| Feature      | Default | What it adds                                                     |
| ------------ | ------- | ---------------------------------------------------------------- |
| `num-bigint` | yes     | Integers outside the range of an `i64`, as `num_bigint::BigInt`. |
| `serde`      | no      | The [`jiter::serde`](serde.md) deserializer and serializer.      |
| `python`     | no      | [Parsing into Python objects](python.md) with PyO3.              |
| `simdjson`   | no      | Faster strings which are not ASCII. On with `python`.            |

Without `num-bigint`, an integer outside the range of an `i64` is an error.

`simdjson` checks UTF-8 with [simdjson](https://github.com/simdjson/simdjson), on x86-64 and little-endian aarch64.
There it needs a C++17 compiler, and the build fails without one.
On x86-64 it is used if the processor has AVX2 and the instructions that come with it, which is checked at run time.
Everywhere else jiter uses the standard library's check.
The result is the same either way.

## Which interface

The three interfaces for reading take the whole document as a `&[u8]`, and `jiter::serde::from_str` also takes a
`&str`.
None of them reads from a stream, and the writer does not write to one.

- You know the types you want, and they implement `Deserialize`: use [`jiter::serde`](serde.md).
- You don't know the shape of the document: parse it into a [`JsonValue`](json-value.md).
- You want some of a document, or want to avoid allocating: read it with [`Jiter`](iterator.md).
- You are writing JSON: use [`JsonWriter`](writing.md), or `jiter::serde::to_vec` for a type which implements
  `Serialize`.

## A tree of values

`JsonValue::parse` returns the document as an enum.
Its second argument says whether the non-JSON tokens `NaN` and `Infinity` are accepted.

```rust
use jiter::JsonValue;

let json = br#"{"name": "John Doe", "age": 43, "phones": ["+44 1234567", "+44 2345678"]}"#;
let value = JsonValue::parse(json, false).unwrap();

let JsonValue::Object(person) = &value else {
    panic!("expected an object")
};
for (key, value) in person.iter() {
    match value {
        JsonValue::Str(s) => println!("{key} is the string {s}"),
        JsonValue::Int(i) => println!("{key} is the integer {i}"),
        JsonValue::Array(items) => println!("{key} is an array of {} items", items.len()),
        other => println!("{key} is {other:?}"),
    }
}
```

## One value at a time

`Jiter` moves through the document as you call it.
Each `next_*` method reads one value of the type it names, and returns an error if the next value is something else.

```rust
use jiter::{Jiter, NumberInt};

let json = br#"{"name": "John Doe", "age": 43}"#;
let mut jiter = Jiter::new(json);

assert_eq!(jiter.next_object().unwrap(), Some("name"));
assert_eq!(jiter.next_str().unwrap(), "John Doe");
assert_eq!(jiter.next_key().unwrap(), Some("age"));
assert_eq!(jiter.next_int().unwrap(), NumberInt::Int(43));
assert_eq!(jiter.next_key().unwrap(), None);
jiter.finish().unwrap();
```

## Errors

A parse error holds the byte index it happened at.
`description` turns that into a line and column, given the input:

```rust
use jiter::JsonValue;

let json = b"[1, 2,\n 3 4]";
let error = JsonValue::parse(json, false).unwrap_err();
assert_eq!(error.to_string(), "expected `,` or `]` at index 10");
assert_eq!(error.description(json), "expected `,` or `]` at line 2 column 4");
```

See [errors](errors.md) for the error types.
[Examples](examples.md) has complete programs, and the [Rust API reference](api/value.md) documents every
public item.
