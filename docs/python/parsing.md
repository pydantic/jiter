---
description: "What jiter.from_json returns for each JSON type in Python, what input it accepts, how it handles duplicate keys and NaN, and how it differs from json.loads."
---

# Parsing JSON

[`jiter.from_json`](api.md#jiter.from_json) parses one JSON document from `bytes` and returns a Python
object.
This page covers what it returns and what it rejects.

## Types

| JSON            | Python                                    |
| --------------- | ----------------------------------------- |
| object          | `dict`                                    |
| array           | `list`                                    |
| string          | `str`                                     |
| integer         | `int`                                     |
| float           | `float`, see [floats](floats.md) for more |
| `true`, `false` | `bool`                                    |
| `null`          | `None`                                    |

A number is an integer if it has no fraction and no exponent, so `10` is an `int` and `10.0` and `1e1` are floats.
An integer too large for 64 bits is still an `int`, not a float, up to 4,300 digits.
Beyond that it is an error, `number out of range`, which is the limit `json.loads` has by default.

```python
import jiter

print(jiter.from_json(b'[10, 10.0, 1e1, 123456789012345678901234567890]'))
#> [10, 10.0, 10.0, 123456789012345678901234567890]
```

## Input

The input has to be a `bytes` object holding UTF-8.
A `str`, `bytearray` or `memoryview` raises `TypeError`.

```python
import jiter

try:
    jiter.from_json('{"a": 1}')
except TypeError as e:
    print(e)
    #> 'str' object is not an instance of 'bytes'
```

The whole input has to be one JSON value, with nothing but whitespace after it.
A UTF-8 byte order mark at the start is an error, as is a string which is not valid UTF-8.

## Errors

Every parse error is a `ValueError`.
Its message ends with the line and column of the byte the parser stopped at, both counted from 1.
An input which ends at the start of a line, including an empty input, is reported at column 0.

```python
import jiter

for json_data in b'[1, 2,]', b'[1, 2] 3', b'{"a": 01}', b'["abc', b'':
    try:
        jiter.from_json(json_data)
    except ValueError as e:
        print(e)
        #> trailing comma at line 1 column 7
        #> trailing characters at line 1 column 8
        #> invalid number at line 1 column 8
        #> EOF while parsing a string at line 1 column 5
        #> EOF while parsing a value at line 1 column 0
```

The messages are the ones [`serde_json`](https://docs.rs/serde_json) uses.

Arrays and objects can be nested 200 deep.
A document nested any deeper raises `ValueError` with the message `recursion limit exceeded`.

## Duplicate keys

When an object has the same key more than once, the last value is kept, as with `json.loads`.
With `catch_duplicate_keys=True` it is an error:

```python
import jiter

json_data = b'{"foo": 1, "foo": 2}'
print(jiter.from_json(json_data))
#> {'foo': 2}

try:
    jiter.from_json(json_data, catch_duplicate_keys=True)
except ValueError as e:
    print(e)
    #> Detected duplicate key "foo" at line 1 column 18
```

The check costs a set lookup for each key, so it is off by default.

## `NaN` and `Infinity`

`NaN`, `Infinity` and `-Infinity` are not JSON, but many encoders write them, including Python's `json.dumps`.
jiter accepts them by default.
`allow_inf_nan=False` makes them errors:

```python
import jiter

print(jiter.from_json(b'[NaN, Infinity, -Infinity]'))
#> [nan, inf, -inf]

try:
    jiter.from_json(b'[NaN]', allow_inf_nan=False)
except ValueError as e:
    print(e)
    #> expected value at line 1 column 2
```

`allow_inf_nan` is about those three tokens only.
A number which is valid JSON but too large for a `float`, such as `1e400`, is `inf` whatever the setting.
Use [`float_mode='decimal'`](floats.md) to keep its value.

## Differences from `json.loads`

- The input is `bytes` only.
- There are no hooks: `object_hook`, `parse_float`, `parse_int` and `cls` have no equivalent.
  `float_mode` covers the common use of `parse_float`.
- Errors are `ValueError`, not its subclass `json.JSONDecodeError`, so there are no `lineno`, `colno` and `pos`
  attributes.
- The limit of 4,300 digits for an integer is fixed.
  `sys.set_int_max_str_digits` does not change it.
- Nesting is limited to 200 levels, where `json.loads` is limited by the interpreter's recursion limit.
