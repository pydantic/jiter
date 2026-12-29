---
description: "Choose how jiter reads JSON floats in Python: as float, as Decimal to keep every digit, or as LosslessFloat, which holds the original bytes until you convert."
---

# Floats

A JSON number with a fraction or an exponent is a `float` by default, which is a 64-bit binary float: it holds about
17 significant digits, and cannot hold most decimal fractions exactly.
`float_mode` gives two other ways to read them.
It has no effect on integers, which are always `int`.

| `float_mode`       | A float in the JSON becomes                         |
| ------------------ | --------------------------------------------------- |
| `'float'`          | `float`. This is the default.                       |
| `'decimal'`        | `decimal.Decimal`                                   |
| `'lossless-float'` | [`jiter.LosslessFloat`](api.md#jiter.LosslessFloat) |

## `Decimal`

`float_mode='decimal'` builds a `Decimal` from the digits in the JSON, so nothing is rounded and trailing zeros are
kept:

```python
from decimal import Decimal

import jiter

json_data = b'{"price": 19.90, "rate": 0.1234567890123456789, "quantity": 3}'

print(jiter.from_json(json_data))
#> {'price': 19.9, 'rate': 0.12345678901234568, 'quantity': 3}

data = jiter.from_json(json_data, float_mode='decimal')
print(data)
#> {'price': Decimal('19.90'), 'rate': Decimal('0.1234567890123456789'), 'quantity': 3}
assert data['price'] * 3 == Decimal('59.70')
```

It also keeps numbers too large for a `float`:

```python
import jiter

print(jiter.from_json(b'1e400'))
#> inf
print(jiter.from_json(b'1e400', float_mode='decimal'))
#> 1E+400
```

Building a `Decimal` is slower than building a `float`.

## `LosslessFloat`

`float_mode='lossless-float'` does not convert the number at all.
Each float becomes a `LosslessFloat`, which holds the bytes of the number as they were in the JSON.
You choose what to convert it to, and when:

```python
import jiter

data = jiter.from_json(b'{"value": 1.10, "count": 2}', float_mode='lossless-float')
value = data['value']
print(repr(value))
#> LosslessFloat(1.10)
print(float(value))
#> 1.1
print(repr(value.as_decimal()))
#> Decimal('1.10')
print(bytes(value))
#> b'1.10'
print(str(value))
#> 1.10
print(data['count'])
#> 2
```

Use it to pass numbers through unchanged, for example when part of a document is going to be written out again, or
when most of the floats in a large document are never read.

A `LosslessFloat` can also be made from `bytes`.
The constructor checks that they are a number `from_json` would accept, which includes `NaN`, `Infinity` and
`-Infinity`:

```python
import jiter

print(repr(jiter.LosslessFloat(b'2.50')))
#> LosslessFloat(2.50)

try:
    jiter.LosslessFloat(b'1.5 metres')
except ValueError as e:
    print(e)
    #> trailing characters at line 1 column 5
```
