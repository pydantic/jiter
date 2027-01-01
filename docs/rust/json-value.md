---
description: "Parse JSON of unknown shape in Rust into a JsonValue tree: its variants, how objects keep their pairs, borrowed and owned values, and writing it back."
---

# JsonValue

[`JsonValue`](api/value.md#jsonvalue) is a JSON document as a tree of enums.
Use it when you don't know the shape of the JSON in advance, or want all of it in memory.

```rust
use jiter::JsonValue;

let json = br#"{"name": "John Doe", "age": 43, "phones": ["+44 1234567", "+44 2345678"]}"#;
let value = JsonValue::parse(json, false).unwrap();
println!("{value:?}");
```

prints

```text
Object([("name", Str("John Doe")), ("age", Int(43)), ("phones", Array([Str("+44 1234567"), Str("+44 2345678")]))])
```

## The variants

| Variant  | Holds                                     | For                                        |
| -------- | ----------------------------------------- | ------------------------------------------ |
| `Null`   |                                           | `null`                                     |
| `Bool`   | `bool`                                    | `true` and `false`                         |
| `Int`    | `i64`                                     | an integer in the range of an `i64`        |
| `BigInt` | `num_bigint::BigInt`                      | any other integer                          |
| `Float`  | `f64`                                     | a number with a fraction or an exponent    |
| `Str`    | `Cow<'s, str>`                            | a string                                   |
| `Array`  | `Arc<Vec<JsonValue<'s>>>`                 | an array                                   |
| `Object` | `Arc<Vec<(Cow<'s, str>, JsonValue<'s>)>>` | an object, as key and value pairs in order |

`BigInt` is there with the `num-bigint` feature, which is on by default.
Without it, an integer outside the range of an `i64` is an error, `JsonErrorType::NumberOutOfRange`.

```rust
use jiter::JsonValue;

let value = JsonValue::parse(b"[1, 12345678901234567890123, 1.5, 1e400]", false).unwrap();
let JsonValue::Array(items) = value else {
    panic!("expected an array")
};
assert_eq!(items[0], JsonValue::Int(1));
assert!(matches!(items[1], JsonValue::BigInt(_)));
assert_eq!(items[2], JsonValue::Float(1.5));
// too large for an `f64`
assert_eq!(items[3], JsonValue::Float(f64::INFINITY));
```

## Objects are lists of pairs

An object is a `Vec` of `(key, value)` pairs, in the order they appear in the JSON.
It is not a map: nothing is hashed while parsing, and a key that appears twice is there twice.

```rust
use jiter::JsonValue;

let value = JsonValue::parse(br#"{"a": 1, "b": 2, "a": 3}"#, false).unwrap();
let JsonValue::Object(object) = value else {
    panic!("expected an object")
};
assert_eq!(object.len(), 3);

// the first value for a key
let first = object.iter().find(|(key, _)| key == "a").map(|(_, value)| value);
assert_eq!(first, Some(&JsonValue::Int(1)));

// the last, which is what most JSON parsers keep
let last = object.iter().rev().find(|(key, _)| key == "a").map(|(_, value)| value);
assert_eq!(last, Some(&JsonValue::Int(3)));
```

A linear search is quicker than a hash lookup for the small objects most JSON has.
To look up many keys in a large object, collect the pairs into a `HashMap` first.

## Borrowed and owned values

`JsonValue::parse` borrows from its input.
A string with no escape sequences is a `Cow::Borrowed` slice of the input, and only a string with escapes is copied.
The value cannot outlive the bytes it was parsed from.

```rust
use std::borrow::Cow;

use jiter::JsonValue;

let json = br#"["plain", "with\nescape"]"#;
let JsonValue::Array(items) = JsonValue::parse(json, false).unwrap() else {
    panic!("expected an array")
};
assert!(matches!(&items[0], JsonValue::Str(Cow::Borrowed("plain"))));
assert!(matches!(&items[1], JsonValue::Str(Cow::Owned(_))));
```

For a value which owns all its strings, a `JsonValue<'static>`:

- `JsonValue::parse_owned` parses into one directly.
- `into_static` converts a borrowed value, and `to_static` copies one.

```rust
use jiter::{JsonValue, PartialMode};

fn parse(json: String) -> JsonValue<'static> {
    JsonValue::parse_owned(json.as_bytes(), false, PartialMode::Off).unwrap()
}

assert_eq!(parse("[true]".to_owned()).to_json(), b"[true]");
```

Arrays and objects are behind an `Arc`, so cloning one copies none of its items.
Cloning an owned string or a `BigInt` copies it.

## Options

`JsonValue::parse(data, allow_inf_nan)` takes one option.
`parse_with_config` and `parse_owned` take a second, `allow_partial`.

**`allow_inf_nan`** accepts the non-JSON tokens `NaN`, `Infinity` and `-Infinity` as floats.
With `false` they are errors.
It does not affect a valid number too large for an `f64`, such as `1e400`, which is `Float(inf)` either way.

**`allow_partial`** is a [`PartialMode`](api/value.md#partialmode), and says what to do when the input ends
before the document does:

```rust
use jiter::{JsonValue, PartialMode};

let json = br#"{"a": [1, 2], "b": "par"#;

// the default: an error
assert!(JsonValue::parse_with_config(json, false, PartialMode::Off).is_err());

// keep the values that are complete
let value = JsonValue::parse_with_config(json, false, PartialMode::On).unwrap();
assert_eq!(value.to_json(), br#"{"a":[1,2]}"#);

// and a last string which is cut off
let value = JsonValue::parse_with_config(json, false, PartialMode::TrailingStrings).unwrap();
assert_eq!(value.to_json(), br#"{"a":[1,2],"b":"par"}"#);
```

The rules for what is kept are the same as for the Python package, see [partial JSON](../python/partial.md).

## Writing a value back

`to_json` serializes a value as compact JSON.
`write_json` writes it as the next value of a [`JsonWriter`](writing.md), to put it inside a larger document.

```rust
use jiter::JsonValue;

let value = JsonValue::parse(b" [1,  2.50, \"x\" ] ", false).unwrap();
assert_eq!(value.to_json(), br#"[1,2.5,"x"]"#);
```

`to_json_pretty(indent)` writes indented JSON, with `indent` spaces for each level of nesting:

```rust
use jiter::JsonValue;

let value = JsonValue::parse(br#"{"a":[1,2]}"#, false).unwrap();
let json = String::from_utf8(value.to_json_pretty(2)).unwrap();
assert_eq!(json, "{\n  \"a\": [\n    1,\n    2\n  ]\n}");
```

`NaN` and infinite floats are written as `null`.

## Limits

Arrays and objects can be nested 200 deep.
Deeper input is an error, `JsonErrorType::RecursionLimitExceeded`.
The parser does not recurse, so the limit bounds memory and not the stack.

## Parsing many documents

Each `JsonValue::parse` allocates the working buffers it builds arrays and objects with, and frees them when it
returns.
A [`JsonValueScratch`](api/value.md#jsonvaluescratch) keeps those buffers, so that a second document of the same
shape allocates only the values it returns.

```rust
use jiter::{JsonValue, JsonValueScratch, PartialMode};

let lines = [br#"{"id": 1, "tags": ["a"]}"#, br#"{"id": 2, "tags": ["b"]}"#];

let mut scratch = JsonValueScratch::new();
for line in lines {
    let value = scratch.parse(line, false, PartialMode::Off).unwrap();
    assert!(matches!(value, JsonValue::Object(_)));
}
```

Values parsed on a scratch borrow from the input, so every document given to one scratch has to live as long as the
scratch's lifetime parameter.
`scratch.parse_owned` has no such requirement.
