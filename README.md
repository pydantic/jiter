# jiter

[![CI](https://github.com/pydantic/jiter/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/pydantic/jiter/actions/workflows/ci.yml?query=branch%3Amain)
[![crates.io](https://img.shields.io/crates/v/jiter.svg)](https://crates.io/crates/jiter)
[![PyPI](https://img.shields.io/pypi/v/jiter.svg)](https://pypi.org/project/jiter/)
[![Python versions](https://img.shields.io/pypi/pyversions/jiter.svg)](https://pypi.org/project/jiter/)
[![license](https://img.shields.io/github/license/pydantic/jiter.svg)](https://github.com/pydantic/jiter/blob/main/LICENSE)
[![CodSpeed](https://img.shields.io/endpoint?url=https://codspeed.io/badge.json)](https://codspeed.io/pydantic/jiter)

Fast iterable JSON parser.

Documentation is available at [pydantic.dev/docs/jiter](https://pydantic.dev/docs/jiter/), with the API reference
also at [docs.rs/jiter](https://docs.rs/jiter).

jiter has three interfaces:

- `JsonValue` an enum representing JSON data
- `Jiter` an iterator over JSON data
- `PythonParse` which parses a JSON string into a Python object

## JsonValue Example

See [the `JsonValue` docs](https://docs.rs/jiter/latest/jiter/enum.JsonValue.html) for more details.

```rust
use jiter::JsonValue;

let json_data = r#"
    {
        "name": "John Doe",
        "age": 43,
        "phones": [
            "+44 1234567",
            "+44 2345678"
        ]
    }"#;
let json_value = JsonValue::parse(json_data.as_bytes(), true).unwrap();
println!("{:#?}", json_value);
```

returns:

```text
Object(
    [
        (
            "name",
            Str(
                "John Doe",
            ),
        ),
        (
            "age",
            Int(
                43,
            ),
        ),
        (
            "phones",
            Array(
                [
                    Str(
                        "+44 1234567",
                    ),
                    Str(
                        "+44 2345678",
                    ),
                ],
            ),
        ),
    ],
)
```

## Jiter Example

To use [Jiter](https://docs.rs/jiter/latest/jiter/struct.Jiter.html), you need to know what schema you're expecting:

```rust
use jiter::{Jiter, NumberInt, Peek};

let json_data = r#"
    {
        "name": "John Doe",
        "age": 43,
        "phones": [
            "+44 1234567",
            "+44 2345678"
        ]
    }"#;
let mut jiter = Jiter::new(json_data.as_bytes());
assert_eq!(jiter.next_object().unwrap(), Some("name"));
assert_eq!(jiter.next_str().unwrap(), "John Doe");
assert_eq!(jiter.next_key().unwrap(), Some("age"));
assert_eq!(jiter.next_int().unwrap(), NumberInt::Int(43));
assert_eq!(jiter.next_key().unwrap(), Some("phones"));
assert_eq!(jiter.next_array().unwrap(), Some(Peek::String));
// we know the next value is a string as we just asserted so
assert_eq!(jiter.known_str().unwrap(), "+44 1234567");
assert_eq!(jiter.array_step().unwrap(), Some(Peek::String));
// same again
assert_eq!(jiter.known_str().unwrap(), "+44 2345678");
// next we'll get `None` from `array_step` as the array is finished
assert_eq!(jiter.array_step().unwrap(), None);
// and `None` from `next_key` as the object is finished
assert_eq!(jiter.next_key().unwrap(), None);
// and we check there's nothing else in the input
jiter.finish().unwrap();
```

## Serialization

`JsonValue::to_json` writes a value back as compact JSON, and `JsonWriter` writes JSON one value at a time:

```rust
use jiter::JsonWriter;

let mut json = Vec::new();
let mut writer = JsonWriter::new(&mut json);
writer.start_object().unwrap();
writer.write_key("name").unwrap();
writer.write_str("John Doe").unwrap();
writer.write_key("age").unwrap();
writer.write_u64(43).unwrap();
writer.end_object().unwrap();
writer.finish();
assert_eq!(json, br#"{"name":"John Doe","age":43}"#);
```

With the `serde` feature, `jiter::serde::to_vec` and `jiter::serde::to_string` serialize any type which implements `Serialize`, with the same output as `serde_json`. That does not hold for two of `serde_json`'s own types, `RawValue` and, under its `arbitrary_precision` feature, `Number`.

`JsonValue::to_json_pretty`, `JsonWriter::pretty` and `jiter::serde::to_vec_pretty` write indented JSON instead:

```rust
use jiter::JsonValue;

let value = JsonValue::parse(br#"{"name":"John Doe","phones":["+44 1234567"]}"#, false).unwrap();
let json = String::from_utf8(value.to_json_pretty(2)).unwrap();
let expected = r#"{
  "name": "John Doe",
  "phones": [
    "+44 1234567"
  ]
}"#;
assert_eq!(json, expected);
```

## Benchmarks

_There are lies, damned lies and benchmarks._

Reading and writing the three documents of
[nativejson-benchmark](https://github.com/miloyip/nativejson-benchmark), with jiter and with `serde_json` in Rust,
and with jiter and the standard library's `json` module in Python:

| document                       | read: `jiter` | read: other | faster | write: `jiter` | write: other | faster |
| ------------------------------ | ------------: | ----------: | -----: | -------------: | -----------: | -----: |
| **Rust, against `serde_json`** |               |             |        |                |              |        |
| twitter                        |       422.5µs |      1.43ms |   3.4x |         82.8µs |      260.8µs |   3.1x |
| citm_catalog                   |        1.39ms |      3.37ms |   2.4x |        143.3µs |      335.6µs |   2.3x |
| canada                         |        3.82ms |     13.86ms |   3.6x |         1.29ms |       1.49ms |   1.2x |
| **Python, against `json`**     |               |             |        |                |              |        |
| twitter                        |       717.5µs |      2.37ms |   3.3x |        191.6µs |      884.4µs |   4.6x |
| citm_catalog                   |        1.72ms |      4.89ms |   2.8x |        463.8µs |       1.91ms |   4.1x |
| canada                         |        4.04ms |     17.96ms |   4.4x |         1.72ms |      31.56ms |  18.3x |

![Time to read and to write JSON in Python, with jiter, orjson, ujson and json](https://raw.githubusercontent.com/pydantic/jiter/main/docs/img/performance-python.svg)

![Time to read and to write JSON in Rust, with jiter and serde_json](https://raw.githubusercontent.com/pydantic/jiter/main/docs/img/performance-rust.svg)

- **Rust, read**: `JsonValue::parse` against `serde_json::from_slice` into a `serde_json::Value`, which is slower
  than deserializing into a struct.
- **Rust, write**: `jiter::serde::to_vec` against `serde_json::to_vec`, for the same structs.
- **Python, read**: `jiter.from_json(data)`, with the fastest `cache_mode` for each document, against
  `json.loads(data)`.
- **Python, write**: `jiter.to_json(value)` against `json.dumps(value)`.

Measured in December 2026 on an Apple M3 Max: jiter 0.19.0 with Rust 1.100, and jiter 0.20.1 built locally with
profile-guided optimization against PyO3's `main` branch on CPython 3.15.2 with the GIL, not the free-threaded build.
The PGO training of that build is newer than the one the 0.20.1 wheels on PyPI were built with.
[Performance](https://pydantic.dev/docs/jiter/performance/) in the documentation has the rest of the measurements
and how to run them, and [the benchmarks](https://github.com/pydantic/jiter/tree/main/crates/jiter/benches)
describes what each one does.

## Part of the Pydantic Stack

The Pydantic Stack is everything you need to ship production-grade AI agents:

- [Pydantic AI](https://pydantic.dev/pydantic-ai?utm_source=github&utm_medium=readme&utm_campaign=jiter) - Type-safe agent framework
- [Pydantic Logfire](https://pydantic.dev/logfire?utm_source=github&utm_medium=readme&utm_campaign=jiter) - AI-first, full-stack observability
- [Logfire AI Gateway](https://pydantic.dev/ai-gateway?utm_source=github&utm_medium=readme&utm_campaign=jiter) - Unified LLM proxy
