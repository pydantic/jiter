---
title: Performance
description: "Benchmarks of jiter against serde_json for parsing and for writing JSON, how they are measured and how to run them."
---

# Performance

jiter's Rust benchmarks parse a set of documents with jiter and with [`serde_json`](https://docs.rs/serde_json), and
report the time for each.
A second set [writes JSON](#writing-json-in-rust) with both.
They run on every commit with [CodSpeed](https://codspeed.io/pydantic/jiter), which records how jiter's own times
change.

## Parsing in Rust

Each row is one document, parsed three ways:

- **`jiter` iter** reads the document with [`Jiter`](../rust/iterator.md), one value at a time, building nothing.
- **`jiter` value** parses it into a [`JsonValue`](../rust/json-value.md).
- **`serde` value** parses it into a `serde_json::Value`.

The last column is the `serde` value time divided by the `jiter` value time, so a figure above 1 means jiter is
faster.
A `-` means the benchmark has no `Jiter` version.

The `json_cases_*` rows parse every document of the [json-cases](https://github.com/samuelcolvin/json-cases) corpus
which has that tag, about 3,400 documents in all, most of them small and over half of them malformed.
The other rows are each one well formed document of a single shape.

| benchmark               | `jiter` iter | `jiter` value | `serde` value | `serde`/`jiter` |
| ----------------------- | -----------: | ------------: | ------------: | --------------: |
| **strings**             |              |               |               |                 |
| x100                    |          8ns |           9ns |          40ns |            4.4x |
| sentence                |        232ns |         124ns |         293ns |            2.4x |
| unicode                 |        268ns |         159ns |         308ns |            1.9x |
| unicode_dense           |        152ns |         152ns |         177ns |            1.2x |
| string_array            |        466ns |         751ns |         3.0µs |            4.0x |
| pass2                   |        304ns |         785ns |         576ns |            0.7x |
| json_cases_strings      |            - |       14.92ms |       58.85ms |            3.9x |
| json_cases_escapes      |            - |        1.62ms |        2.44ms |            1.5x |
| json_cases_non-ascii    |            - |       715.5µs |       995.3µs |            1.4x |
| **numbers**             |              |               |               |                 |
| short_numbers           |            - |        10.9µs |        37.6µs |            3.4x |
| floats_array            |       15.2µs |        19.2µs |       117.2µs |            6.1x |
| doubles_array           |       13.2µs |        17.6µs |       110.9µs |            6.3x |
| short_floats            |        9.7µs |        12.6µs |        46.6µs |            3.7x |
| long_significand_floats |       12.1µs |        13.9µs |        94.7µs |            6.8x |
| bigints_array           |       12.2µs |        12.5µs |        69.3µs |            5.6x |
| massive_ints_array      |       73.2µs |        77.9µs |       284.9µs |            3.7x |
| big                     |       2.93ms |        3.96ms |       20.32ms |            5.1x |
| json_cases_numbers      |            - |        7.81ms |       50.42ms |            6.5x |
| json_cases_ints         |            - |        7.82ms |       50.27ms |            6.4x |
| json_cases_floats       |            - |        3.04ms |       17.68ms |            5.8x |
| **constants**           |              |               |               |                 |
| true_array              |        194ns |         477ns |         1.1µs |            2.3x |
| true_object             |        2.4µs |         1.4µs |         6.0µs |            4.2x |
| json_cases_constants    |            - |        25.6µs |        66.3µs |            2.6x |
| **documents**           |              |               |               |                 |
| pass1                   |            - |         1.8µs |         5.3µs |            3.0x |
| medium_response         |            - |         2.2µs |         6.8µs |            3.1x |
| json_cases_all          |            - |       22.15ms |       90.38ms |            4.1x |
| json_cases_arrays       |            - |       10.78ms |       45.96ms |            4.3x |
| json_cases_objects      |            - |       12.98ms |       53.66ms |            4.1x |
| json_cases_deep         |            - |        4.63ms |       12.83ms |            2.8x |
| json_cases_whitespace   |            - |        6.24ms |       16.58ms |            2.7x |
| json_cases_error        |            - |        2.38ms |       11.87ms |            5.0x |

The figures were measured for the 0.17.0 release.
Times depend on the machine, so compare the columns of a row with each other and not with times measured elsewhere.

The `serde` column builds a `serde_json::Value`, which is slower than deserializing into a struct with
`serde_json::from_slice`, so it says nothing about [`jiter::serde`](../rust/serde.md) against `serde_json` for typed
data.

## Writing JSON in Rust

Each row writes one of the three documents of
[nativejson-benchmark](https://github.com/miloyip/nativejson-benchmark) into a new `Vec<u8>`, with jiter and with
`serde_json`:

- **struct** rows serialize typed structs which derive `Serialize`, with
  [`jiter::serde::to_vec`](../rust/serde.md#serializing) and `serde_json::to_vec`.
- **value** rows write a parsed [`JsonValue`](../rust/json-value.md#writing-a-value-back), with `JsonValue::to_json`
  and with `serde_json` serializing the same `JsonValue`.
- **indented** rows write the JSON indented by two spaces, with `to_vec_pretty` and `to_json_pretty`.

Each benchmark checks first that the two give the same bytes.
`twitter` is mostly strings, many of them not ASCII, `citm_catalog` is mostly integers and object keys, and `canada`
is nearly all floats.

| benchmark        | `jiter` | `serde_json` | `serde_json`/`jiter` |
| ---------------- | ------: | -----------: | -------------------: |
| **twitter**      |         |              |                      |
| struct           |  88.8µs |      283.5µs |                 3.2x |
| struct, indented | 121.5µs |      444.5µs |                 3.7x |
| value            |  99.4µs |      311.6µs |                 3.1x |
| value, indented  | 129.4µs |      477.3µs |                 3.7x |
| **citm_catalog** |         |              |                      |
| struct           | 154.7µs |      349.0µs |                 2.3x |
| struct, indented | 286.6µs |      978.7µs |                 3.4x |
| value            | 248.8µs |      438.1µs |                 1.8x |
| value, indented  | 347.8µs |       1.11ms |                 3.2x |
| **canada**       |         |              |                      |
| struct           |  1.38ms |       1.61ms |                 1.2x |
| struct, indented |  1.91ms |       4.70ms |                 2.5x |
| value            |  1.38ms |       1.97ms |                 1.4x |
| value, indented  |  1.99ms |       4.81ms |                 2.4x |

The figures were measured in December 2026 on an Apple M3 Max.

## Why it is fast

- Strings are scanned and integers decoded sixteen bytes at a time, with NEON on aarch64 and SSE2 on x86-64.
  Other targets use scalar code.
- The parser never allocates.
  `Jiter` returns a `&str` which borrows from the input, unless the string has an escape sequence to decode.
- A `JsonValue` is built with explicit stacks and no recursion, and can
  [reuse its allocations](../rust/json-value.md#parsing-many-documents) from one document to the next.
- The writer copies a string into the output sixteen bytes at a time, and stops only at a character which needs an
  escape.
- A float with at most eight digits after the point is written without the general shortest-digits algorithm, which
  is kept for the floats that need it.
- In Python, `dict`, `list` and `str` objects are built directly from the input with no tree in between, and short
  strings come from [a cache](../python/string-cache.md).

## Running the benchmarks

From a checkout of [the repository](https://github.com/pydantic/jiter), each of these is a separate run:

```bash
JITER_BENCH_SEED=0 python3 crates/jiter/benches/generate_big.py   # writes big.json, needed once
cargo bench -p jiter -F python,serde             # everything
cargo bench -p jiter -F serde --bench serialize  # the serializer, against serde_json
cargo bench -p jiter --bench json_cases          # the corpus, needs a built checkout of json-cases
make python-bench                                # the Python package's parsing against json and orjson
uv run --no-sync crates/jiter-python/bench.py --mode dumps   # and its serialization, after `make python-bench`
```

The corpus benchmark registers nothing unless [json-cases](https://github.com/samuelcolvin/json-cases) is cloned
next to the repository and built with `make -C ../json-cases build`, or `JSON_CASES` is set to a built checkout.

[`crates/jiter/benches`](https://github.com/pydantic/jiter/tree/main/crates/jiter/benches) describes what each
benchmark measures.
