---
description: "Parse JSON straight into Python objects from a Rust extension with jiter's PythonParse and PyO3, the code behind the jiter package and pydantic-core."
---

# Building Python Objects

With the `python` feature, [`PythonParse`](api/python.md#pythonparse) parses JSON straight into Python objects
through [PyO3](https://pyo3.rs).
It is what the `jiter` Python package and `pydantic-core` call.
Use it in your own PyO3 extension to parse JSON from Rust without a round trip through Python's `json` module.

```bash
cargo add jiter --features python
```

The feature depends on PyO3 0.30, and your extension has to use the same version, since both link to one interpreter.

## Parsing

`PythonParse` is a struct of options with one method, `python_parse`.
`PythonParse::default()` is strict JSON: no `NaN`, no partial input, and floats as `float`.

```rust
use jiter::PythonParse;
use pyo3::prelude::*;
use pyo3::types::PyDict;

Python::attach(|py| {
    let json = br#"{"name": "John", "tags": ["a", "b"]}"#;
    let object = PythonParse::default().python_parse(py, json).unwrap();

    let dict = object.cast::<PyDict>().unwrap();
    let name: String = dict.get_item("name").unwrap().unwrap().extract().unwrap();
    assert_eq!(name, "John");
});
```

The fields are the keyword arguments of the Python function [`from_json`](../python/api.md#jiter.from_json):

- `allow_inf_nan: bool`, see [`NaN` and `Infinity`](../python/parsing.md#nan-and-infinity).
- `cache_mode:` [`StringCacheMode`](api/python.md#stringcachemode), see
  [the string cache](../python/string-cache.md).
- `partial_mode:` [`PartialMode`](api/value.md#partialmode), see [partial JSON](../python/partial.md).
- `catch_duplicate_keys: bool`, see [duplicate keys](../python/parsing.md#duplicate-keys).
- `float_mode:` [`FloatMode`](api/python.md#floatmode), see [floats](../python/floats.md).

The defaults of the struct are not those of the Python function, which sets `allow_inf_nan` to `True`.
`StringCacheMode` and `PartialMode` implement `From<bool>`, and all three enums implement `FromPyObject` for the
strings the Python function accepts, so they can be arguments of a `#[pyfunction]`.

## Errors

`python_parse` returns a [`JsonError`](errors.md#jsonerror).
`map_json_error` converts it to the `ValueError` the Python package raises, with the line and column in the message.

```rust
use jiter::{PartialMode, PythonParse, map_json_error};
use pyo3::prelude::*;

/// Parse JSON which may stop early, as a Python function would expose it.
fn parse_partial<'py>(py: Python<'py>, json: &[u8]) -> PyResult<Bound<'py, PyAny>> {
    let parser = PythonParse {
        allow_inf_nan: true,
        partial_mode: PartialMode::TrailingStrings,
        ..Default::default()
    };
    parser.python_parse(py, json).map_err(|e| map_json_error(json, &e))
}

Python::attach(|py| {
    let object = parse_partial(py, br#"["complete", "cut of"#).unwrap();
    assert_eq!(object.to_string(), "['complete', 'cut of']");

    let error = parse_partial(py, b"[1 2]").unwrap_err();
    assert_eq!(error.to_string(), "ValueError: expected `,` or `]` at line 1 column 4");
});
```

## The string cache from Rust

The cache that `PythonParse` uses for short strings is available on its own.
`cached_py_string` returns a Python `str` for a `&str`, from the cache if it is there.
An extension that creates the same strings over and over, such as the field names of a model, can use it for those.

```rust
use jiter::cached_py_string;
use pyo3::prelude::*;

Python::attach(|py| {
    let first = cached_py_string(py, "field_name");
    let second = cached_py_string(py, "field_name");
    assert!(first.is(&second));
});
```

`cache_usage` and `cache_clear` are the functions of the same names in the Python package.
See [the string cache](../python/string-cache.md) for what is cached and how much memory it takes.

## Converting values

With the feature on, [`JsonValue`](json-value.md), `NumberInt` and `NumberAny` implement PyO3's `IntoPyObject`, so a
value parsed in Rust can be converted to Python objects later.
`PythonParse` is faster when the Python objects are all you want, since it never builds the `JsonValue`.
