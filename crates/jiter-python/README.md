# jiter

[![CI](https://github.com/pydantic/jiter/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/pydantic/jiter/actions/workflows/ci.yml?query=branch%3Amain)
[![PyPI](https://img.shields.io/pypi/v/jiter.svg)](https://pypi.org/project/jiter/)
[![Python versions](https://img.shields.io/pypi/pyversions/jiter.svg)](https://pypi.org/project/jiter/)
[![license](https://img.shields.io/github/license/pydantic/jiter.svg)](https://github.com/pydantic/jiter/blob/main/LICENSE)

This is a standalone version of the JSON parser used in `pydantic-core`. The recommendation is to only use this package directly if you do not use `pydantic`.

Documentation is available at [pydantic.dev/docs/jiter](https://pydantic.dev/docs/jiter/).

The API is minimal:

```python
def from_json(
    json_data: bytes,
    /,
    *,
    allow_inf_nan: bool = True,
    cache_mode: Literal[True, False, 'all', 'keys', 'none'] = 'all',
    partial_mode: Literal[True, False, 'off', 'on', 'trailing-strings'] = False,
    catch_duplicate_keys: bool = False,
    float_mode: Literal['float', 'decimal', 'lossless-float'] = 'float',
    allow_comments: bool = False,
) -> Any:
    """
    Parse input bytes into a JSON object.

    Arguments:
        json_data: The JSON data to parse
        allow_inf_nan: Whether to allow the non-JSON tokens `NaN`, `Infinity` and `-Infinity` as numbers.
            This does not affect a number too large for a float, such as `1e400`.
            Defaults to True.
        cache_mode: cache Python strings to improve performance at the cost of some memory usage
            - True / 'all' - cache all strings
            - 'keys' - cache only object keys
            - False / 'none' - cache nothing
        partial_mode: How to handle incomplete strings:
            - False / 'off' - raise an exception if the input is incomplete
            - True / 'on' - allow incomplete JSON but discard the last string if it is incomplete
            - 'trailing-strings' - allow incomplete JSON, and include the last incomplete string in the output
        catch_duplicate_keys: if True, raise an exception if objects contain the same key multiple times
        float_mode: How to return floats: as a `float`, `Decimal` or `LosslessFloat`
        allow_comments: if True, allow `// line` and `/* block */` comments wherever whitespace is allowed (JSONC)

    Returns:
        Python object built from the JSON input.
    """


loads = from_json
"""Alias of `from_json`, named after `json.loads`."""


def to_json(
    value: Any,
    /,
    *,
    indent: int | None = None,
    allow_inf_nan: bool = True,
    fallback: Callable[[Any], Any] | None = None,
) -> bytes:
    """
    Serialize a Python object to JSON bytes.

    `None`, `bool`, `int`, `float`, `str`, `list`, `tuple` and `dict` are supported, along with their subclasses.
    `Decimal` and `LosslessFloat` are written as JSON numbers with every digit kept.
    A non-finite `Decimal` or `LosslessFloat` is treated as a non-finite float.

    These are written as `pydantic_core.to_json` writes them:

    * `datetime`, `date` and `time` as ISO 8601 strings, such as `"2024-01-02T03:04:05.000006+01:00"`.
      Microseconds are left out when they are zero, and an offset of zero from UTC is `Z`.
    * `UUID` as a string of lower case hex with hyphens.
    * An `Enum` member as its `value`.
    * An instance of a dataclass as an object of its fields.

    Dict keys may be `str`, `int`, `float`, `bool`, `None`, `datetime`, `date`, `time`, `UUID` or an `Enum`
    member whose value is one of those, and are written as strings.

    Arguments:
        value: The object to serialize
        indent: Pretty-print with this many spaces per level. `None`, the default, gives compact output
            with no whitespace.
        allow_inf_nan: Whether to write non-finite floats as `NaN`, `Infinity` and `-Infinity`, which
            `from_json` reads by default. If False they raise `ValueError`. Defaults to True.
        fallback: Called with a value or dict key whose type is not supported. What it returns is written in
            its place. For a value that may be a container holding values that need `fallback` themselves.
            For a dict key it has to be of a type a key can have, since `fallback` is called again with
            anything else.

    Returns:
        The JSON document, encoded as UTF-8. Non-ASCII characters are not escaped.

    Raises:
        TypeError: if a value or dict key has an unsupported type and there is no `fallback`
        ValueError: if a float or `Decimal` is non-finite and `allow_inf_nan` is False, or if a `Decimal` is
            a NaN other than `Decimal('NaN')`, such as `Decimal('sNaN')` or `Decimal('-NaN')`
        UnicodeEncodeError: if a `str` value or dict key contains a lone surrogate
        RecursionError: if containers are nested more than 200 deep, which includes circular references. What
            `fallback` returns and the value of an `Enum` member count as a level each, so a `fallback` that
            never returns a supported type raises it too
        RuntimeError: if a dict changes size or keys while it is being serialized
        OverflowError: if `indent` is negative
        MemoryError: if `indent` is too large to allocate
    """


dumps = to_json
"""Alias of `to_json`, named after `json.dumps`."""


def cache_clear() -> None:
    """
    Reset the string cache.
    """


def cache_usage() -> int:
    """
    Get the number of strings in the string cache. A cache in use by a parse on another thread is not counted.

    Returns:
        The number of strings cached.
    """
```

## Examples

The main function provided by Jiter is `from_json()`, which accepts a bytes object containing JSON and returns a Python dictionary, list or other value.

```python
import jiter

json_data = b'{"name": "John", "age": 30}'
parsed_data = jiter.from_json(json_data)
print(parsed_data)  # Output: {'name': 'John', 'age': 30}
```

`jiter.loads` is an alias of `from_json()`, for code written against the standard library's `json` module.
Like `from_json()` it takes `bytes`, not `str`.

### Serializing to JSON

`to_json()` serializes a Python object to JSON bytes, and `jiter.dumps` is an alias of it.
Unlike `json.dumps` it returns `bytes`, writes compact output with no spaces after `,` and `:`, and does not escape
non-ASCII characters.

```python
import jiter

data = {'name': 'John', 'age': 30, 'tags': ['a', 'b']}
print(jiter.to_json(data))  # Output: b'{"name":"John","age":30,"tags":["a","b"]}'
print(jiter.dumps(data, indent=2).decode())
```

Floats parsed with `float_mode='decimal'` or `float_mode='lossless-float'` are written back with every digit:

```python
import jiter

json_data = b'[1.000000000000000000000000000001]'
parsed_data = jiter.from_json(json_data, float_mode='lossless-float')
print(jiter.to_json(parsed_data))  # Output: b'[1.000000000000000000000000000001]'
```

`datetime`, `date`, `time`, `UUID`, `Enum` members and dataclasses are written as `pydantic_core.to_json` writes
them, and `fallback=` is called with a value of any other type, to give one to write in its place:

```python
import dataclasses
import datetime
import enum
import uuid

import jiter


class Status(enum.Enum):
    ACTIVE = 'active'


@dataclasses.dataclass
class User:
    id: uuid.UUID
    status: Status
    created: datetime.datetime
    groups: set[str]


user = User(
    id=uuid.UUID(int=1),
    status=Status.ACTIVE,
    created=datetime.datetime(2024, 1, 2, 3, 4, 5, tzinfo=datetime.timezone.utc),
    groups={'admin'},
)
print(jiter.to_json(user, indent=2, fallback=sorted).decode())
"""
{
  "id": "00000000-0000-0000-0000-000000000001",
  "status": "active",
  "created": "2024-01-02T03:04:05Z",
  "groups": [
    "admin"
  ]
}
"""
```

### Handling Partial JSON

Incomplete JSON objects can be parsed using the `partial_mode=` parameter.

```python
import jiter

partial_json = b'{"name": "John", "age": 30, "city": "New Yor'

# Raise error on incomplete JSON
try:
    jiter.from_json(partial_json, partial_mode=False)
except ValueError as e:
    print(f'Error: {e}')

# Parse incomplete JSON, discarding incomplete last field
result = jiter.from_json(partial_json, partial_mode=True)
print(result)  # Output: {'name': 'John', 'age': 30}

# Parse incomplete JSON, including incomplete last field
result = jiter.from_json(partial_json, partial_mode='trailing-strings')
print(result)  # Output: {'name': 'John', 'age': 30, 'city': 'New Yor'}
```

### Catching Duplicate Keys

The `catch_duplicate_keys=True` option can be used to raise a `ValueError` if an object contains duplicate keys.

```python
import jiter

json_with_dupes = b'{"foo": 1, "foo": 2}'

# Default behavior (last value wins)
result = jiter.from_json(json_with_dupes)
print(result)  # Output: {'foo': 2}

# Catch duplicate keys
try:
    jiter.from_json(json_with_dupes, catch_duplicate_keys=True)
except ValueError as e:
    print(f'Error: {e}')
```
