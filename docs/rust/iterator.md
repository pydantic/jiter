---
description: "Read JSON one value at a time in Rust with Jiter: parse straight into the types you expect, skip what you don't need, and avoid building a tree."
---

# Jiter

[`Jiter`](api/jiter.md#jiter) reads a JSON document one value at a time.
You say which type you expect next, and it parses that value straight into a Rust type, with no tree in between.
Use it when you know the shape of the JSON, when you want part of a document, or when allocations matter.

```rust
use jiter::{Jiter, NumberInt, Peek};

let json = br#"{"name": "John Doe", "age": 43, "phones": ["+44 1234567", "+44 2345678"]}"#;
let mut jiter = Jiter::new(json);

assert_eq!(jiter.next_object().unwrap(), Some("name"));
assert_eq!(jiter.next_str().unwrap(), "John Doe");
assert_eq!(jiter.next_key().unwrap(), Some("age"));
assert_eq!(jiter.next_int().unwrap(), NumberInt::Int(43));
assert_eq!(jiter.next_key().unwrap(), Some("phones"));
assert_eq!(jiter.next_array().unwrap(), Some(Peek::String));
assert_eq!(jiter.known_str().unwrap(), "+44 1234567");
assert_eq!(jiter.array_step().unwrap(), Some(Peek::String));
assert_eq!(jiter.known_str().unwrap(), "+44 2345678");
assert_eq!(jiter.array_step().unwrap(), None);
assert_eq!(jiter.next_key().unwrap(), None);
jiter.finish().unwrap();
```

## Scalars

Each of these reads one value and moves past it.
If the next value has another type, they return a [`JiterErrorType::WrongType`](errors.md#wrong-types) error.

| Method              | JSON           | Returns                                                       |
| ------------------- | -------------- | ------------------------------------------------------------- |
| `next_null`         | `null`         | `()`                                                          |
| `next_bool`         | `true`/`false` | `bool`                                                        |
| `next_int`          | an integer     | [`NumberInt`](api/jiter.md#numberint), an `i64` or a `BigInt` |
| `next_float`        | any number     | `f64`                                                         |
| `next_number`       | any number     | [`NumberAny`](api/jiter.md#numberany), an integer or an `f64` |
| `next_number_bytes` | any number     | `&[u8]`, the number as written                                |
| `next_str`          | a string       | `&str`, with escape sequences decoded                         |
| `next_bytes`        | a string       | `&[u8]`, the string as written, without its quotes            |

`next_float` accepts an integer and converts it, but `next_int` does not accept a float.

A `&str` from `next_str` borrows from the `Jiter`, so it has to be used or copied before the next call.
A string with no escape sequences is read from the input in place.
One with escapes is decoded into a buffer the `Jiter` owns, which the next string overwrites.

```rust
use jiter::Jiter;

let mut jiter = Jiter::new(br#"["tab\there", 1.50]"#);
jiter.next_array().unwrap();
assert_eq!(jiter.next_str().unwrap(), "tab\there");
jiter.array_step().unwrap();
assert_eq!(jiter.next_number_bytes().unwrap(), b"1.50");
```

## Arrays

`next_array` enters an array and `array_step` moves to the next item.
Both return `Some(peek)` when there is an item to read, and `None` at the end of the array.

```rust
use jiter::{Jiter, JiterError};

fn sum(json: &[u8]) -> Result<f64, JiterError> {
    let mut jiter = Jiter::new(json);
    let mut total = 0.0;
    let mut next = jiter.next_array()?;
    while next.is_some() {
        total += jiter.next_float()?;
        next = jiter.array_step()?;
    }
    jiter.finish()?;
    Ok(total)
}

assert_eq!(sum(b"[1, 2.5, 3]").unwrap(), 6.5);
assert_eq!(sum(b"[]").unwrap(), 0.0);
```

`array_step` reads the comma, so it has to be called after every item, including the last.

## Objects

`next_object` enters an object and returns its first key, and `next_key` returns each key after that.
Both return `None` at the end of the object.
After a key, read its value before asking for the next key.

A key borrows from the `Jiter`, like any string, so it cannot be held while the value is read.
Decide what the key means first:

```rust
use jiter::{Jiter, JiterError, NumberInt};

#[derive(Debug, PartialEq)]
struct User {
    id: i64,
    name: String,
}

enum Field {
    Id,
    Name,
    Other,
}

fn parse_user(json: &[u8]) -> Result<User, JiterError> {
    let mut jiter = Jiter::new(json);
    let mut user = User { id: 0, name: String::new() };
    let mut next = jiter.next_object()?;
    while let Some(key) = next {
        let field = match key {
            "id" => Field::Id,
            "name" => Field::Name,
            _ => Field::Other,
        };
        match field {
            Field::Id => {
                if let NumberInt::Int(id) = jiter.next_int()? {
                    user.id = id;
                }
            }
            Field::Name => user.name = jiter.next_str()?.to_owned(),
            Field::Other => jiter.next_skip()?,
        }
        next = jiter.next_key()?;
    }
    jiter.finish()?;
    Ok(user)
}

let json = br#"{"id": 123, "meta": {"tags": ["a", "b"]}, "name": "John"}"#;
assert_eq!(parse_user(json).unwrap(), User { id: 123, name: "John".to_owned() });
```

`next_object_bytes` and `next_key_bytes` return the key as it is written in the input, without decoding escapes.

## Skipping

`next_skip` moves past the next value, whatever it is, without building anything.
It is how to ignore a field you don't need, as in the example above.

Skipping checks the syntax of the value, but less than parsing does: it does not check that strings are valid UTF-8,
or that a float fits in an `f64`.

## Peeking

`peek` returns a [`Peek`](api/jiter.md#peek) which says what kind of value comes next, without moving past it.
Use it when a value can be one of several types.

Most `next_*` methods have a `known_*` twin, which skips the check that `next_*` would repeat.
Those for a bool, a number or a whole value take the `Peek` you already have, and `known_null`, `known_str`,
`known_bytes`, `known_array` and `known_object` take no argument.
`next_array` and `array_step` return the `Peek` of the next item for the same reason.

```rust
use jiter::{Jiter, JiterError, Peek};

/// Describe each item of an array.
fn kinds(json: &[u8]) -> Result<Vec<String>, JiterError> {
    let mut jiter = Jiter::new(json);
    let mut kinds = Vec::new();
    let mut next = jiter.next_array()?;
    while let Some(peek) = next {
        let kind = match peek {
            Peek::Null => {
                jiter.known_null()?;
                "null".to_owned()
            }
            Peek::True | Peek::False => format!("bool {}", jiter.known_bool(peek)?),
            Peek::String => format!("string {:?}", jiter.known_str()?),
            peek if peek.is_num() => format!("number {:?}", jiter.known_number(peek)?),
            peek => {
                jiter.known_skip(peek)?;
                "something nested".to_owned()
            }
        };
        kinds.push(kind);
        next = jiter.array_step()?;
    }
    Ok(kinds)
}

assert_eq!(
    kinds(br#"[null, true, "x", 1.5, [1]]"#).unwrap(),
    ["null", "bool true", "string \"x\"", "number Float(1.5)", "something nested"]
);
```

`Peek` is not an enum.
It holds the first byte of the value, and has constants for the bytes which identify a type: `Peek::Null`,
`Peek::True`, `Peek::False`, `Peek::String`, `Peek::Array`, `Peek::Object`, and `Peek::Minus`, `Peek::Infinity` and
`Peek::NaN` for numbers.
A number can start with any digit, so test for one with `peek.is_num()`.

## Mixing in JsonValue

`next_value` reads the next value, of any type, into a [`JsonValue`](json-value.md).
It lets you read the parts of a document you know with `Jiter`, and take a part you don't know as a tree.
`next_value_owned` returns a `JsonValue<'static>`.

```rust
use jiter::{Jiter, JsonValue};

let mut jiter = Jiter::new(br#"{"type": "event", "payload": {"x": [1, 2]}}"#);
assert_eq!(jiter.next_object().unwrap(), Some("type"));
assert_eq!(jiter.next_str().unwrap(), "event");
assert_eq!(jiter.next_key().unwrap(), Some("payload"));
let payload = jiter.next_value().unwrap();
assert!(matches!(payload, JsonValue::Object(_)));
```

## Finishing

`finish` checks that nothing but whitespace is left.
Without it, `Jiter` does not notice anything after the value you read.

```rust
use jiter::Jiter;

let mut jiter = Jiter::new(b"1 2");
jiter.next_int().unwrap();
assert_eq!(jiter.finish().unwrap_err().to_string(), "trailing characters at index 2");
```

## Positions

`current_index` is the byte offset the `Jiter` has reached.
`slice_to_current(start)` returns the input from `start` to there, which gives the source text of a value: take the
index, skip the value, then slice.

```rust
use jiter::Jiter;

let mut jiter = Jiter::new(br#"{"keep": {"a": [1, 2]}, "other": 1}"#);
assert_eq!(jiter.next_object().unwrap(), Some("keep"));
// the whitespace before a value is not skipped until the value is read
jiter.peek().unwrap();
let start = jiter.current_index();
jiter.next_skip().unwrap();
assert_eq!(jiter.slice_to_current(start), br#"{"a": [1, 2]}"#);
```

`current_position` gives the same place as a line and column.

## Options

- `with_allow_inf_nan()` accepts the non-JSON tokens `NaN`, `Infinity` and `-Infinity` as numbers.
- `with_allow_partial_strings()` makes `next_str` return what there is of a string which the end of the input cuts
  off, instead of an error.

## Reusing the string buffer

The buffer that escaped strings are decoded into is allocated the first time a document needs it.
To parse many documents without allocating it each time, take it out of one `Jiter` with `into_tape` and give it to the
next with `Jiter::with_tape`:

```rust
use jiter::Jiter;

let mut tape = Vec::new();
for json in [br#""a\nb""#, br#""c\td""#] {
    let mut jiter = Jiter::with_tape(json, tape);
    assert_eq!(jiter.next_str().unwrap().len(), 3);
    tape = jiter.into_tape();
}
```
