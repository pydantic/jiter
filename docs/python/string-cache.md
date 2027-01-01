---
description: "How jiter's string cache speeds up parsing JSON in Python by reusing repeated strings, what it stores, and how to limit it to keys or turn it off."
---

# The String Cache

Creating a Python `str` is one of the slower steps of parsing JSON into Python objects, and JSON repeats strings a lot:
every object in an array of records has the same keys.
jiter keeps the `str` objects it has made in a cache, and returns the same object when it meets the same string again,
in the same document or in a later call.

```python
import jiter

jiter.cache_clear()
first = jiter.from_json(b'["hello"]')
second = jiter.from_json(b'["hello"]')
assert first[0] is second[0]
```

## `cache_mode`

| `cache_mode`        | What is cached                              |
| ------------------- | ------------------------------------------- |
| `True` or `'all'`   | Object keys and string values. The default. |
| `'keys'`            | Object keys only.                           |
| `False` or `'none'` | Nothing.                                    |

`'keys'` suits documents whose keys repeat but whose values are mostly different from each other, such as records of
names or ids.
Looking up a value that is not in the cache costs a hash of the string on top of creating it.

```python
import jiter

json_data = b'{"user": "alice"}'
first = jiter.from_json(json_data, cache_mode='keys')
second = jiter.from_json(json_data, cache_mode='keys')
assert next(iter(first)) is next(iter(second))
assert first['user'] is not second['user']
```

## What goes in the cache

Only strings of 2 to 63 bytes of UTF-8 are cached.
Longer strings are less likely to repeat and cost more to hash, and a string of one byte is quicker to create than to
look up.

The cache has 16,384 slots and never grows.
A string is looked for in five slots, starting from the one its hash selects.
If all five hold other strings, the new string replaces the first of them.

## Memory

The cache keeps its strings alive between calls, so a process that has parsed many different short strings holds up to
16,384 of them.
The table of slots itself takes about a quarter of a megabyte, allocated the first time a string is cached.

`cache_usage` returns how many strings are cached, and `cache_clear` empties the cache:

```python
import jiter

jiter.cache_clear()
print(jiter.cache_usage())
#> 0

jiter.from_json(b'{"name": "alice", "role": "admin"}')
print(jiter.cache_usage())
#> 4

jiter.cache_clear()
print(jiter.cache_usage())
#> 0
```

## Threads

A parse takes a cache for itself when it first needs one and returns it when it ends, so two parses never share a
cache while they run.
With the GIL, parses do not overlap and there is one cache.
With free-threaded Python, parses running at the same time each have their own, and do not wait for each other.
Up to eight caches are kept between parses, and any more are freed when their parse ends.

`cache_usage` and `cache_clear` act on the caches that no parse is using at that moment.
