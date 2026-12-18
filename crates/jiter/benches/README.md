# Benchmarks

Before running benchmarks, make sure to generate `big.json`:

```shell
python3 ./crates/jiter/benches/generate_big.py
```

Set `JITER_BENCH_SEED` to reproduce the generated data. If it is unset, each invocation generates a new dataset.

To run benchmarks, run:

```shell
cargo bench -p jiter
```

## The json-cases corpus

`json_cases.rs` is a second benchmark target that parses the whole
[`json-cases`](https://github.com/samuelcolvin/json-cases) corpus — ~3400 documents, most of them
small and over half of them malformed — one iteration per pass over the lot. It complements the
benchmarks in `main.rs`, each of which is one large well formed document of a single shape: this is
the only one that measures the error paths, and the only one whose per-document overhead shows up.

The corpus is a separate checkout, so the benchmark registers nothing at all when it isn't there:

```shell
git clone https://github.com/samuelcolvin/json-cases ../json-cases
make -C ../json-cases build              # writes cases/ and cases.json
cargo bench -p jiter --bench json_cases  # or JSON_CASES=/path/to/json-cases cargo bench ...
```

It reports the corpus as a whole (`json_cases_all_*`) and then one benchmark per tag from
`cases.json` — `json_cases_strings_*`, `json_cases_escapes_*`, `json_cases_ints_*`,
`json_cases_deep_*`, `json_cases_error_*` and so on — which is what says roughly where a change
landed: the string scanner, number decoding, the recursion, the whitespace loop or the failure
path. A tag is only set when that class holds a quarter of the document's bytes (a tenth of its
string bytes for `escapes` and `non-ascii`), so the sets are the documents a parser would really
spend that time on; documents carry several tags, so the sets overlap and add up to more than the
corpus.

Every benchmark is paired with serde_json for local comparison, but those halves are compiled out
under `cfg(codspeed)`: CodSpeed tracks jiter's own history, and serde_json is pinned in
`Cargo.lock`, so timing it there costs instrumentation time for a line that doesn't move.

`cases/` is generated, so the numbers are only comparable between runs over the same revision of the
corpus — regenerating it with a different `json-cases` changes the workload itself. CI therefore
pins the corpus (`JSON_CASES_REF` in `.github/workflows/ci.yml`) for the CodSpeed run; bumping that
pin moves every `json_cases_*` number at once, independently of anything jiter did.

## Serialization

`serialize.rs` is a third benchmark target, for writing JSON rather than parsing it:

```shell
cargo bench -p jiter -F serde --bench serialize
```

Every benchmark is named `ser_<payload>_<implementation>`, or `ser_<payload>_string_<implementation>` where the JSON is returned as a `String`, and the payloads come in two groups.

The first is the three [nativejson-benchmark](https://github.com/miloyip/nativejson-benchmark) documents in `data/`, the same ones [json-benchmark](https://github.com/serde-rs/json-benchmark), sonic-rs and simd-json report serialization numbers for. Each is serialized twice into a new `Vec`: from the typed structs in `payloads.rs` (`ser_twitter_struct_*`), and from a parsed `JsonValue` (`ser_twitter_value_*`). `twitter` is mostly strings, a good share of them non-ASCII, `citm_catalog` is mostly object keys and small integers, and `canada` is almost nothing but floats. The structs are also serialized to a `String` with `jiter::serde::to_string`, which CodSpeed measures for `twitter` alone, the document with text that is not ASCII.

The second is `ser_micro_*`, synthetic payloads that each stress one part of a serializer, so that a change in a document benchmark can be traced to its cause:

| payloads                     | what they isolate                                                                                                                   |
| ---------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| `micro_ints_*`               | integer formatting: one or two digits, `u32`, 19 and 20 digits, lengths that can't be predicted, and signs                          |
| `micro_scalars_ints`         | a writer made and finished for every value, where the others make one for the whole payload                                         |
| `micro_floats_*`             | float formatting: integral values, two decimals, six decimals, full precision, the whole exponent range, and `f32`                  |
| `micro_strings_*`            | string escaping: short, medium, 8 kB and 100 kB ASCII, prose with line breaks, one escape per string, mostly escapes, and non-ASCII |
| `micro_bools`, `micro_nulls` | the cost of an array element with next to nothing in it                                                                             |
| `micro_nested_arrays`        | opening and closing containers, many of them empty                                                                                  |
| `micro_struct_*`             | derived structs, where field names are known at compile time                                                                        |
| `micro_map_*`                | maps with string and integer keys, which are only known at run time                                                                 |
| `micro_enums`                | the four kinds of enum variant                                                                                                      |

The micro payloads are written into a buffer that keeps its capacity between iterations, so that allocation doesn't hide the part under test. `micro_strings_huge` is the exception: eight strings of 100 kB written into a new `Vec`, where making the buffer longer is the part under test. They are generated from a fixed seed and are the same on every run.

Each payload is serialized by jiter (`*_jiter`) and by serde_json (`*_serde`), and the benchmark checks first that the two give the same bytes. For the typed payloads that is `jiter::serde::to_vec` against `serde_json::to_vec`, the same `Serialize` implementations driving both. For the `*_value_*` benchmarks it is `JsonValue::to_json` against serde_json serializing the same `JsonValue`: a `serde_json::Value` would not be a fair baseline, because this crate's dev-dependency turns on `arbitrary_precision`, under which it holds its numbers as text and never has to format them.

The documents and eight of the micro payloads are also written as JSON indented by two spaces, in benchmarks named `ser_<payload>_pretty_<implementation>`. For the documents that is `jiter::serde::to_vec_pretty` against `serde_json::to_vec_pretty`, and `JsonValue::to_json_pretty` against serde_json's pretty serializer. The micro payloads are written into a reused buffer as above, by `jiter::serde::write_to_vec_pretty` and `serde_json::to_writer_pretty`.

The serde_json halves are left out of CodSpeed, as for the parsing benchmarks. So are the micro payloads that take the same path through the serializer as another one, which `serialize.rs` passes to `bench_reuse_local`. Of the indented benchmarks, CodSpeed measures the twitter and citm_catalog documents and three micro payloads, `micro_ints_small`, `micro_nested_arrays` and `micro_struct_records`, which between them write a line break after a value, the indentation of nested containers and the space after a key. The rest, canada and the payloads passed to `bench_reuse_pretty_local`, write their indentation the same way. CodSpeed's memory job does not build the serialization benchmarks. In CI the serialization benchmarks have a job of their own, `bench-serialize`, which runs at the same time as the job for the parsing benchmarks.

## Deserialization

`deserialize.rs` reads twitter.json through `jiter::serde::from_slice`, and locally through `serde_json::from_slice` as a baseline:

```shell
cargo bench -p jiter -F serde --bench deserialize
```

`de_twitter_struct_*` reads it into the typed model in `payloads.rs`, which has a field for every member.
`de_twitter_partial_*` reads it into a struct with only each status's `id` and `text`, so the deserializer skips every other member with `deserialize_ignored_any`, which is the same skip as `Jiter::next_skip`.
Most of what it skips is nested objects: each status's `user`, `entities` and `metadata`, and the document's `search_metadata`.
CI runs these in the `bench-serialize` job, with the serialization benchmarks.
