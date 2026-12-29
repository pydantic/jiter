import enum
import gc
import importlib.metadata
import json
import math
import struct
import sys
import threading
import uuid
from collections import OrderedDict
from concurrent.futures import ThreadPoolExecutor
from dataclasses import InitVar, dataclass, field
from datetime import UTC, date, datetime, time, timedelta, timezone, tzinfo
from decimal import Decimal
from math import inf
from pathlib import Path
from typing import Any, ClassVar

import jiter
import pytest
from dirty_equals import IsFloatNan

JITER_BENCH_DIR = Path(__file__).parent.parent.parent / 'jiter' / 'benches'

JITER_BENCH_NAMES = [
    'bigints_array',
    'floats_array',
    'massive_ints_array',
    'medium_response',
    'pass1',
    'pass2',
    'sentence',
    'short_numbers',
    'string_array_unique',
    'string_array',
    'true_array',
    'true_object',
    'unicode',
    'x100',
]
JITER_BENCH_DATAS = [
    (JITER_BENCH_DIR / f'{name}.json').read_bytes() for name in JITER_BENCH_NAMES
]


def test_python_parse_numeric():
    parsed = jiter.from_json(
        b'  { "int": 1, "bigint": 123456789012345678901234567890, "float": 1.2}  '
    )
    assert parsed == {'int': 1, 'bigint': 123456789012345678901234567890, 'float': 1.2}


def test_python_parse_other_cached():
    parsed = jiter.from_json(
        b'["string", true, false, null, NaN, Infinity, -Infinity]',
        allow_inf_nan=True,
        cache_mode=True,
    )
    assert parsed == ['string', True, False, None, IsFloatNan(), inf, -inf]


def test_python_parse_other_no_cache():
    parsed = jiter.from_json(
        b'["string", true, false, null]',
        cache_mode=False,
    )
    assert parsed == ['string', True, False, None]


def test_python_disallow_nan():
    with pytest.raises(ValueError, match='expected value at line 1 column 2'):
        jiter.from_json(b'[NaN]', allow_inf_nan=False)


def test_error():
    with pytest.raises(ValueError, match='EOF while parsing a list at line 1 column 9'):
        jiter.from_json(b'["string"')


def test_recursion_limit():
    with pytest.raises(
        ValueError, match='recursion limit exceeded at line 1 column 202'
    ):
        jiter.from_json(b'[' * 10_000)


def test_recursion_limit_incr():
    json = b'[' + b', '.join(b'[1]' for _ in range(2000)) + b']'
    v = jiter.from_json(json)
    assert len(v) == 2000

    v = jiter.from_json(json)
    assert len(v) == 2000


def test_extracted_value_error():
    with pytest.raises(ValueError, match='expected value at line 1 column 1'):
        jiter.from_json(b'xx')


def test_partial_array():
    json = b'["string", true, null, 1, "foo'

    with pytest.raises(
        ValueError, match='EOF while parsing a string at line 1 column 30'
    ):
        jiter.from_json(json, partial_mode=False)

    parsed = jiter.from_json(json, partial_mode=True)
    assert parsed == ['string', True, None, 1]

    # test that stopping at every points is ok
    for i in range(1, len(json)):
        parsed = jiter.from_json(json[:i], partial_mode=True)
        assert isinstance(parsed, list)


def test_partial_array_trailing_strings():
    json = b'["string", true, null, 1, "foo'
    parsed = jiter.from_json(json, partial_mode='trailing-strings')
    assert parsed == ['string', True, None, 1, 'foo']

    # test that stopping at every points is ok
    for i in range(1, len(json)):
        parsed = jiter.from_json(json[:i], partial_mode='trailing-strings')
        assert isinstance(parsed, list)


def test_partial_array_first():
    json = b'['
    parsed = jiter.from_json(json, partial_mode=True)
    assert parsed == []

    with pytest.raises(ValueError, match='EOF while parsing a list at line 1 column 1'):
        jiter.from_json(json)

    with pytest.raises(ValueError, match='EOF while parsing a list at line 1 column 1'):
        jiter.from_json(json, partial_mode='off')


def test_partial_object():
    json = b'{"a": 1, "b": 2, "c'
    parsed = jiter.from_json(json, partial_mode=True)
    assert parsed == {'a': 1, 'b': 2}

    # test that stopping at every points is ok
    for i in range(1, len(json)):
        parsed = jiter.from_json(json, partial_mode=True)
        assert isinstance(parsed, dict)


def test_partial_object_string():
    json = b'{"a": 1, "b": 2, "c": "foo'
    parsed = jiter.from_json(json, partial_mode=True)
    assert parsed == {'a': 1, 'b': 2}
    parsed = jiter.from_json(json, partial_mode='on')
    assert parsed == {'a': 1, 'b': 2}

    # test that stopping at every points is ok
    for i in range(1, len(json)):
        parsed = jiter.from_json(json, partial_mode=True)
        assert isinstance(parsed, dict)

    json = b'{"title": "Pride and Prejudice", "author": "Jane A'
    parsed = jiter.from_json(json, partial_mode=True)
    assert parsed == {'title': 'Pride and Prejudice'}


def test_partial_object_string_trailing_strings():
    json = b'{"a": 1, "b": 2, "c": "foo'
    parsed = jiter.from_json(json, partial_mode='trailing-strings')
    assert parsed == {'a': 1, 'b': 2, 'c': 'foo'}

    # test that stopping at every points is ok
    for i in range(1, len(json)):
        parsed = jiter.from_json(json, partial_mode=True)
        assert isinstance(parsed, dict)

    json = b'{"title": "Pride and Prejudice", "author": "Jane A'
    parsed = jiter.from_json(json, partial_mode='trailing-strings')
    assert parsed == {'title': 'Pride and Prejudice', 'author': 'Jane A'}


def test_partial_json_invalid_utf8_bytes():
    missing_closing_quote_string = '"abc€'
    missing_closing_quote_bytes = (
        missing_closing_quote_string.encode()
    )  # b'"abc\xe2\x82\xac'
    result = jiter.from_json(
        missing_closing_quote_bytes, partial_mode='trailing-strings'
    )
    assert result == 'abc€'

    # remove the last byte to create an invalid UTF-8 sequence
    non_unicode_partial_string_bytes = missing_closing_quote_bytes[
        :-1
    ]  # b'"abc\xe2\x82' - missing last byte of €

    # This should fail by default (incomplete UTF-8 sequence)...
    with pytest.raises(ValueError, match='EOF while parsing a string'):
        jiter.from_json(non_unicode_partial_string_bytes)

    # ...but succeed in partial mode by truncating to valid UTF-8 boundary
    result = jiter.from_json(
        non_unicode_partial_string_bytes, partial_mode='trailing-strings'
    )
    assert result == 'abc'

    # However, truly invalid UTF-8 (not just incomplete) should always raise an error
    # Byte \xff is always invalid in UTF-8
    for invalid_utf8_bytes in (b'"abc\xff', b'"abc\xffdef'):
        # This should fail by default (invalid UTF-8 sequence)...
        with pytest.raises(ValueError, match='EOF while parsing a string'):
            jiter.from_json(invalid_utf8_bytes)

        # ...but ALSO WITH partial mode
        with pytest.raises(ValueError, match='invalid unicode code point'):
            jiter.from_json(invalid_utf8_bytes, partial_mode='trailing-strings')

    # It should not truncate valid content
    valid_utf8_bytes = b'"abc\xe2\x82\xac"'
    result = jiter.from_json(valid_utf8_bytes, partial_mode='trailing-strings')
    assert result == 'abc€'


def test_partial_nested():
    json = b'{"a": 1, "b": 2, "c": [1, 2, {"d": 1, '
    parsed = jiter.from_json(json, partial_mode=True)
    assert parsed == {'a': 1, 'b': 2, 'c': [1, 2, {'d': 1}]}

    # test that stopping at every points is ok
    for i in range(1, len(json)):
        parsed = jiter.from_json(json[:i], partial_mode=True)
        assert isinstance(parsed, dict)


def test_partial_error():
    json = b'["string", true, null, 1, "foo'

    with pytest.raises(
        ValueError, match='EOF while parsing a string at line 1 column 30'
    ):
        jiter.from_json(json, partial_mode=False)

    assert jiter.from_json(json, partial_mode=True) == ['string', True, None, 1]

    msg = "Invalid partial mode, should be `'off'`, `'on'`, `'trailing-strings'` or a `bool`"
    with pytest.raises(ValueError, match=msg):
        jiter.from_json(json, partial_mode='wrong')  # type: ignore
    with pytest.raises(TypeError, match=msg):
        jiter.from_json(json, partial_mode=123)  # type: ignore


@pytest.mark.parametrize('partial_mode', ['off', 'on', 'trailing-strings'])
@pytest.mark.parametrize(
    'json, error',
    [
        (
            b'[{"a": "foo", "b": 1}, {"a": "bar": 2}, {"a": "baz", "b": 3}]',
            'expected `,` or `}`',
        ),
        (b'[1 2]', 'expected `,` or `]`'),
        (b'[1;2]', 'expected `,` or `]`'),
        (b'{"a": 1 "b": 2}', 'expected `,` or `}`'),
        (b'{"a": 1; "b": 2}', 'expected `,` or `}`'),
        (b'{"a": [1 2]}', 'expected `,` or `]`'),
        (b'[{"a": 1 "b": 2}]', 'expected `,` or `}`'),
    ],
)
def test_partial_invalid_delimiters(json, error, partial_mode):
    with pytest.raises(ValueError) as exc_info:
        jiter.from_json(json, partial_mode=partial_mode)
    assert str(exc_info.value).startswith(error)


@pytest.mark.parametrize('partial_mode', ['on', 'trailing-strings'])
@pytest.mark.parametrize('cache_mode', ['all', 'keys', 'none'])
@pytest.mark.parametrize('float_mode', ['float', 'decimal', 'lossless-float'])
@pytest.mark.parametrize('catch_duplicate_keys', [False, True])
def test_partial_invalid_delimiters_options(
    partial_mode, cache_mode, float_mode, catch_duplicate_keys
):
    with pytest.raises(ValueError, match='expected `,` or `}`'):
        jiter.from_json(
            b'{"a": 1.5; "b": 2}',
            partial_mode=partial_mode,
            cache_mode=cache_mode,
            float_mode=float_mode,
            catch_duplicate_keys=catch_duplicate_keys,
        )


@pytest.mark.parametrize('partial_mode', ['on', 'trailing-strings'])
def test_partial_valid_prefixes(partial_mode):
    json = b'{"a": [1, 2.5, true, false, null, "text"], "b": {"c": 3}}'
    for end in range(1, len(json) + 1):
        assert isinstance(jiter.from_json(json[:end], partial_mode=partial_mode), dict)
    # Partial mode still ignores bytes following a complete root value.
    assert jiter.from_json(b'[1] trailing', partial_mode=partial_mode) == [1]
    with pytest.raises(ValueError, match='trailing characters'):
        jiter.from_json(b'[1] trailing', partial_mode=False)


def test_python_cache_usage_all():
    jiter.cache_clear()
    parsed = jiter.from_json(b'{"foo": "bar", "spam": 3}', cache_mode='all')
    assert parsed == {'foo': 'bar', 'spam': 3}
    assert jiter.cache_usage() == 3


def test_python_cache_usage_keys():
    jiter.cache_clear()
    parsed = jiter.from_json(b'{"foo": "bar", "spam": 3}', cache_mode='keys')
    assert parsed == {'foo': 'bar', 'spam': 3}
    assert jiter.cache_usage() == 2


def test_python_cache_usage_none():
    jiter.cache_clear()
    parsed = jiter.from_json(
        b'{"foo": "bar", "spam": 3}',
        cache_mode='none',
    )
    assert parsed == {'foo': 'bar', 'spam': 3}
    assert jiter.cache_usage() == 0


def test_cache_mode_bool():
    json = b'{"foo": "bar", "spam": 3}'
    jiter.cache_clear()
    assert jiter.from_json(json, cache_mode=False) == {'foo': 'bar', 'spam': 3}
    assert jiter.cache_usage() == 0
    assert jiter.from_json(json, cache_mode=True) == {'foo': 'bar', 'spam': 3}
    assert jiter.cache_usage() == 3


def test_version():
    assert jiter.__version__ == importlib.metadata.version('jiter')


def test_use_tape():
    json = b'  "foo\\nbar"  '
    jiter.cache_clear()
    parsed = jiter.from_json(json, cache_mode=False)
    assert parsed == 'foo\nbar'


def test_unicode():
    json = '{"💩": "£"}'.encode()
    jiter.cache_clear()
    parsed = jiter.from_json(json, cache_mode=False)
    assert parsed == {'💩': '£'}


def test_unicode_cache():
    json = '{"💩": "£"}'.encode()
    jiter.cache_clear()
    parsed = jiter.from_json(json)
    assert parsed == {'💩': '£'}


def test_json_float():
    f = jiter.LosslessFloat(b'123.45')
    assert str(f) == '123.45'
    assert repr(f) == 'LosslessFloat(123.45)'
    assert float(f) == 123.45
    assert f.as_decimal() == Decimal('123.45')
    assert bytes(f) == b'123.45'


def test_json_float_scientific():
    f = jiter.LosslessFloat(b'123e4')
    assert str(f) == '123e4'
    assert float(f) == 123e4
    assert f.as_decimal() == Decimal('123e4')


def test_json_float_invalid():
    with pytest.raises(ValueError, match='trailing characters at line 1 column 6'):
        jiter.LosslessFloat(b'123.4x')


def test_lossless_floats():
    f = jiter.from_json(b'12.3')
    assert isinstance(f, float)
    assert f == 12.3

    f = jiter.from_json(b'12.3', float_mode='float')
    assert isinstance(f, float)
    assert f == 12.3

    f = jiter.from_json(b'12.3', float_mode='lossless-float')
    assert isinstance(f, jiter.LosslessFloat)
    assert str(f) == '12.3'
    assert float(f) == 12.3
    assert f.as_decimal() == Decimal('12.3')

    f = jiter.from_json(b'123.456789123456789e45', float_mode='lossless-float')
    assert isinstance(f, jiter.LosslessFloat)
    assert 123e45 < float(f) < 124e45
    assert f.as_decimal() == Decimal('1.23456789123456789E+47')
    assert bytes(f) == b'123.456789123456789e45'
    assert str(f) == '123.456789123456789e45'
    assert repr(f) == 'LosslessFloat(123.456789123456789e45)'

    f = jiter.from_json(b'123', float_mode='lossless-float')
    assert isinstance(f, int)
    assert f == 123

    with pytest.raises(ValueError, match='expected value at line 1 column 1'):
        jiter.from_json(b'wrong', float_mode='lossless-float')

    with pytest.raises(ValueError, match='trailing characters at line 1 column 2'):
        jiter.from_json(b'1wrong', float_mode='lossless-float')


def test_decimal_floats():
    f = jiter.from_json(b'12.3')
    assert isinstance(f, float)
    assert f == 12.3

    f = jiter.from_json(b'12.3', float_mode='decimal')
    assert isinstance(f, Decimal)
    assert f == Decimal('12.3')

    f = jiter.from_json(b'123.456789123456789e45', float_mode='decimal')
    assert isinstance(f, Decimal)
    assert f == Decimal('1.23456789123456789E+47')

    f = jiter.from_json(b'123', float_mode='decimal')
    assert isinstance(f, int)
    assert f == 123

    with pytest.raises(ValueError, match='expected value at line 1 column 1'):
        jiter.from_json(b'wrong', float_mode='decimal')

    with pytest.raises(ValueError, match='trailing characters at line 1 column 2'):
        jiter.from_json(b'1wrong', float_mode='decimal')


def test_unicode_roundtrip():
    original = ['中文']
    json_data = json.dumps(original).encode()
    assert jiter.from_json(json_data) == original
    assert json.loads(json_data) == original


def test_unicode_roundtrip_ensure_ascii():
    original = {'name': '中文'}
    json_data = json.dumps(original, ensure_ascii=False).encode()
    assert jiter.from_json(json_data, cache_mode=False) == original
    assert json.loads(json_data) == original


@pytest.mark.parametrize('cache_mode', ['all', 'keys', 'none'])
@pytest.mark.parametrize(
    'string',
    [
        rb'"\ud83c"',
        rb'"\uDFFF"',
        rb'"\ud800\u0000\udfff"',
        rb'"text\udce2\udc80\udc99text"',
        # the first of these has no other half, the second has
        rb'"\ud83c\ud83c\udf55"',
        rb'"\udf55\udbff\n\ud83c\u0041"',
        '"é\\udc00💩"'.encode(),
    ],
)
def test_lone_surrogate(string: bytes, cache_mode: Any):
    json_data = b'[%b, {%b: 1}, {"a": 1, %b: 2}]' % (string, string, string)
    assert jiter.from_json(json_data, cache_mode=cache_mode) == json.loads(json_data)


@pytest.mark.parametrize(
    'tail',
    [
        b'',
        # the other half of a leading surrogate could still follow
        rb'\ud83c',
        rb'\ud83c\udf',
        # a character that is cut off, also in place of an escape's digits
        b'\xe2\x82',
        b'\\u1\xe2\x82',
    ],
)
def test_lone_surrogate_partial(tail: bytes):
    json_data = rb'["\udf55' + tail
    parsed = jiter.from_json(json_data, partial_mode='trailing-strings')
    assert parsed == ['\udf55']

    with pytest.raises(ValueError, match='EOF while parsing a string'):
        jiter.from_json(json_data)


@pytest.mark.parametrize('partial_mode', ['off', 'on', 'trailing-strings'])
def test_lone_surrogate_invalid_escape(partial_mode: Any):
    with pytest.raises(ValueError, match='invalid escape at line 1 column 10$'):
        jiter.from_json(rb'"\ud800\uZZZZ"', partial_mode=partial_mode)


@pytest.mark.parametrize('invalid', [b'\xff', b'\xe2\x82', b'\xed\xa0\xbc'])
def test_lone_surrogate_invalid_utf8(invalid: bytes):
    """A surrogate can be escaped, but the input itself has to be UTF-8."""
    for json_data, column in [(b'"\\ud83c%b"', 8), (b'"%b\\ud83c"', 2)]:
        error = f'invalid unicode code point at line 1 column {column}$'
        with pytest.raises(ValueError, match=error):
            jiter.from_json(json_data % invalid)


def test_catch_duplicate_keys():
    assert jiter.from_json(b'{"foo": 1, "foo": 2}') == {'foo': 2}

    with pytest.raises(
        ValueError, match='Detected duplicate key "foo" at line 1 column 18'
    ):
        jiter.from_json(b'{"foo": 1, "foo": 2}', catch_duplicate_keys=True)

    with pytest.raises(
        ValueError, match='Detected duplicate key "foo" at line 1 column 28'
    ):
        jiter.from_json(b'{"foo": 1, "bar": 2, "foo": 2}', catch_duplicate_keys=True)

    # lone surrogates are not replaced by the same character
    json_data = rb'{"\ud83c": 1, "\ud83d": 2}'
    parsed = jiter.from_json(json_data, catch_duplicate_keys=True)
    assert list(parsed) == ['\ud83c', '\ud83d']

    with pytest.raises(ValueError) as exc_info:
        jiter.from_json(rb'{"\ud83c": 1, "\uD83C": 2}', catch_duplicate_keys=True)
    assert str(exc_info.value) == r'Detected duplicate key "\ud83c" at line 1 column 24'


@pytest.mark.parametrize(
    'key',
    [r'\ud83d', r'\\ud83d', r'a\"\\\udfff\n', r'a\"b\\c\n'],
)
def test_duplicate_key_escapes(key: str):
    # A duplicate is reported before its value, even when that value is cut off.
    data = f'{{"{key}":1, "{key}"  :'.encode()
    with pytest.raises(ValueError) as exc_info:
        jiter.from_json(data, catch_duplicate_keys=True, partial_mode='on')
    assert (
        str(exc_info.value)
        == f'Detected duplicate key "{key}" at line 1 column {len(data)}'
    )


def test_against_json():
    for data in JITER_BENCH_DATAS:
        assert jiter.from_json(data) == json.loads(data)


@pytest.mark.skipif(
    sys.implementation.name != 'cpython', reason='singletons are a CPython detail'
)
def test_short_strings_are_singletons():
    """CPython interns the empty string and every single Latin-1 character."""
    for code in [None, ord('a'), ord(' '), 0x7F]:
        # not a literal: before Python 3.12 the compiler's `'a'` is not the singleton
        s = '' if code is None else chr(code)
        data = json.dumps([s, {s: s}]).encode()
        for cache_mode in (True, False):
            parsed, obj = jiter.from_json(data, cache_mode=cache_mode)
            assert parsed is s
            key, value = next(iter(obj.items()))
            assert key is s
            assert value is s


@pytest.mark.skipif(
    sys.platform == 'emscripten', reason='threads not supported on pyodide'
)
def test_multithreaded_parsing():
    """Basic sanity check that running a parse in multiple threads is fine."""
    expected_datas = [json.loads(data) for data in JITER_BENCH_DATAS]

    def assert_jiter_ok(data: bytes, expected: Any) -> bool:
        return jiter.from_json(data) == expected

    with ThreadPoolExecutor(8) as pool:
        results = []
        for _ in range(1000):
            for data, expected_result in zip(JITER_BENCH_DATAS, expected_datas):
                results.append(pool.submit(assert_jiter_ok, data, expected_result))

        for result in results:
            assert result.result()


@pytest.mark.skipif(sys.implementation.name != 'cpython', reason='uses CPython gc APIs')
def test_cache_clear_during_parse_does_not_deadlock():
    # on CPython <= 3.11 a GC can run inside the parser's allocations, on newer versions it's deferred
    # to the eval loop, so only older versions exercise a cache_clear while a parse holds the cache
    unraisable = []

    def callback(phase, info):
        jiter.cache_clear()

    data = ('[' + ','.join('{"key": "value"}' for _ in range(50_000)) + ']').encode()
    thresholds = gc.get_threshold()
    gc.callbacks.append(callback)
    hook = sys.unraisablehook
    sys.unraisablehook = unraisable.append
    try:
        gc.set_threshold(1)
        result = jiter.from_json(data, cache_mode=True)
    finally:
        sys.unraisablehook = hook
        gc.callbacks.remove(callback)
        gc.set_threshold(*thresholds)

    assert len(result) == 50_000
    assert unraisable == []


def test_loads_alias():
    assert jiter.loads is jiter.from_json
    assert jiter.loads(b'{"a": [1, 2.5, null]}') == {'a': [1, 2.5, None]}
    assert jiter.loads(b'["foo', partial_mode='trailing-strings') == ['foo']


@pytest.mark.parametrize('allow_inf_nan', [True, False])
def test_number_too_large_is_inf_whatever_allow_inf_nan(allow_inf_nan: bool):
    # `allow_inf_nan` is about the `NaN` and `Infinity` tokens, `1e400` is valid JSON
    assert jiter.from_json(b'[1e400, -1e400]', allow_inf_nan=allow_inf_nan) == [
        inf,
        -inf,
    ]
    assert json.loads('[1e400, -1e400]') == [inf, -inf]


@pytest.mark.parametrize('token', [b'Infinity', b'-Infinity', b'NaN'])
def test_inf_nan_tokens_need_allow_inf_nan(token: bytes):
    expected = float(token.decode())
    value = jiter.from_json(token, allow_inf_nan=True)
    assert value == expected or (math.isnan(value) and math.isnan(expected))
    # a syntax error, as for any other text that is not JSON
    with pytest.raises(ValueError, match='at line 1 column'):
        jiter.from_json(token, allow_inf_nan=False)


def test_dumps_alias():
    assert jiter.dumps is jiter.to_json


@pytest.mark.parametrize(
    'value,expected',
    [
        (None, b'null'),
        (True, b'true'),
        (False, b'false'),
        (0, b'0'),
        (-(2**63), b'-9223372036854775808'),
        (2**64, b'18446744073709551616'),
        (-(10**40), b'-' + b'1' + b'0' * 40),
        (1.0, b'1.0'),
        (0.1, b'0.1'),
        (-0.0, b'-0.0'),
        ('', b'""'),
        ('h\u00e9llo "q"\n\x00', 'h\u00e9llo \\"q\\"\\n\\u0000'.join('""').encode()),
        ('\U0001f600', b'"\xf0\x9f\x98\x80"'),
        ([], b'[]'),
        ({}, b'{}'),
        ([1, [2, (3, 4)], {}], b'[1,[2,[3,4]],{}]'),
        ({'a': 1, 'b': [None, 'c']}, b'{"a":1,"b":[null,"c"]}'),
        (
            {1: 1, 2**70: 2, None: 3, 1.5: 4, False: 5},
            b'{"1":1,"1180591620717411303424":2,"null":3,"1.5":4,"false":5}',
        ),
        (Decimal('1.10'), b'1.10'),
        (jiter.LosslessFloat(b' 1.25 '), b'1.25'),
        (jiter.LosslessFloat(b'\n-1e5\t\r'), b'-1e5'),
        (Decimal('1E+2'), b'1e+2'),
        (Decimal('0E-10'), b'0e-10'),
        (Decimal('-0'), b'-0'),
        (Decimal('-1.5E-7'), b'-1.5e-7'),
        ({-5: 1, 2.0: 2, -0.25: 3}, b'{"-5":1,"2.0":2,"-0.25":3}'),
        (
            Decimal('1.000000000000000000000000000001'),
            b'1.000000000000000000000000000001',
        ),
        (
            jiter.LosslessFloat(b'1.000000000000000000000000000001'),
            b'1.000000000000000000000000000001',
        ),
    ],
)
def test_to_json(value: Any, expected: bytes):
    assert jiter.to_json(value) == expected


def test_to_json_subclasses():
    class Repr(int):
        def __repr__(self):
            return 'junk'

        __str__ = __repr__

    class IntEnum(enum.IntEnum):
        A = 1

    class StrEnum(str, enum.Enum):
        A = 'a'

    value = [
        Repr(5),
        Repr(2**80),
        IntEnum.A,
        StrEnum.A,
        OrderedDict(a=1),
        {Repr(2**80): IntEnum.A},
    ]
    expected = (
        b'[5,1208925819614629174706176,1,"a",{"a":1},{"1208925819614629174706176":1}]'
    )
    assert jiter.to_json(value) == expected


def test_to_json_decimal_subclass():
    calls: list[str] = []

    class Str(Decimal):
        def __str__(self):
            calls.append('str')
            return 'junk'

        def __repr__(self):
            calls.append('repr')
            return 'junk'

    assert jiter.to_json([Str('1.50'), Str('NaN')]) == b'[1.50,NaN]'
    assert calls == []


@pytest.mark.skipif(
    sys.platform == 'emscripten', reason='threads not supported on pyodide'
)
@pytest.mark.skipif(
    sys.implementation.name != 'cpython',
    reason='the resizing thread fails on GraalPy',
)
def test_to_json_dict_resized_by_another_thread():
    value: dict[str, Any] = {str(i): [i, None] for i in range(500)}
    stop = threading.Event()

    def resize():
        while not stop.is_set():
            value['extra'] = 1
            del value['extra']

    thread = threading.Thread(target=resize)
    thread.start()
    try:
        for _ in range(300):
            try:
                json_data = jiter.to_json(value)
            except RuntimeError as exc:
                assert str(exc) in (
                    'dictionary changed size during iteration',
                    'dictionary keys changed during iteration',
                )
            else:
                assert len(jiter.from_json(json_data)) in (500, 501)
    finally:
        stop.set()
        thread.join()


@pytest.mark.skipif(
    sys.platform == 'emscripten', reason='threads not supported on pyodide'
)
@pytest.mark.skipif(
    sys.implementation.name != 'cpython',
    reason='the resizing thread does not stop on GraalPy, whatever the main thread does',
)
def test_to_json_list_resized_by_another_thread():
    value: list[int] = []
    stop = threading.Event()

    def resize():
        while not stop.is_set():
            value.append(1)
            value.clear()

    thread = threading.Thread(target=resize)
    thread.start()
    try:
        for _ in range(20_000):
            for item in jiter.from_json(jiter.to_json([value, value, value])):
                assert item in ([], [1])
    finally:
        stop.set()
        thread.join()


@pytest.mark.parametrize('json_data', JITER_BENCH_DATAS, ids=JITER_BENCH_NAMES)
def test_to_json_round_trip(json_data: bytes):
    value = jiter.from_json(json_data)
    assert jiter.from_json(jiter.to_json(value)) == value
    assert jiter.to_json(value, indent=2).decode() == json.dumps(
        value, indent=2, ensure_ascii=False
    )

    lossless = jiter.from_json(json_data, float_mode='lossless-float')
    assert jiter.from_json(jiter.to_json(lossless)) == value


def test_to_json_indent():
    value = {'a': [1, {'b': []}], 'c': {}}
    assert jiter.to_json(value, indent=2).decode() == (
        '{\n  "a": [\n    1,\n    {\n      "b": []\n    }\n  ],\n  "c": {}\n}'
    )
    assert jiter.to_json([1, 2], indent=0) == b'[\n1,\n2\n]'
    with pytest.raises(OverflowError):
        jiter.to_json(value, indent=-1)
    with pytest.raises(MemoryError, match='cannot allocate an indent of'):
        jiter.to_json(1, indent=2 ** (struct.calcsize('P') * 8) - 1)


def test_to_json_inf_nan():
    value = [
        inf,
        -inf,
        float('nan'),
        None,
        Decimal('NaN'),
        Decimal('-Infinity'),
        {inf: 1},
    ]
    json_data = jiter.to_json(value)
    assert json_data == b'[Infinity,-Infinity,NaN,null,NaN,-Infinity,{"Infinity":1}]'
    assert jiter.to_json([float('nan')], indent=1) == b'[\n NaN\n]'
    assert jiter.from_json(json_data)[:4] == [inf, -inf, IsFloatNan(), None]

    lossless = jiter.from_json(b'[NaN, -Infinity]', float_mode='lossless-float')
    assert jiter.to_json(lossless) == b'[NaN,-Infinity]'


@pytest.mark.parametrize(
    'value,repr_',
    [
        (inf, 'inf'),
        (-inf, '-inf'),
        (float('nan'), 'nan'),
        ([1, {'a': inf}], 'inf'),
        ({float('nan'): 1}, 'nan'),
        (Decimal('Infinity'), 'inf'),
    ],
)
def test_to_json_inf_nan_disallowed(value: Any, repr_: str):
    with pytest.raises(
        ValueError, match=f'^Out of range float values are not JSON compliant: {repr_}$'
    ):
        jiter.to_json(value, allow_inf_nan=False)


@pytest.mark.parametrize(
    'value,exc_type,message',
    [
        (object(), TypeError, 'Object of type object is not JSON serializable'),
        ([1, {2, 3}], TypeError, 'Object of type set is not JSON serializable'),
        ({'a': b'x'}, TypeError, 'Object of type bytes is not JSON serializable'),
        (
            {(1,): 1},
            TypeError,
            'keys must be str, int, float, bool, None, datetime, date, time, UUID or Enum, not tuple',
        ),
        (Decimal('sNaN'), ValueError, '"sNaN" is not a JSON number'),
        (Decimal('-NaN'), ValueError, '"-NaN" is not a JSON number'),
        ({'\ud800': 1}, UnicodeEncodeError, 'surrogates not allowed'),
        ('\ud800', UnicodeEncodeError, 'surrogates not allowed'),
    ],
)
def test_to_json_errors(value: Any, exc_type: type[Exception], message: str):
    with pytest.raises(exc_type, match=message):
        jiter.to_json(value)


@pytest.mark.parametrize('empty,expected', [([], b'[]'), ((), b'[]'), ({}, b'{}')])
def test_to_json_empty_containers(empty: Any, expected: bytes):
    assert jiter.to_json(empty) == expected
    assert jiter.to_json(empty, indent=2) == expected
    assert jiter.to_json([empty, {'a': empty}]) == b'[%s,{"a":%s}]' % (
        expected,
        expected,
    )
    assert jiter.to_json([empty], indent=1) == b'[\n %s\n]' % expected

    # an empty container counts towards the depth limit as any other does
    nested: Any = empty
    for _ in range(199):
        nested = [nested]
    assert jiter.to_json(nested) == b'[' * 199 + expected + b']' * 199
    with pytest.raises(RecursionError, match='nested more than 200 deep'):
        jiter.to_json([nested])


def test_to_json_recursion():
    nested: Any = 1
    for _ in range(200):
        nested = [nested]
    json_data = jiter.to_json(nested)
    assert json_data == b'[' * 200 + b'1' + b']' * 200
    assert jiter.from_json(json_data) == nested

    with pytest.raises(RecursionError, match='nested more than 200 deep'):
        jiter.to_json({'a': nested})

    circular: list[Any] = []
    circular.append(circular)
    with pytest.raises(RecursionError, match='nested more than 200 deep'):
        jiter.to_json(circular)


class Color(enum.Enum):
    RED = 'red'
    DEPTH = 3
    SHADES = ('light', 'dark')


class Size(enum.IntEnum):
    SMALL = 1


class Nested(enum.Enum):
    COLOR = Color.RED


class NoOffset(tzinfo):
    def utcoffset(self, dt: datetime | None) -> timedelta | None:
        return None


class Midnight(datetime):
    pass


class FarFuture(datetime):
    @property
    def year(self) -> int:  # type: ignore[override]
        return 70_000


class HugeOffset(tzinfo):
    def __init__(self, offset: timedelta):
        self.offset = offset

    def utcoffset(self, dt: datetime | None) -> timedelta | None:
        return self.offset


@pytest.mark.parametrize(
    'value,expected',
    [
        (datetime(2024, 1, 2, 3, 4, 5), b'"2024-01-02T03:04:05"'),  # noqa: DTZ001
        (datetime(2024, 1, 2, 3, 4, 5, 123), b'"2024-01-02T03:04:05.000123"'),  # noqa: DTZ001
        (datetime(2024, 1, 2, 3, 4, 5, tzinfo=UTC), b'"2024-01-02T03:04:05Z"'),
        (
            datetime(2024, 1, 2, 3, 4, 5, 600_000, tzinfo=timezone(timedelta(hours=1))),
            b'"2024-01-02T03:04:05.600000+01:00"',
        ),
        (
            datetime(2024, 1, 2, tzinfo=timezone(-timedelta(hours=5, minutes=30))),
            b'"2024-01-02T00:00:00-05:30"',
        ),
        (
            datetime(2024, 1, 2, tzinfo=timezone(timedelta(minutes=30, seconds=29))),
            b'"2024-01-02T00:00:00+00:30"',
        ),
        # an offset is rounded to a whole second, then its seconds are dropped
        (
            datetime(2024, 1, 2, tzinfo=timezone(timedelta(minutes=59, seconds=59.5))),
            b'"2024-01-02T00:00:00+01:00"',
        ),
        (
            datetime(2024, 1, 2, tzinfo=timezone(timedelta(seconds=0.4))),
            b'"2024-01-02T00:00:00Z"',
        ),
        (
            datetime(2024, 1, 2, tzinfo=timezone(-timedelta(seconds=0.5))),
            b'"2024-01-02T00:00:00-00:00"',
        ),
        (
            datetime(2024, 1, 2, tzinfo=timezone(-timedelta(minutes=1, seconds=30))),
            b'"2024-01-02T00:00:00-00:01"',
        ),
        (datetime(2024, 1, 2, tzinfo=NoOffset()), b'"2024-01-02T00:00:00"'),
        (datetime(1, 1, 1), b'"0001-01-01T00:00:00"'),  # noqa: DTZ001
        (Midnight(2024, 1, 2), b'"2024-01-02T00:00:00"'),
        # a subclass can give a year that `datetime` does not hold
        (FarFuture(2024, 1, 2), b'"70000-01-02T00:00:00"'),
        (date(2024, 12, 31), b'"2024-12-31"'),
        (date(1, 2, 3), b'"0001-02-03"'),
        (time(23, 59), b'"23:59:00"'),
        (time(1, 2, 3, 4), b'"01:02:03.000004"'),
        (time(1, 2, 3, tzinfo=UTC), b'"01:02:03Z"'),
        (time(1, 2, 3, tzinfo=timezone(-timedelta(hours=8))), b'"01:02:03-08:00"'),
        # `time` does not check the offset its time zone gives, so it can be any `timedelta`
        # a time zone that is not `timezone.utc` is asked for its offset
        (time(1, tzinfo=HugeOffset(timedelta(0))), b'"01:00:00Z"'),
        (
            datetime(2024, 1, 2, tzinfo=HugeOffset(timedelta(0))),
            b'"2024-01-02T00:00:00Z"',
        ),
        (time(1, tzinfo=HugeOffset(timedelta.max)), b'"01:00:00+596523:14"'),
        (time(1, tzinfo=HugeOffset(timedelta.min)), b'"01:00:00-596523:14"'),
        (
            time(1, tzinfo=HugeOffset(timedelta(days=2, seconds=59.5))),
            b'"01:00:00+48:01"',
        ),
        (uuid.UUID(int=5), b'"00000000-0000-0000-0000-000000000005"'),
        (
            uuid.UUID('12345678-9ABC-def0-1234-56789abcdef0'),
            b'"12345678-9abc-def0-1234-56789abcdef0"',
        ),
        (Color.RED, b'"red"'),
        (Color.DEPTH, b'3'),
        (Color.SHADES, b'["light","dark"]'),
        (Size.SMALL, b'1'),
        (Nested.COLOR, b'"red"'),
        ([Color.RED, date(2024, 1, 2)], b'["red","2024-01-02"]'),
    ],
)
def test_to_json_other_types(value: Any, expected: bytes):
    assert jiter.to_json(value) == expected


def test_to_json_other_types_as_keys():
    value = {
        date(2020, 1, 1): 1,
        datetime(2020, 1, 1, tzinfo=UTC): 2,
        time(1): 3,
        uuid.UUID(int=1): 4,
        Color.RED: 5,
        Color.DEPTH: 6,
        Size.SMALL: 7,
        Nested.COLOR: 8,
    }
    assert jiter.to_json(value) == (
        b'{"2020-01-01":1,"2020-01-01T00:00:00Z":2,"01:00:00":3,'
        b'"00000000-0000-0000-0000-000000000001":4,"red":5,"3":6,"1":7,"red":8}'
    )
    with pytest.raises(TypeError, match='^keys must be .* or Enum, not tuple$'):
        jiter.to_json({Color.SHADES: 1})


def test_to_json_enum_key_depth():
    def chain(length: int) -> Any:
        member: Any = 'a'
        for _ in range(length):
            member = enum.Enum('Link', {'A': member}).A  # type: ignore[attr-defined]
        return member

    assert jiter.to_json({chain(200): 1}) == b'{"a":1}'
    with pytest.raises(
        RecursionError,
        match='^a dict key is more than 200 enum members or `fallback` results deep$',
    ):
        jiter.to_json({chain(201): 1})


@dataclass
class Point:
    x: int
    y: float
    count: ClassVar[int] = 0
    scale: InitVar[int] = 1
    tags: list[str] = field(default_factory=list)


@dataclass
class Line:
    start: Point
    end: Point
    color: Color = Color.RED


@dataclass
class Rows(list):  # type: ignore[type-arg]
    name: str = 'rows'


def test_to_json_dataclass():
    assert jiter.to_json(Point(1, 2.5, tags=['a'])) == b'{"x":1,"y":2.5,"tags":["a"]}'
    line = Line(Point(0, 0.5), Point(1, 1.5))
    assert jiter.to_json(line) == (
        b'{"start":{"x":0,"y":0.5,"tags":[]},"end":{"x":1,"y":1.5,"tags":[]},"color":"red"}'
    )
    assert jiter.to_json([Point(1, 2.5)], indent=2) == (
        b'[\n  {\n    "x": 1,\n    "y": 2.5,\n    "tags": []\n  }\n]'
    )
    # fields come before the type a dataclass inherits from
    rows = Rows()
    rows.append(1)
    assert jiter.to_json(rows) == b'{"name":"rows"}'


class Doubled:
    """A descriptor that keeps what it is given in the instance's `__dict__` under its own name."""

    def __set_name__(self, owner: type, name: str):
        self.name = name

    def __get__(self, instance: Any, owner: type) -> Any:
        return self if instance is None else instance.__dict__[self.name] * 2

    def __set__(self, instance: Any, value: int):
        instance.__dict__[self.name] = value


def test_to_json_dataclass_fields_as_getattr_gives_them():
    @dataclass
    class WithDescriptor:
        a: int
        b: int = Doubled()  # type: ignore[assignment]

    value = WithDescriptor(1, 2)
    assert value.__dict__ == {'a': 1, 'b': 2}
    assert jiter.to_json([value, value]) == b'[{"a":1,"b":4},{"a":1,"b":4}]'

    @dataclass
    class WithProperty:
        a: int

        @property
        def b(self) -> int:
            return self.a + 1

    # not a field, and a property that a subclass's field of the same name does not hide
    assert jiter.to_json(WithProperty(1)) == b'{"a":1}'

    @dataclass
    class Upper:
        a: str
        b: str

        def __getattribute__(self, name: str) -> Any:
            found = super().__getattribute__(name)
            return found.upper() if name == 'a' else found

    assert jiter.to_json(Upper('x', 'y')) == b'{"a":"X","b":"y"}'

    @dataclass
    class Shadowed:
        a: int = 1

    # a class attribute that is not a descriptor is hidden by the instance's
    value = Shadowed(2)
    assert jiter.to_json(value) == b'{"a":2}'
    del value.__dict__['a']
    assert jiter.to_json(value) == b'{"a":1}'


def test_to_json_dataclass_class_not_instance():
    with pytest.raises(
        TypeError, match='^Object of type type is not JSON serializable$'
    ):
        jiter.to_json(Point)
    with pytest.raises(
        TypeError, match='^Object of type EnumType is not JSON serializable$'
    ):
        jiter.to_json(Color)


def test_to_json_dataclass_missing_field():
    point = Point(1, 2.5)
    del point.y
    with pytest.raises(AttributeError, match="'Point' object has no attribute 'y'"):
        jiter.to_json(point)


def test_to_json_dataclass_circular():
    @dataclass
    class Node:
        next: Any = None

    node = Node()
    node.next = node
    with pytest.raises(RecursionError, match='nested more than 200 deep'):
        jiter.to_json(node)


def test_to_json_fallback():
    def fallback(value: Any) -> Any:
        if isinstance(value, set):
            return sorted(value)
        elif isinstance(value, bytes):
            return value.decode()
        elif isinstance(value, complex):
            return Point(int(value.real), value.imag)
        raise TypeError(f'cannot serialize {type(value).__name__}')

    assert (
        jiter.to_json({'a': {2, 1}, 'b': b'x'}, fallback=fallback)
        == b'{"a":[1,2],"b":"x"}'
    )
    assert jiter.to_json([1 + 2j], fallback=fallback) == b'[{"x":1,"y":2.0,"tags":[]}]'
    assert jiter.dumps(b'x', fallback=fallback) == b'"x"'
    with pytest.raises(TypeError, match='^cannot serialize object$'):
        jiter.to_json([object()], fallback=fallback)
    # supported types do not reach it
    assert jiter.to_json([1, 'a', Color.RED, date(2024, 1, 2)], fallback=fallback) == (
        b'[1,"a","red","2024-01-02"]'
    )


def test_to_json_fallback_for_keys():
    assert jiter.to_json({b'x': 1}, fallback=lambda value: value.decode()) == b'{"x":1}'
    assert jiter.to_json({b'x': 1}, fallback=lambda value: Color.DEPTH) == b'{"3":1}'
    with pytest.raises(TypeError, match='^keys must be .*, not bytes$'):
        jiter.to_json({b'x': 1})
    with pytest.raises(
        RecursionError,
        match='^a dict key is more than 200 enum members or `fallback` results deep$',
    ):
        jiter.to_json({b'x': 1}, fallback=lambda value: value)


def test_to_json_fallback_never_supported():
    with pytest.raises(RecursionError, match='nested more than 200 deep'):
        jiter.to_json(object(), fallback=lambda value: value)


def test_to_json_fallback_none():
    with pytest.raises(
        TypeError, match='^Object of type set is not JSON serializable$'
    ):
        jiter.to_json({1}, fallback=None)
    with pytest.raises(TypeError, match="'int' object is not callable"):
        jiter.to_json({1}, fallback=1)
