import decimal
from typing import Any, Literal

def from_json(
    json_data: bytes,
    /,
    *,
    allow_inf_nan: bool = True,
    cache_mode: Literal[True, False, 'all', 'keys', 'none'] = 'all',
    partial_mode: Literal[True, False, 'off', 'on', 'trailing-strings'] = False,
    catch_duplicate_keys: bool = False,
    float_mode: Literal['float', 'decimal', 'lossless-float'] = 'float',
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

    Returns:
        Python object built from the JSON input.
    """

loads = from_json
"""Alias of `from_json`, named after `json.loads`."""

def to_json(
    value: Any, /, *, indent: int | None = None, allow_inf_nan: bool = True
) -> bytes:
    """
    Serialize a Python object to JSON bytes.

    `None`, `bool`, `int`, `float`, `str`, `list`, `tuple` and `dict` are supported, along with their subclasses.
    `Decimal` and `LosslessFloat` are written as JSON numbers with every digit kept.
    A non-finite `Decimal` or `LosslessFloat` is treated as a non-finite float.
    Dict keys may be `str`, `int`, `float`, `bool` or `None`, and are written as strings.

    Arguments:
        value: The object to serialize
        indent: Pretty-print with this many spaces per level. `None`, the default, gives compact output
            with no whitespace.
        allow_inf_nan: Whether to write non-finite floats as `NaN`, `Infinity` and `-Infinity`, which
            `from_json` reads by default. If False they raise `ValueError`. Defaults to True.

    Returns:
        The JSON document, encoded as UTF-8. Non-ASCII characters are not escaped.

    Raises:
        TypeError: if a value or dict key has an unsupported type
        ValueError: if a float or `Decimal` is non-finite and `allow_inf_nan` is False, or if a `Decimal` is
            a NaN other than `Decimal('NaN')`, such as `Decimal('sNaN')` or `Decimal('-NaN')`
        UnicodeEncodeError: if a `str` value or dict key contains a lone surrogate
        RecursionError: if containers are nested more than 200 deep, which includes circular references
        RuntimeError: if a dict changes size or keys while it is being serialized
        OverflowError: if `indent` is negative
        MemoryError: if `indent` is too large to allocate
    """

dumps = to_json
"""Alias of `to_json`, named after `json.dumps`."""

def cache_clear() -> None:
    """
    Reset the string cache. A cache in use by a parse on another thread is left as it is.
    """

def cache_usage() -> int:
    """
    get the size of the string cache.

    Returns:
        Size of the string cache in bytes.
    """

class LosslessFloat:
    """
    Represents a float from JSON, by holding the underlying bytes representing a float from JSON.
    """
    def __init__(self, json_float: bytes) -> None:
        """Construct a LosslessFloat object from a JSON bytes slice"""

    def as_decimal(self) -> decimal.Decimal:
        """Construct a Python Decimal from the JSON bytes slice"""

    def __float__(self) -> float:
        """Construct a Python float from the JSON bytes slice"""

    def __bytes__(self) -> bytes:
        """Return the JSON bytes slice as bytes"""
