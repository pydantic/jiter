---
description: "Write Python objects as JSON bytes with jiter.to_json: supported types, indented output, Decimal digits kept in full, and the differences from json.dumps."
---

# Writing JSON

[`jiter.to_json`](api.md#jiter.to_json) serializes a Python object and returns the JSON as `bytes`.
`jiter.dumps` is another name for it.

```python
import jiter

data = {'name': 'John', 'age': 30, 'tags': ['a', 'b'], 'owner': None}
print(jiter.to_json(data))
#> b'{"name":"John","age":30,"tags":["a","b"],"owner":null}'
```

The output is compact, with no space after `,` or `:`, and is encoded as UTF-8.
Non-ASCII characters are written as they are, not as `\u` escapes:

```python
import jiter

print(jiter.to_json('héllo').decode())
#> "héllo"
```

## Indented output

`indent` is the number of spaces each level of nesting is indented by.
Empty arrays and objects stay on one line.

```python
import jiter

print(jiter.to_json({'a': [1, 2], 'b': {}}, indent=2).decode())
"""
{
  "a": [
    1,
    2
  ],
  "b": {}
}
"""
```

## Types

| Python                     | JSON                                |
| -------------------------- | ----------------------------------- |
| `dict`                     | object                              |
| `list`, `tuple`            | array                               |
| `str`                      | string                              |
| `int`                      | integer, of any size                |
| `float`                    | float                               |
| `Decimal`, `LosslessFloat` | number, with every digit kept       |
| `bool`                     | `true`, `false`                     |
| `None`                     | `null`                              |
| `datetime`, `date`, `time` | string, in ISO 8601                 |
| `UUID`                     | string, lower case hex with hyphens |
| `Enum` member              | its `value`                         |
| instance of a dataclass    | object of its fields                |

Subclasses of the built-in types are written as the type they inherit from.
The last four rows are written as `pydantic_core.to_json` writes them.

```python
import dataclasses
import datetime
import enum
import uuid

import jiter


class Color(enum.Enum):
    RED = 'red'


@dataclasses.dataclass
class Point:
    x: int
    y: int


data = {
    'when': datetime.datetime(2026, 1, 2, 3, 4, 5, tzinfo=datetime.UTC),
    'day': datetime.date(2026, 1, 2),
    'id': uuid.UUID(int=1),
    'color': Color.RED,
    'point': Point(1, 2),
}
print(jiter.to_json(data, indent=2).decode())
"""
{
  "when": "2026-01-02T03:04:05Z",
  "day": "2026-01-02",
  "id": "00000000-0000-0000-0000-000000000001",
  "color": "red",
  "point": {
    "x": 1,
    "y": 2
  }
}
"""
```

A dict key may be a `str`, `int`, `float`, `bool`, `None`, `datetime`, `date`, `time`, `UUID`, or an `Enum` member
whose value is one of those.
Every key is written as a string:

```python
import jiter

print(jiter.to_json({2: 'two', False: 'no', None: 'nothing'}))
#> b'{"2":"two","false":"no","null":"nothing"}'
```

## Numbers kept exactly

A `Decimal` is written with every digit it has, and so is a [`LosslessFloat`](floats.md#losslessfloat), so a
document read with `float_mode='lossless-float'` or `float_mode='decimal'` is written back with no number rounded.
The digits are kept but the form of an exponent may change: an `E` is written as `e`, and a `Decimal` which Python
prints with an exponent is written with one, so `0.00000001` read as a `Decimal` is written as `1e-8`.

```python
from decimal import Decimal

import jiter

print(jiter.to_json({'price': Decimal('19.90'), 'big': 2**70}))
#> b'{"price":19.90,"big":1180591620717411303424}'

json_data = b'{"value":1.000000000000000000000000000001}'
data = jiter.from_json(json_data, float_mode='lossless-float')
assert jiter.to_json(data) == json_data
```

## Other types

A value of any other type raises `TypeError`.
`fallback` is a function called with such a value, and what it returns is written in its place:

```python
import jiter

data = {'tags': {'json'}}

try:
    jiter.to_json(data)
except TypeError as e:
    print(e)
    #> Object of type set is not JSON serializable

print(jiter.to_json(data, fallback=list))
#> b'{"tags":["json"]}'
```

What `fallback` returns may be a container whose values need `fallback` themselves.
It is also called for a dict key of an unsupported type, and then has to return something a key can be.
If it returns a value which is still not supported it is called again with that value, so a `fallback` which never
returns a supported type ends in `RecursionError`.

## `NaN` and `Infinity`

A float which is not finite is written as `NaN`, `Infinity` or `-Infinity`, and so is a `Decimal` or a
`LosslessFloat` which is not finite.
Those are not JSON, but [`from_json` reads them](parsing.md#nan-and-infinity) by default.
`allow_inf_nan=False` makes them an error:

```python
import jiter

print(jiter.to_json([float('nan'), float('inf')]))
#> b'[NaN,Infinity]'

try:
    jiter.to_json([float('nan')], allow_inf_nan=False)
except ValueError as e:
    print(e)
    #> Out of range float values are not JSON compliant: nan
```

## Errors

- `TypeError` for a value or dict key of an unsupported type, when there is no `fallback`.
- `ValueError` for a float, `Decimal` or `LosslessFloat` which is not finite, when `allow_inf_nan` is `False`.
  A `Decimal` which is a NaN other than `Decimal('NaN')`, such as `Decimal('sNaN')` or `Decimal('-NaN')`, raises it
  whatever the setting.
- `UnicodeEncodeError` for a `str` which holds a lone surrogate.
- `RecursionError` for containers nested more than 200 deep, which is also what a circular reference raises.
  What `fallback` returns and the value of an `Enum` member each count as a level.
- `RuntimeError` for a dict which changes while it is being written.
- `OverflowError` for a negative `indent`, and `MemoryError` for one too large to allocate.

## Differences from `json.dumps`

- It returns `bytes`, not `str`.
- The output has no space after `,` and `:`.
- Non-ASCII characters are not escaped, as with `ensure_ascii=False`.
- `datetime`, `date`, `time`, `UUID`, `Enum` members, dataclasses and `Decimal` are written without a `default`
  function.
- `fallback` takes the place of `default`.
  There is no `cls`, `sort_keys`, `separators` or `skipkeys`.
