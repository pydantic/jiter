---
description: "Handle jiter's three Rust error types, JsonError, JiterError and the serde Error, and turn an error's byte index into a line and column in the input."
---

# Errors

The crate has three error types, one for each way of parsing:

| Parsing with                      | Error                                       |
| --------------------------------- | ------------------------------------------- |
| [`JsonValue`](json-value.md)      | [`JsonError`](api/errors.md#jsonerror)      |
| [`Jiter`](iterator.md)            | [`JiterError`](api/errors.md#jitererror)    |
| [`jiter::serde`](serde.md#errors) | [`jiter::serde::Error`](api/serde.md#error) |

All three implement `std::error::Error`, and all three say where the error is with a byte index into the input.

## JsonError

A `JsonError` is a syntax error.
It has two public fields: `error_type`, a [`JsonErrorType`](api/errors.md#jsonerrortype), and `index`.

```rust
use jiter::{JsonErrorType, JsonValue};

let error = JsonValue::parse(b"[1, 2,]", false).unwrap_err();
assert_eq!(error.error_type, JsonErrorType::TrailingComma);
assert_eq!(error.index, 6);
assert_eq!(error.to_string(), "trailing comma at index 6");
```

The variants of `JsonErrorType` and their messages are those of `serde_json`, so an input that both parsers reject gets
the same message from both in most cases.
The two can differ where one of them stops at a limit first, such as the size of a number or the depth of nesting.
jiter adds three: `FloatExpectingInt`, `DuplicateKey` and `InternalError`.

## Line and column

Finding the line and column of an index means counting the newlines before it, so the errors do not do it until asked.
`get_position` returns a [`LinePosition`](api/errors.md#lineposition), and `description` returns the message
with the position in place of the index.
Both take the input the error came from.

```rust
use jiter::{JsonValue, LinePosition};

let json = b"{\n  \"a\": 1,\n  \"b\": [2 3]\n}";
let error = JsonValue::parse(json, false).unwrap_err();
assert_eq!(error.get_position(json), LinePosition::new(3, 11));
assert_eq!(error.description(json), "expected `,` or `]` at line 3 column 11");
```

Lines and columns are counted from 1.
The column counts bytes, not characters.

## Wrong types

`Jiter` has a second kind of error: the JSON is valid, but the next value is not of the type that was asked for.
So the `error_type` of a `JiterError` is a [`JiterErrorType`](api/errors.md#jitererrortype) with two variants:

- `JsonError(JsonErrorType)`, a syntax error as above.
- `WrongType { expected, actual }`, where both are a [`JsonType`](api/errors.md#jsontype).

```rust
use jiter::{Jiter, JiterErrorType, JsonType};

let mut jiter = Jiter::new(br#"[1, "two"]"#);
jiter.next_array().unwrap();
jiter.next_int().unwrap();
jiter.array_step().unwrap();

let error = jiter.next_int().unwrap_err();
assert_eq!(
    error.error_type,
    JiterErrorType::WrongType { expected: JsonType::Int, actual: JsonType::String }
);
assert_eq!(error.to_string(), "expected int but found string at index 4");
assert_eq!(error.description(&jiter), "expected int but found string at line 1 column 5");
```

`get_position` and `description` on a `JiterError` take the `Jiter` in place of the input.

After a wrong type error the `Jiter` has not moved past the value, so the value can be read as another type.
After a syntax error the `Jiter` should not be used again.

## Using `?`

A `JsonError` converts into a `JiterError`, so a function that returns `Result<T, JiterError>` can use `?` on both.

```rust
use jiter::{Jiter, JiterError, NumberInt};

fn first_int(json: &[u8]) -> Result<NumberInt, JiterError> {
    let mut jiter = Jiter::new(json);
    jiter.next_array()?;
    let first = jiter.next_int()?;
    Ok(first)
}

assert_eq!(first_int(b"[5, 6]").unwrap(), NumberInt::Int(5));
assert!(first_int(b"[5.5, 6]").is_err());
```

The crate also exports the aliases `JsonResult<T>` and `JiterResult<T>` for `Result<T, JsonError>` and
`Result<T, JiterError>`.
