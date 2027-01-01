---
description: "Parse incomplete JSON in Python with jiter's partial_mode: read the values received so far from a streamed LLM response or tool call before it finishes."
---

# Partial JSON

`partial_mode` makes [`from_json`](api.md#jiter.from_json) return what it has parsed when the input ends
before the document does.
It is meant for JSON that arrives in pieces, such as the arguments of a tool call or a structured response streamed
from an LLM, where you want to show or act on the values received so far.

## The three modes

| `partial_mode`       | Input that stops early                                     |
| -------------------- | ---------------------------------------------------------- |
| `False` or `'off'`   | Raises `ValueError`. This is the default.                  |
| `True` or `'on'`     | Returns the values that are complete.                      |
| `'trailing-strings'` | As `'on'`, and also returns a last string that is cut off. |

```python
import jiter

json_data = b'{"name": "John", "age": 30, "city": "New Yor'

try:
    jiter.from_json(json_data)
except ValueError as e:
    print(e)
    #> EOF while parsing a string at line 1 column 44

print(jiter.from_json(json_data, partial_mode=True))
#> {'name': 'John', 'age': 30}

print(jiter.from_json(json_data, partial_mode='trailing-strings'))
#> {'name': 'John', 'age': 30, 'city': 'New Yor'}
```

## What is kept

Arrays and objects that were never closed are returned with the items they had.
A value which is cut off is left out, together with its key if it is in an object.
`'trailing-strings'` makes the one exception, for a string.

```python
import jiter

for json_data in (
    b'[1, 2',
    b'[1, 2,',
    b'[1, 2.',
    b'{"a": {"b": [1',
    b'{"a": 1, "b"',
    b'{"a": 1, "b": tr',
    b'{"a": 1, "b": "x\\u00',
):
    print(jiter.from_json(json_data, partial_mode='trailing-strings'))
    #> [1, 2]
    #> [1, 2]
    #> [1]
    #> {'a': {'b': [1]}}
    #> {'a': 1}
    #> {'a': 1}
    #> {'a': 1, 'b': 'x'}
```

Three things to know about those results:

- **A number at the very end is kept.**
  `[1, 2` gives `[1, 2]`, although the next byte could have been another digit.
  A number can only be known to be complete once something follows it, so the last number of a partial result may
  be the first digits of a longer one.
  A number that cannot be complete as it stands, such as `2.`, is dropped.
- **An escape sequence that is cut off is dropped from a trailing string.**
  `"x\u00` gives `'x'`.
- **Only a string value can be partial.**
  A key that is cut off is dropped.

An empty input is still an error, since there is no value to return.

## Invalid JSON is still an error

Partial mode forgives the input ending early.
A document that is wrong before its end raises `ValueError` in every mode:

```python
import jiter

try:
    jiter.from_json(b'[1 2', partial_mode=True)
except ValueError as e:
    print(e)
    #> expected `,` or `]` at line 1 column 4
```

Bytes after the end of the document are the exception: partial mode stops at the end of the first value and does not
look at what follows it.

```python
import jiter

print(jiter.from_json(b'[1, 2] trailing', partial_mode=True))
#> [1, 2]
```

## Parsing a stream

jiter has no state between calls: each call parses the whole input from the start.
To follow a stream, keep the bytes received so far and parse them again after each chunk.

```python
import jiter

chunks = [b'{"title": "Par', b'tial JSON", "tags": ["jso', b'n", "streaming"], "draft": fal', b'se}']

received = b''
for chunk in chunks:
    received += chunk
    print(jiter.from_json(received, partial_mode='trailing-strings'))
    #> {'title': 'Par'}
    #> {'title': 'Partial JSON', 'tags': ['jso']}
    #> {'title': 'Partial JSON', 'tags': ['json', 'streaming']}
    #> {'title': 'Partial JSON', 'tags': ['json', 'streaming'], 'draft': False}
```

Each parse takes time in proportion to the length of the input, so parsing again after every chunk takes time in
proportion to the square of the length of the document over the whole stream.
For the few kilobytes of a typical LLM response that is not a concern.
For a large document, parse after every few chunks and not after every one.

Once the stream has ended, parse a last time with `partial_mode` off, which checks that the document is complete.

A chunk boundary can fall inside a multi-byte UTF-8 character.
The bytes of the incomplete character are left out of a trailing string, like an incomplete escape sequence, so join
the chunks as `bytes`, as above, without decoding each one.
