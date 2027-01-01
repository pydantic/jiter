---
description: "Install jiter and parse JSON in Python with from_json: its options for partial JSON, floats and duplicate keys, the errors it raises, and writing JSON back."
---

# jiter in Python

## Installation

```bash
pip/uv-add jiter
```

jiter needs Python 3.11 or later.
There are wheels on PyPI for CPython on Linux, macOS and Windows, including the free-threaded builds, and for GraalPy.
On a platform with no wheel, pip builds the package from source, which needs a
[Rust toolchain](https://rustup.rs).

If your program already uses Pydantic, you don't need this package: `model_validate_json` and `pydantic_core.from_json`
use the same parser.

## Parsing JSON

`from_json` parses a `bytes` object and returns the value it holds:

```python
import jiter

data = jiter.from_json(b'{"id": 123, "scores": [9.5, 7], "active": true, "owner": null}')
print(data)
#> {'id': 123, 'scores': [9.5, 7], 'active': True, 'owner': None}
```

The input has to be `bytes`.
Encode a `str` first:

```python
import jiter

text = '{"greeting": "héllo"}'
print(jiter.from_json(text.encode()))
#> {'greeting': 'héllo'}
```

`jiter.loads` is another name for `from_json`, for code written against the standard library's `json` module.
It takes `bytes` too, where `json.loads` also accepts `str`.

## Errors

Invalid JSON raises `ValueError`, with the line and column the parser stopped at:

```python
import jiter

try:
    jiter.from_json(b'{"id": 123,\n "scores": }')
except ValueError as e:
    print(e)
    #> expected value at line 2 column 12
```

## Options

`from_json` has five keyword arguments:

- `partial_mode` returns what has been parsed so far when the input stops early, see [partial JSON](partial.md).
- `float_mode` returns floats as `Decimal` or as [`LosslessFloat`](api.md#jiter.LosslessFloat) instead of
  `float`, see [floats](floats.md).
- `cache_mode` chooses which strings are cached between calls, see [the string cache](string-cache.md).
- `catch_duplicate_keys` makes a repeated key in an object an error, see
  [duplicate keys](parsing.md#duplicate-keys).
- `allow_inf_nan` controls whether `NaN` and `Infinity` are accepted, see
  [`NaN` and `Infinity`](parsing.md#nan-and-infinity).

## Writing JSON

`to_json` serializes a Python object to `bytes`, and `jiter.dumps` is another name for it:

```python
import jiter

print(jiter.to_json({'id': 123, 'scores': [9.5, 7], 'active': True, 'owner': None}))
#> b'{"id":123,"scores":[9.5,7],"active":true,"owner":null}'
```

See [writing JSON](serializing.md) for the types it accepts and its options.

[Examples](examples.md) has complete programs, and the [Python API reference](api.md) lists every function
and argument.
