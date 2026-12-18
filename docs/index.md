---
title: jiter
description: "A fast JSON parser and serializer written in Rust, for Python and Rust. Parses incomplete JSON, reads a document one value at a time, and works with serde."
---

# jiter

<p>
  <a href="https://github.com/pydantic/jiter/actions/workflows/ci.yml?query=branch%3Amain"><img src="https://github.com/pydantic/jiter/actions/workflows/ci.yml/badge.svg?event=push" alt="CI"></a>
  <a href="https://pypi.org/project/jiter/"><img src="https://img.shields.io/pypi/v/jiter.svg" alt="PyPI"></a>
  <a href="https://crates.io/crates/jiter"><img src="https://img.shields.io/crates/v/jiter?color=green" alt="crates.io"></a>
  <a href="https://codspeed.io/pydantic/jiter"><img src="https://img.shields.io/endpoint?url=https://codspeed.io/badge.json" alt="CodSpeed"></a>
  <a href="https://github.com/pydantic/jiter/blob/main/LICENSE"><img src="https://img.shields.io/github/license/pydantic/jiter.svg" alt="license"></a>
</p>

Jiter is a JSON library written in Rust, and available as a Python package.

It is among the fastest JSON libraries in both [Python](performance/index.md#python) and
[Rust](performance/index.md#rust).

More importantly, it's heavily tested, fuzzed, audited and battle-tested, and we believe it's safe to use in
production with untrusted inputs.

Jiter is used extensively in the Python and Rust ecosystems:

- It parses JSON in [Pydantic Validation](https://pydantic.dev/docs/validation/latest/get-started/).
- The Python package is downloaded over 100 million times a week, according to
  [pypistats](https://pypistats.org/packages/jiter) in December 2026.
- The Rust crate is used in [Monty](https://pydantic.dev/docs/monty/get-started/).
- The Rust crate is used in [datafusion-functions-json](https://github.com/datafusion-contrib/datafusion-functions-json),
  and through it in the query engine of [Pydantic Logfire](https://pydantic.dev/logfire).

## Python

```bash
pip/uv-add jiter
```

`from_json` takes `bytes` and returns Python objects:

```python
import jiter

data = jiter.from_json(b'{"name": "John", "age": 30, "tags": ["a", "b"]}')
print(data)
#> {'name': 'John', 'age': 30, 'tags': ['a', 'b']}
```

It can also parse JSON which stops part way through, such as the output of an LLM while it is still being streamed:

```python
import jiter

data = jiter.from_json(b'{"name": "John", "bio": "Lives in Lon', partial_mode='trailing-strings')
print(data)
#> {'name': 'John', 'bio': 'Lives in Lon'}
```

`to_json` writes a Python object as JSON, and returns `bytes`:

```python
import jiter

print(jiter.to_json({'name': 'John', 'age': 30}))
#> b'{"name":"John","age":30}'
```

The [Python guide](python/index.md) covers installation and the options of `from_json`, with pages on
[partial JSON](python/partial.md), [floats](python/floats.md), [the string cache](python/string-cache.md) and
[writing JSON](python/serializing.md), and [examples](python/examples.md).
Every function is in the [Python API reference](python/api.md).

## Rust

```bash
cargo add jiter
```

The crate has three interfaces for reading JSON, all built on one parser, and one for writing it:

- **[`JsonValue`](rust/json-value.md)** parses a document into a tree of enums, for JSON whose shape you don't know.
- **[`Jiter`](rust/iterator.md)** reads a document one value at a time, for JSON whose shape you do know.
  It builds nothing you don't ask for.
- **[`jiter::serde`](rust/serde.md)** deserializes into any type which implements serde's `Deserialize`, and serializes
  any type which implements `Serialize`.
- **[`JsonWriter`](rust/writing.md)** writes JSON one value at a time.

```rust
use jiter::JsonValue;

let value = JsonValue::parse(br#"{"name": "John", "age": 30}"#, false).unwrap();
let JsonValue::Object(object) = value else {
    panic!("expected an object")
};
assert_eq!(object[0].0, "name");
assert_eq!(object[1].1, JsonValue::Int(30));
```

The [Rust guide](rust/index.md) covers the crate's features and which interface to use, with a page for each of
them, one on [errors](rust/errors.md), and [examples](rust/examples.md).
Every public item is in the [Rust API reference](rust/api/value.md).

## What it does differently

- **Incomplete JSON.** A [partial mode](python/partial.md) returns what has arrived so far of a document that is cut
  off, instead of an error.
- **No intermediate tree.** In Python, `dict`, `list` and `str` objects are built directly from the input.
  In Rust, [`Jiter`](rust/iterator.md) reads a value straight into an `i64` or a `&str`.
  A string with no escape sequences is borrowed from the input.
- **String caching.** In Python, short strings are [kept in a cache](python/string-cache.md), so the keys of a
  thousand objects with the same fields are built once.
- **Big integers.** A number too big for an `i64` becomes a Python `int`, or a `BigInt` in Rust with the default
  `num-bigint` feature, and is not rounded to a float.
  The limit is 4,300 digits.
- **Lossless floats.** A float can be [returned as a `Decimal`](python/floats.md), or kept as the bytes it was written
  with.
- **`serde_json`'s errors.** A syntax error has the message `serde_json` gives for the same input, and in most
  cases the same line and column.

## Performance

The Rust benchmarks compare jiter with `serde_json`, and run on every commit with
[CodSpeed](https://codspeed.io/pydantic/jiter).
[Performance](performance/index.md) has the measurements, and how to run them.

## Correctness

Every change is tested against [json-cases](https://github.com/samuelcolvin/json-cases), about 3,400 documents which
jiter has to accept or reject as `serde_json` does, apart from a list of known differences such as the limits on the
size of a number and on nesting.
Three fuzzers compare the parser, the skipping code and the serializer with `serde_json` in CI, and
[mutation testing](https://mutants.rs) of the lines each pull request changes checks that the tests notice them
being changed.
