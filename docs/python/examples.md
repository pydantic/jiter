---
description: "Complete Python programs that use jiter: show an LLM response as it streams, add up money without rounding, and read and write JSON lines files."
---

# Examples

Each example is a complete program.

## Show an LLM response while it streams

A model asked for structured output sends a JSON document a few tokens at a time.
Parsing what has arrived with `partial_mode='trailing-strings'` gives a `dict` to display after every chunk, with the
text of the field being written growing as it comes in.

```python
import jiter


def stream():
    """Stands in for the chunks of a streamed response."""
    yield b'{"answer": "The capital of Fr'
    yield b'ance is Paris.", "confid'
    yield b'ence": 0.97, "sources": ["atlas'
    yield b'", "encyclopedia"]}'


received = b''
for chunk in stream():
    received += chunk
    partial = jiter.from_json(received, partial_mode='trailing-strings')
    print(partial.get('answer'), '|', partial.get('sources', []))
    #> The capital of Fr | []
    #> The capital of France is Paris. | []
    #> The capital of France is Paris. | ['atlas']
    #> The capital of France is Paris. | ['atlas', 'encyclopedia']

# the stream has ended, so the document has to be complete
result = jiter.from_json(received)
print(result['confidence'])
#> 0.97
```

Read fields with `.get`, since a key is missing until its value has started to arrive.
See [partial JSON](partial.md) for exactly what a partial result contains.

## Add up money without rounding

Prices in JSON are decimal fractions, which a binary `float` can only approximate.
`float_mode='decimal'` reads them as `Decimal`, so arithmetic on them is exact.

```python
from decimal import Decimal

import jiter

json_data = b"""
{
    "currency": "GBP",
    "lines": [
        {"item": "tea", "price": 0.10, "quantity": 3},
        {"item": "biscuits", "price": 1.15, "quantity": 2}
    ]
}
"""

order = jiter.from_json(json_data)
print(sum(line['price'] * line['quantity'] for line in order['lines']))
#> 2.5999999999999996

order = jiter.from_json(json_data, float_mode='decimal')
total = sum(line['price'] * line['quantity'] for line in order['lines'])
print(total)
#> 2.60
assert total == Decimal('2.60')
```

## Parse a file of JSON lines

A JSON lines file has one document on each line.
Reading the file in binary mode gives `bytes` for each line, which is what `from_json` takes, and the
[string cache](string-cache.md) means the keys, which are the same on every line, are created once.

```python
import io

import jiter

# stands in for `open('events.jsonl', 'rb')`
file = io.BytesIO(
    b'{"event": "login", "user": "alice", "ms": 12}\n'
    b'{"event": "search", "user": "bob", "ms": 250}\n'
    b'\n'
    b'{"event": "login", "user": "carol", "ms": 9}\n'
)

logins = []
for line in file:
    if line.isspace():
        continue
    event = jiter.from_json(line)
    if event['event'] == 'login':
        logins.append(event['user'])

print(logins)
#> ['alice', 'carol']
```

## Reject a config file with a repeated key

A key written twice in a config file is nearly always a mistake, and most parsers keep one value and say nothing.
`catch_duplicate_keys=True` reports it, with its position.

```python
import jiter

config = b"""{
    "timeout": 30,
    "retries": 3,
    "timeout": 60
}"""

try:
    jiter.from_json(config, catch_duplicate_keys=True)
except ValueError as e:
    print(f'invalid config: {e}')
    #> invalid config: Detected duplicate key "timeout" at line 4 column 15
```

## Write a file of JSON lines

`to_json` returns `bytes` with no line break inside them, so each record is one write to a file opened in binary
mode, followed by a newline.
Dataclasses, dates and UUIDs are written without a `fallback`.

```python
import io
from dataclasses import dataclass
from datetime import date
from uuid import UUID

import jiter


@dataclass
class Event:
    id: UUID
    on: date
    user: str


events = [
    Event(UUID(int=1), date(2026, 1, 5), 'alice'),
    Event(UUID(int=2), date(2026, 1, 6), 'bob'),
]

# stands in for `open('events.jsonl', 'wb')`
file = io.BytesIO()
for event in events:
    file.write(jiter.to_json(event))
    file.write(b'\n')

print(file.getvalue().decode())
"""
{"id":"00000000-0000-0000-0000-000000000001","on":"2026-01-05","user":"alice"}
{"id":"00000000-0000-0000-0000-000000000002","on":"2026-01-06","user":"bob"}
"""
```

## Serialize your own types

`fallback` is called for each value `to_json` has no rule for, and returns something it can write.
One function can handle every such type in an application.

```python
from ipaddress import IPv4Address
from pathlib import PurePosixPath

import jiter


def fallback(value: object) -> object:
    if isinstance(value, (set, frozenset)):
        return sorted(value)
    if isinstance(value, (IPv4Address, PurePosixPath)):
        return str(value)
    raise TypeError(f'cannot serialize {type(value).__name__}')


server = {
    'address': IPv4Address('10.0.0.7'),
    'root': PurePosixPath('/srv/www'),
    'roles': {'web', 'cache'},
}
print(jiter.to_json(server, fallback=fallback, indent=2).decode())
"""
{
  "address": "10.0.0.7",
  "root": "/srv/www",
  "roles": [
    "cache",
    "web"
  ]
}
"""
```

## Change one number and keep the rest exact

Reading with `float_mode='lossless-float'` keeps each float as the bytes it was written with, and `to_json` writes
those bytes back.
A document can be edited without any number in it being rounded.

```python
import jiter

json_data = b'{"rate":0.1000000000000000000001,"limit":10,"note":"unchanged"}'

data = jiter.from_json(json_data, float_mode='lossless-float')
data['limit'] = 20

print(jiter.to_json(data))
#> b'{"rate":0.1000000000000000000001,"limit":20,"note":"unchanged"}'
```

## Parse an HTTP response body

HTTP clients give the body of a response as `bytes`, so it can go to `from_json` without being decoded to `str`
first.
With [HTTPX2](https://pydantic.dev/docs/httpx2/get-started/) that is `response.content`:

```python {test="skip"}
import httpx2
import jiter

response = httpx2.get('https://pypi.org/pypi/jiter/json')
response.raise_for_status()
package = jiter.from_json(response.content)
print(package['info']['summary'])
```
