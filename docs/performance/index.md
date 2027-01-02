---
title: Performance
description: "Benchmarks of jiter against orjson, ujson and json in Python, and against serde_json in Rust, for reading and writing JSON."
---

# Performance

jiter is compared with orjson, ujson and the standard library's `json` module in Python, and with
[`serde_json`](https://docs.rs/serde_json) in Rust, for reading JSON and for writing it.
The [tables](#tables) further down have more measurements, but not every task in the charts.

## Python

### Speed

![Time to read and to write JSON in Python, with jiter, orjson, ujson and json](../img/performance-python.svg)

Each task reads or writes one document, with `jiter.from_json` and `jiter.to_json`, `orjson.loads` and
`orjson.dumps`, `ujson.loads` and `ujson.dumps`, and the standard library's `json.loads` and `json.dumps`.
For reading, jiter's time is for the fastest of its three [cache modes](../python/string-cache.md) on that document,
which is named beside it.
The other libraries, and jiter's writing, use their default settings.
jiter's bar is labelled with its time.
Another library's bar is labelled with its time and that time divided by jiter's, so a figure above 1x means jiter is
faster.
They were measured with orjson 3.13.0 and ujson 6.1.0 from PyPI.

### Memory

![Peak memory to read JSON in Python, with jiter, orjson, ujson and json](../img/performance-python-memory.svg)

Each bar is how far the peak resident memory of a new Python process grows while the library reads the document,
which includes the value it returns.
Each figure is the median of five processes.
jiter uses its default `cache_mode='all'`, and the other libraries their default settings.
The documents are every case of `bench.py` of at least 500 kB.
Reading a smaller one changes a process's resident memory by too little to measure this way.

## Rust

### Speed

![Time to read and to write JSON in Rust, with jiter and serde_json](../img/performance-rust.svg)

Reading is `JsonValue::parse` against `serde_json::from_slice` into a `serde_json::Value`.
Writing serializes the same values, of types which derive `Serialize`, with `jiter::serde` and with `serde_json`:
with `to_vec` into a new `Vec` for the three documents, and with `write_to_vec` and its `serde_json` equivalent into
a reused `Vec` for the `micro_*` tasks.
The label after a `serde_json` bar is its time and that time divided by jiter's.

### Memory

![Peak memory to read JSON in Rust, with jiter and serde_json](../img/performance-rust-memory.svg)

Each bar is the most memory held at once by the global allocator while `JsonValue::parse` or `serde_json::from_slice`
into a `serde_json::Value` reads the document, which includes the value it returns.
For this chart `serde_json` is built with its default features.
With `arbitrary_precision`, which jiter's own tests and the speed chart above use, a `serde_json::Value` keeps every
number as a `String`.

The figures were measured in December 2026 on an idle Apple M3 Max.
The Rust figures are for jiter 0.19.0 built with Rust 1.100.
The Python figures are for jiter 0.20.1 built locally with profile-guided optimization, trained on the test suite,
the benchmarks, the json-cases corpus and every type `to_json` writes, on CPython 3.15.2 with the GIL, not the
free-threaded build.
The 0.20.1 wheels on PyPI were built with a training that covers less of that.
Times depend on the machine, so compare the columns of a row with each other and not with times measured elsewhere.
The memory figures are for jiter 0.21.0, with the same versions of CPython, orjson and ujson.

## Tables

### The three documents

This table compares jiter with `serde_json` in Rust, and with the standard library's `json` module in Python, on
the three documents of
[nativejson-benchmark](https://github.com/miloyip/nativejson-benchmark): `twitter` is mostly strings, many of them
not ASCII, `citm_catalog` is mostly integers and object keys, and `canada` is nearly all floats.

| document                       | read: `jiter` | read: other | faster | write: `jiter` | write: other | faster |
| ------------------------------ | ------------: | ----------: | -----: | -------------: | -----------: | -----: |
| **Rust, against `serde_json`** |               |             |        |                |              |        |
| twitter                        |       422.5µs |      1.43ms |   3.4x |         82.8µs |      260.8µs |   3.1x |
| citm_catalog                   |        1.39ms |      3.37ms |   2.4x |        143.3µs |      335.6µs |   2.3x |
| canada                         |        3.82ms |     13.86ms |   3.6x |         1.29ms |       1.49ms |   1.2x |
| **Python, against `json`**     |               |             |        |                |              |        |
| twitter                        |       731.3µs |      2.40ms |   3.3x |        195.7µs |      896.6µs |   4.6x |
| citm_catalog                   |        1.74ms |      4.89ms |   2.8x |        446.3µs |       1.90ms |   4.3x |
| canada                         |        4.08ms |     18.13ms |   4.4x |         1.70ms |      31.92ms |  18.8x |

What each column runs:

- **Rust, read**: `JsonValue::parse` against `serde_json::from_slice` into a `serde_json::Value`.
- **Rust, write**: `jiter::serde::to_vec` against `serde_json::to_vec`, for the same structs which derive `Serialize`.
- **Python, read**: `jiter.from_json(data)`, with the fastest `cache_mode` for each document, against
  `json.loads(data)`, where `data` is `bytes`.
- **Python, write**: `jiter.to_json(value)` against `json.dumps(value)`.

### Python, against `json`

Reading, with jiter in each of its cache modes, where the last column is `json` against the fastest of them:

| document     | `cache_mode='all'` | `cache_mode='keys'` | `cache_mode='none'` |  `json` | `json`/`jiter` |
| ------------ | -----------------: | ------------------: | ------------------: | ------: | -------------: |
| twitter      |            731.3µs |             756.9µs |             971.0µs |  2.40ms |           3.3x |
| citm_catalog |             1.74ms |              1.74ms |              2.06ms |  4.89ms |           2.8x |
| canada       |             4.13ms |              4.08ms |              4.10ms | 18.13ms |           4.4x |

`'all'` is the default, and `True` and `False` are other names for `'all'` and `'none'`.

Writing:

| document     | `jiter` |  `json` | `json`, compact | `json`/`jiter` |
| ------------ | ------: | ------: | --------------: | -------------: |
| twitter      | 195.7µs | 896.6µs |          1.33ms |           4.6x |
| citm_catalog | 446.3µs |  1.90ms |          2.27ms |           4.3x |
| canada       |  1.70ms | 31.92ms |         31.91ms |          18.8x |

`json.dumps(value)` returns a `str`, with a space after each `,` and `:` and with non-ASCII characters escaped.
The compact column is `json.dumps(value, ensure_ascii=False, separators=(',', ':')).encode()`, which gives the same
bytes as `to_json`.
The last column is against plain `json.dumps(value)`.

### Rust, reading

Each row is one document, parsed three ways:

- **`jiter` iter** reads the document with [`Jiter`](../rust/iterator.md), one value at a time, building nothing.
- **`jiter` value** parses it into a [`JsonValue`](../rust/json-value.md), with a
  [`JsonValueScratch`](../rust/json-value.md#parsing-many-documents) which keeps its allocations between parses.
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
| x100                    |         11ns |          12ns |          35ns |            2.9x |
| sentence                |        108ns |         115ns |         282ns |            2.5x |
| unicode                 |        140ns |         151ns |         295ns |            2.0x |
| unicode_dense           |        152ns |         160ns |         182ns |            1.1x |
| string_array            |        506ns |         774ns |         2.8µs |            3.6x |
| pass2                   |        264ns |         626ns |         537ns |            0.9x |
| json_cases_strings      |            - |       14.55ms |       57.80ms |            4.0x |
| json_cases_escapes      |            - |        1.23ms |        2.51ms |            2.0x |
| json_cases_non-ascii    |            - |        1.13ms |        2.35ms |            2.1x |
| **numbers**             |              |               |               |                 |
| short_numbers           |            - |        10.7µs |        32.7µs |            3.1x |
| floats_array            |       15.3µs |        19.5µs |       105.1µs |            5.4x |
| doubles_array           |       13.1µs |        17.5µs |       102.5µs |            5.8x |
| short_floats            |        9.8µs |        13.1µs |        40.9µs |            3.1x |
| long_significand_floats |       12.3µs |        14.3µs |        87.6µs |            6.1x |
| bigints_array           |       10.8µs |        12.5µs |        63.8µs |            5.1x |
| massive_ints_array      |       68.1µs |        73.0µs |       274.4µs |            3.8x |
| big                     |       3.10ms |        4.00ms |       18.42ms |            4.6x |
| json_cases_numbers      |            - |        7.20ms |       44.66ms |            6.2x |
| json_cases_ints         |            - |        7.01ms |       43.19ms |            6.2x |
| json_cases_floats       |            - |        2.58ms |       14.87ms |            5.8x |
| **constants**           |              |               |               |                 |
| true_array              |        207ns |         457ns |         1.1µs |            2.4x |
| true_object             |        1.9µs |         1.2µs |         5.5µs |            4.5x |
| json_cases_constants    |            - |        20.0µs |        53.2µs |            2.7x |
| **documents**           |              |               |               |                 |
| twitter                 |            - |       424.9µs |        1.43ms |            3.4x |
| citm_catalog            |            - |        1.38ms |        3.37ms |            2.4x |
| canada                  |            - |        3.84ms |       13.86ms |            3.6x |
| pass1                   |            - |         1.8µs |         5.2µs |            2.8x |
| medium_response         |            - |         1.9µs |         6.5µs |            3.4x |
| json_cases_all          |            - |       22.03ms |       86.26ms |            3.9x |
| json_cases_arrays       |            - |        9.49ms |       42.46ms |            4.5x |
| json_cases_objects      |            - |       12.70ms |       51.90ms |            4.1x |
| json_cases_deep         |            - |        4.62ms |       12.05ms |            2.6x |
| json_cases_whitespace   |            - |        6.21ms |       16.33ms |            2.6x |
| json_cases_error        |            - |        2.02ms |       10.05ms |            5.0x |

The `serde` column builds a `serde_json::Value`, which is slower than deserializing into a struct with
`serde_json::from_slice`, so it says nothing about [`jiter::serde`](../rust/serde.md) against `serde_json` for typed
data.

### Rust, writing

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
| struct           |  82.8µs |      260.8µs |                 3.1x |
| struct, indented | 116.2µs |      417.9µs |                 3.6x |
| value            |  94.1µs |      288.3µs |                 3.1x |
| value, indented  | 119.7µs |      437.4µs |                 3.7x |
| **citm_catalog** |         |              |                      |
| struct           | 143.3µs |      335.6µs |                 2.3x |
| struct, indented | 279.0µs |      905.4µs |                 3.2x |
| value            | 232.4µs |      418.8µs |                 1.8x |
| value, indented  | 316.3µs |       1.03ms |                 3.3x |
| **canada**       |         |              |                      |
| struct           |  1.29ms |       1.49ms |                 1.2x |
| struct, indented |  1.83ms |       4.51ms |                 2.5x |
| value            |  1.36ms |       2.05ms |                 1.5x |
| value, indented  |  1.93ms |       4.82ms |                 2.5x |

The Rust benchmarks also run on every commit with [CodSpeed](https://codspeed.io/pydantic/jiter), which records how
jiter's own times change.

## Why it is fast

- Strings are scanned and integers decoded sixteen bytes at a time, with NEON on aarch64 and SSE2 on x86-64.
  Other targets use scalar code.
- Strings of 16 bytes or more which are not ASCII are checked with [simdjson](https://github.com/simdjson/simdjson), on the
  processors that the [`simdjson` feature](../rust/index.md) supports. The Python package turns it on.
- The parser never allocates.
  `Jiter` returns a `&str` which borrows from the input, unless the string has an escape sequence to decode.
- A `JsonValue` is built with explicit stacks and no recursion, and can
  [reuse its allocations](../rust/json-value.md#parsing-many-documents) from one document to the next.
- The writer copies a string into the output sixteen bytes at a time, and stops only at a character which needs an
  escape.
- A float which is a whole number, or which has at most eight digits after the point and is between 10^-5 and 10^7
  in size, is written without the general shortest-digits algorithm.
  Other floats are written with that algorithm.
- In Python, `dict`, `list` and `str` objects are built directly from the input with no tree in between, and short
  strings come from [a cache](../python/string-cache.md).

## Running the benchmarks

From a checkout of [the repository](https://github.com/pydantic/jiter), each of these is a separate run:

```bash
git submodule update --init                      # simdjson, needed once, and compiled with a C++17 compiler
JITER_BENCH_SEED=0 python3 crates/jiter/benches/generate_big.py   # writes big.json, needed once
cargo bench -p jiter -F python,serde             # everything
cargo bench -p jiter -F serde --bench serialize  # the serializer, against serde_json
cargo bench -p jiter --bench json_cases          # the corpus, needs a built checkout of json-cases
make python-bench                                # the Python package's parsing against json and orjson
```

`make python-bench` builds the checkout without profile-guided optimization.
The Python figures on this page are for a build with it, the way the release wheels are built, in an environment of
a CPython which is not free-threaded.
The training runs the json-cases corpus too when `JSON_CASES` points at a built checkout of it:

```bash
uv venv --python 3.15+gil bench-env
(cd crates/jiter-python && uvx maturin build --release --pgo --out ../../dist --interpreter ../../bench-env/bin/python)
uv pip install --python bench-env dist/*.whl orjson ujson
bench-env/bin/python crates/jiter-python/bench.py --mode both jiter jiter-cache jiter-keys json json-compact orjson ujson
```

`--mode` is `loads`, `dumps` or `both`, and the names after it are the packages to run.
`--mode memory` measures the memory reading takes instead, and the Rust memory figures come from a crate of their
own, outside the workspace:

```bash
bench-env/bin/python crates/jiter-python/bench.py --mode memory jiter-cache orjson ujson json
python3 crates/jiter/benches/prepare_documents.py   # writes twitter.json and the others, which cargo bench does itself
cargo run --release --manifest-path crates/memory/Cargo.toml
```

The corpus benchmark registers nothing unless [json-cases](https://github.com/samuelcolvin/json-cases) is cloned
next to the repository and built with `make -C ../json-cases build`, or `JSON_CASES` is set to a built checkout.

[`crates/jiter/benches`](https://github.com/pydantic/jiter/tree/main/crates/jiter/benches) describes what each
benchmark measures.
