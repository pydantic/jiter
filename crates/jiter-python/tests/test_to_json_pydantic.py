"""Tests of `to_json` taken from those of `pydantic_core.to_json` and of its serializer for `Any`.

They are in `tests/test_json.py` and `tests/serializers/` of pydantic-core. Where jiter differs on
purpose the expected value here is jiter's, and a comment gives pydantic-core's.
"""

import dataclasses
import json
import sys
from collections import namedtuple
from datetime import UTC, date, datetime, time, timedelta, timezone
from decimal import Decimal
from enum import Enum
from math import inf, nan
from pathlib import Path
from typing import Any, ClassVar
from uuid import UUID

import jiter
import pytest


class Foobar:
    def __str__(self):
        return 'Foobar.__str__'

    def __repr__(self):
        return '<Foobar repr>'


def fallback_func(v: Any) -> str:
    return f'fallback:{type(v).__name__}'


@dataclasses.dataclass(frozen=True)
class MyDataclass:
    class_var: ClassVar[int] = 1
    a: int
    b: str
    frog: dataclasses.InitVar[int]


def tz(**kwargs: float) -> timezone:
    return timezone(timedelta(**kwargs))


def test_to_json():
    assert jiter.to_json([1, 2]) == b'[1,2]'
    assert jiter.to_json([1, 2], indent=2) == b'[\n  1,\n  2\n]'
    assert jiter.to_json(['à', 'é']).decode('utf-8') == '["à","é"]'
    assert jiter.to_json(['à', 'é'], indent=2).decode('utf-8') == '[\n  "à",\n  "é"\n]'

    # kwargs required
    with pytest.raises(
        TypeError, match=r'takes 1 positional arguments? but 2 were given'
    ):
        jiter.to_json([1, 2], 2)  # type: ignore[misc]


def test_to_json_fallback():
    # pydantic-core: PydanticSerializationError, 'Unable to serialize unknown type'
    with pytest.raises(
        TypeError, match='^Object of type Foobar is not JSON serializable$'
    ):
        jiter.to_json(Foobar())

    assert jiter.to_json(Foobar(), fallback=fallback_func) == b'"fallback:Foobar"'


def test_cycle_same():
    def fallback_func_passthrough(obj: Any) -> Any:
        return obj

    # pydantic-core: ValueError, 'Circular reference detected (id repeated)'
    with pytest.raises(RecursionError, match='nested more than 200 deep'):
        jiter.to_json(Foobar(), fallback=fallback_func_passthrough)


def test_cycle_change():
    def fallback_func_change_id(obj: Any) -> Any:
        return Foobar()

    # pydantic-core: ValueError, 'Maximum serialization depth exceeded'
    with pytest.raises(RecursionError, match='nested more than 200 deep'):
        jiter.to_json(Foobar(), fallback=fallback_func_change_id)


class FoobarHash:
    def __str__(self):
        return 'Foobar.__str__'

    def __hash__(self):
        return 1


def test_json_key_fallback():
    x = {FoobarHash(): 1}
    assert jiter.to_json(x, fallback=fallback_func) == b'{"fallback:FoobarHash":1}'
    with pytest.raises(TypeError, match='^keys must be .*, not FoobarHash$'):
        jiter.to_json(x)


@pytest.mark.parametrize(
    'value', [None, 1, 1.0, True, 'foo', [1, 2, 3], {'a': 1, 'b': 2}]
)
def test_any_json_round_trip(value: Any):
    assert jiter.from_json(jiter.to_json(value)) == value
    assert json.loads(jiter.to_json(value)) == value


@pytest.mark.parametrize(
    'value,expected_json',
    [
        (None, b'null'),
        (1, b'1'),
        # pydantic-core: b'"1.123"'
        (Decimal('1.123'), b'1.123'),
        ((1, 2, 3), b'[1,2,3]'),
        ({1: 2, 'a': 4}, b'{"1":2,"a":4}'),
        (datetime(2022, 12, 3, 12, 30, 45), b'"2022-12-03T12:30:45"'),  # noqa: DTZ001
        (datetime(2032, 1, 1, 1, 1), b'"2032-01-01T01:01:00"'),  # noqa: DTZ001
        (date(2022, 12, 3), b'"2022-12-03"'),
        (time(12, 30, 45), b'"12:30:45"'),
        (MyDataclass(1, 'foo', 2), b'{"a":1,"b":"foo"}'),
        (
            [MyDataclass(1, 'a', 2), MyDataclass(2, 'b', 2)],
            b'[{"a":1,"b":"a"},{"a":2,"b":"b"}]',
        ),
        (namedtuple('Point', ['x', 'y'])(1, 2), b'[1,2]'),
    ],
)
def test_any_json(value: Any, expected_json: bytes):
    assert jiter.to_json(value) == expected_json


@pytest.mark.parametrize(
    'value,type_name,replacement,expected_json',
    [
        (b'foobar', 'bytes', 'foobar', b'"foobar"'),
        (bytearray(b'foobar'), 'bytearray', 'foobar', b'"foobar"'),
        (timedelta(hours=2), 'timedelta', 'PT2H', b'"PT2H"'),
        (
            Path('/foo/bar/spam.svg'),
            'P\\w+Path',
            '/foo/bar/spam.svg',
            b'"/foo/bar/spam.svg"',
        ),
        ({1, 2}, 'set', [1, 2], b'[1,2]'),
        (1 + 2j, 'complex', '1+2j', b'"1+2j"'),
    ],
)
def test_any_json_fallback_only(
    value: Any, type_name: str, replacement: Any, expected_json: bytes
):
    """Types that pydantic-core writes and jiter leaves to `fallback`."""
    with pytest.raises(
        TypeError, match=f'^Object of type {type_name} is not JSON serializable$'
    ):
        jiter.to_json(value)
    assert jiter.to_json(value, fallback=lambda _: replacement) == expected_json
    assert (
        jiter.to_json([value], fallback=lambda _: replacement)
        == b'[%s]' % expected_json
    )


@pytest.mark.parametrize('key', [(1, 'a', 2), (1,)])
def test_tuple_key(key: Any):
    # pydantic-core: b'{"1,a,2":3}' and b'{"1":3}'
    with pytest.raises(TypeError, match='^keys must be .*, not tuple$'):
        jiter.to_json({key: 3})


def test_recursion():
    v: list[Any] = [1, 2]
    v.append(v)
    # pydantic-core: ValueError, 'Circular reference detected (id repeated)'
    with pytest.raises(
        RecursionError, match='nested more than 200 deep, or a circular reference'
    ):
        jiter.to_json(v)


def test_unknown_type_fallback():
    def fallback(obj: Any) -> str:
        return f'fallback:{obj!r}'

    assert jiter.to_json(Foobar(), fallback=fallback) == b'"fallback:<Foobar repr>"'


class MyEnum(Enum):
    a = 1
    b = 'b'


def test_enum():
    assert jiter.to_json(MyEnum.a) == b'1'
    assert jiter.to_json(MyEnum.b) == b'"b"'
    assert jiter.to_json({MyEnum.a: 42}) == b'{"1":42}'
    assert jiter.to_json({MyEnum.b: 42}) == b'{"b":42}'


def test_dataclass_classvar():
    @dataclasses.dataclass
    class Foo:
        a: int
        b: str
        c: ClassVar[int] = 1

    assert jiter.to_json(Foo(1, 'a')) == b'{"a":1,"b":"a"}'

    @dataclasses.dataclass
    class Foo2(Foo):
        pass

    assert jiter.to_json(Foo2(2, 'b')) == b'{"a":2,"b":"b"}'


def test_dataclass_slots():
    @dataclasses.dataclass(slots=True)
    class Foo:
        a: int
        b: str

    assert jiter.to_json(Foo(1, 'a')) == b'{"a":1,"b":"a"}'

    @dataclasses.dataclass(slots=True)
    class Foo2(Foo):
        pass

    assert jiter.to_json(Foo2(2, 'b')) == b'{"a":2,"b":"b"}'


def test_dataclass_slots_init_vars():
    @dataclasses.dataclass(slots=True)
    class Foo:
        a: int
        b: str
        c: dataclasses.InitVar[int]
        d: ClassVar[int] = 42

    assert jiter.to_json(Foo(1, 'a', 42)) == b'{"a":1,"b":"a"}'


def test_slots_mixed():
    @dataclasses.dataclass(slots=True)
    class Model:
        x: int
        y: dataclasses.InitVar[str]
        z: ClassVar[str] = 'z-classvar'

    @dataclasses.dataclass
    class SubModel(Model):
        x2: int
        y2: dataclasses.InitVar[str]
        z2: ClassVar[str] = 'z2-classvar'

    dc = SubModel(x=1, y='a', x2=2, y2='b')
    assert dataclasses.asdict(dc) == {'x': 1, 'x2': 2}
    assert jiter.to_json(dc) == b'{"x":1,"x2":2}'
    # the first is written with the fields of its class already found, the second is not
    assert (
        jiter.to_json([dc, Model(3, 'c'), dc])
        == b'[{"x":1,"x2":2},{"x":3},{"x":1,"x2":2}]'
    )


def test_ser_json_inf_nan():
    # as pydantic-core with `ser_json_inf_nan='constants'`, which is the default of its `to_json`
    assert jiter.to_json(inf) == b'Infinity'
    assert jiter.to_json(nan) == b'NaN'
    assert jiter.to_json([inf]) == b'[Infinity]'
    assert jiter.to_json([nan]) == b'[NaN]'


def test_int_subclass_value_larger_than_i64():
    class IntSubclass(int):
        pass

    value = {'stuff': {'value': IntSubclass(9_223_372_036_854_775_809)}}
    assert jiter.to_json(value) == b'{"stuff":{"value":9223372036854775809}}'


def test_datetime():
    assert jiter.to_json(datetime(2022, 12, 2, 12, 13, 14)) == b'"2022-12-02T12:13:14"'  # noqa: DTZ001
    assert jiter.to_json(datetime(2022, 12, 2, 1)) == b'"2022-12-02T01:00:00"'  # noqa: DTZ001


@pytest.mark.parametrize(
    'value,expected',
    [
        (datetime(2022, 12, 2, 12, tzinfo=UTC), '2022-12-02T12:00:00Z'),
        (datetime(2022, 12, 2, 12, tzinfo=tz(hours=2)), '2022-12-02T12:00:00+02:00'),
        (
            datetime(2022, 12, 2, 12, tzinfo=tz(hours=2, minutes=30)),
            '2022-12-02T12:00:00+02:30',
        ),
        (datetime(2022, 12, 2, 12, tzinfo=tz(hours=-2)), '2022-12-02T12:00:00-02:00'),
        (
            datetime(2022, 12, 2, 12, tzinfo=tz(hours=-2, minutes=-30)),
            '2022-12-02T12:00:00-02:30',
        ),
        (
            datetime(2022, 12, 2, 12, 13, 14, 123456, tzinfo=tz(hours=-2)),
            '2022-12-02T12:13:14.123456-02:00',
        ),
    ],
)
def test_datetime_tz(value: datetime, expected: str):
    assert jiter.to_json(value).decode() == f'"{expected}"'
    assert jiter.to_json({value: 1}).decode() == f'{{"{expected}":1}}'


def test_date():
    assert jiter.to_json(date(2022, 12, 2)) == b'"2022-12-02"'
    assert (
        jiter.to_json({date(2022, 12, 2): date(2022, 12, 2)})
        == b'{"2022-12-02":"2022-12-02"}'
    )


def test_time():
    assert jiter.to_json(time(12, 13, 14)) == b'"12:13:14"'
    assert jiter.to_json(time(12, 13, 14, 123_456)) == b'"12:13:14.123456"'
    assert jiter.to_json(time(12, 13, 14, 123)) == b'"12:13:14.000123"'
    assert jiter.to_json(time(12, 13, 14, 123_000)) == b'"12:13:14.123000"'
    assert (
        jiter.to_json({time(12, 13, 14): time(12, 13, 14)})
        == b'{"12:13:14":"12:13:14"}'
    )


def test_date_time_keys():
    value = {
        datetime(2022, 12, 2, 12, 13, 14): 1,  # noqa: DTZ001
        date(2022, 12, 2): 2,
        time(12, 13, 14): 3,
    }
    assert (
        jiter.to_json(value) == b'{"2022-12-02T12:13:14":1,"2022-12-02":2,"12:13:14":3}'
    )


def test_uuid():
    value = UUID('12345678-1234-5678-1234-567812345678')
    assert jiter.to_json(value) == b'"12345678-1234-5678-1234-567812345678"'
    assert jiter.to_json({value: 1}) == b'{"12345678-1234-5678-1234-567812345678":1}'


@pytest.mark.skipif(
    sys.implementation.name != 'cpython', reason='only CPython counts references'
)
def test_no_references_left():
    values = [Foobar(), MyDataclass(1, 'a', 2), MyEnum.a]
    before = [sys.getrefcount(value) for value in values]
    for _ in range(10):
        jiter.to_json([values, {MyEnum.b: values}], fallback=fallback_func)
    assert [sys.getrefcount(value) for value in values] == before
