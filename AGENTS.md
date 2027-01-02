# AGENTS.md

Guidance for coding agents working in this repository.

## Layout

A Cargo workspace with two members, plus two crates that are deliberately outside it:

- `crates/jiter`: the Rust JSON parser, published to crates.io.
- `crates/jiter-python`: the PyO3 extension module, published to PyPI as `jiter`. It is a thin
  wrapper; the Python parsing code is in `crates/jiter` behind the `python` feature.
- `crates/fuzz`: `cargo-fuzz` targets. It needs nightly and is built on its own, not as part of
  the workspace.
- `crates/memory`: measures the memory `JsonValue::parse` and `serde_json` take to read the
  benchmark documents, for the performance page. It is outside the workspace so that `serde_json`
  has its default features.

Features of `crates/jiter`: `num-bigint` (default, integers beyond `i64`), `serde` (the
`jiter::serde` deserializer and serializer), `python` and `simdjson`. Code has to build with any combination, including none.

## Worktrees

Create git worktrees in `./worktrees/` at the repository root, which is gitignored:

```bash
git fetch origin
git worktree add worktrees/<name> -b <branch> origin/main
git -C worktrees/<name> submodule update --init
```

Because of the submodule, `git worktree remove` needs `--force`.

Don't put them anywhere else, such as `.claude/worktrees/`.

The json-cases corpus is looked for next to the checkout, which from a worktree is the wrong
place, so set `JSON_CASES` to the real one there (see [Tests](#tests)).

## Architecture

Everything is built on `Parser` (`parse.rs`), which walks the input a token at a time: `peek`,
`array_first`/`array_step`, `object_first`/`object_step`, and `consume_*` for scalars. It never
allocates and knows nothing about the values it yields.

Numbers and strings are decoded through two traits, `AbstractNumberDecoder` (`number_decoder.rs`)
and `AbstractStringDecoder` (`string_decoder.rs`). Each has an implementation that produces the
value and a `*Range` one that only finds where it ends, which is what skipping uses.

On top of `Parser` there are four front ends. A change in behaviour usually has to be made in
each, apart from the two paths they share: `Jiter::next_value` builds its value with the
`JsonValue` traversal, and `Jiter::next_skip` and the serde deserializer both skip with
`take_value_skip`.

- `JsonValue` (`value.rs`) builds a tree. `take_value` handles scalars and hands containers to
  `take_value_recursive`, which is iterative with explicit stacks. `take_value_skip` discards a
  value without building it.
- `Jiter` (`jiter.rs`) is the pull iterator: `next_int`, `next_str`, `next_array` and so on.
- `PythonParse` (`python.rs`) builds Python objects directly, with a string cache
  (`py_string_cache.rs`).
- `JiterDeserializer` (`serde.rs`) implements `serde::Deserializer`.

`simd/` holds the vector code for string scanning and integer decoding, one file each for aarch64
and x86-64, with scalar fallbacks for every other target. `simd/mod.rs` picks one with `cfg`.
Only one architecture is compiled on a given machine, so a change there needs testing on both, and
the fallback is only exercised on targets such as wasm.

The `simdjson` feature, which `python` turns on, adds `simd/simdjson.rs`, which calls simdjson's UTF-8 check. It is
reached through `simd::from_utf8`, which is the same with and without the feature, so no other module has a `cfg`
for it.

simdjson itself is a git submodule in `crates/jiter/vendor/simdjson`: run `git submodule update --init` after cloning.
Without it, or without a C++17 compiler, a build with the feature fails on x86-64 and aarch64.

To update simdjson:

1. In `crates/jiter/vendor/simdjson`, a shallow clone, run `git fetch --depth 1 origin tag <tag>`, then
   `git checkout <tag>`.
1. Compare what our files repeat from simdjson: the three helpers in `simdjson.cpp`, the instructions in `simdjson.rs`.
1. Run the tests.

Writing JSON is separate from all of that. `JsonWriter` (`writer.rs`) appends values to a
`Vec<u8>`, `JsonValue::to_json` and the serde `Serializer` in `serde/ser.rs` are built on it, and
its output is meant to be what `serde_json` writes, byte for byte.

Skipping is intentionally looser than parsing: it does not check that strings are valid UTF-8 or
that floats fit in an `f64`.

## Commands

```bash
make format                 # cargo fmt
make lint                   # clippy, a wasm32-wasip1 clippy with no vector code, and cargo doc
make test                   # cargo test, default features only
cargo test -F python        # what CI runs
cargo test -p jiter --all-features --test serde
cargo test -p jiter --test main test_4300_int     # one test by name
cargo check --no-default-features -p jiter        # without num-bigint
make python-dev             # build the extension into the uv environment
make python-test            # python-dev, then pytest
make lint-python format-md  # ruff and mdformat
make test-scripts           # pytest over scripts/
make test-docs              # the examples in docs/, Python then Rust
make docs                   # generate the Rust API reference and build docs/ with mkdocs --strict
```

Clippy runs with the pedantic group denied (see `[lints.clippy]` in `crates/jiter/Cargo.toml`).
The pre-commit hooks run clippy with `-F python --workspace --all-targets`, the build without
`num-bigint`, and `cargo test --test main`.

On an Apple Silicon Mac the x86-64 code can be tested under Rosetta with
`cargo test --target x86_64-apple-darwin`.

## Tests

- `crates/jiter/tests/main.rs` covers `JsonValue` and `Jiter`; `serde.rs` and `python.rs` need
  their features. `mutants.rs` holds tests added to close gaps found by mutation testing.

- `tests/json_cases.rs` runs the [`json-cases`](https://github.com/samuelcolvin/json-cases) corpus
  of about 3,400 documents and compares against `serde_json`. It needs a built checkout:

  ```bash
  git clone https://github.com/samuelcolvin/json-cases ../json-cases
  make -C ../json-cases build
  ```

  `JSON_CASES=/path/to/json-cases` points at a checkout elsewhere. Without the corpus the test
  panics; `JSON_CASES_SKIP=1` skips it. Its `known_vulnerabilities` test, over the documents
  behind published vulnerabilities in other JSON libraries, reads them without the index so that
  `make miri` can run it too, on those up to 32 KB.

- `tests/bounds.rs` checks that time and memory grow in proportion to the input, on documents
  built to make a parser do more work per byte. It replaces the allocator, so it is a binary of its
  own. The timing compares the fastest of several runs on a document and on one 16 times bigger,
  and allows three times linear growth, so a loaded machine should not fail it.

- Several modules have property tests (`proptest`) in `#[cfg(test)]` blocks. They take over ten
  seconds on a loaded machine.

- The Python package is tested with pytest in `crates/jiter-python/tests`. `cargo test` does not
  run it. `test_docs.py` there runs the Python examples in `docs/`, see
  [Documentation](#documentation).

- `scripts/test_mutants.py` tests the scripts that run the mutation testing, with
  `make test-scripts`.

## Documentation

`docs/` is published at <https://pydantic.dev/docs/jiter/> by
[pydantic/unified-docs](https://github.com/pydantic/unified-docs), which reads the navigation from
`mkdocs.yml`. `make docs` builds the same pages locally with mkdocs, as a check on links and
anchors, and `make docs-dev` previews them in a sibling checkout of unified-docs.

- The guides and examples are written by hand. A change to the public API of the crate or of the
  Python package needs the page that describes it changed too.

- The summary table at the top of `docs/performance/index.md` is also under Benchmarks in `README.md`.
  `scripts/performance_chart.py` draws `docs/img/performance-python.svg` from the same Python run as that
  table, and `docs/img/performance-rust.svg` from the same Rust run. Change a chart and the table's rows
  for its language together. The other tables are only on that page: `make bench-table` prints the one of
  parsing times, the ones for writing JSON come from `cargo bench -p jiter -F serde --bench serialize`,
  and the Python ones from
  `crates/jiter-python/bench.py --mode both jiter jiter-cache jiter-keys json json-compact orjson ujson`, run with a
  PGO build (see Running the benchmarks on that page) on a CPython which is not free-threaded. jiter's reading time
  is the fastest of its cache modes on each document.

- The memory charts, `docs/img/performance-python-memory.svg` and `docs/img/performance-rust-memory.svg`, are also
  drawn by `scripts/performance_chart.py`, from `crates/jiter-python/bench.py --mode memory jiter-cache orjson ujson json`
  and from `crates/memory`. That crate is outside the workspace so that `serde_json` has its default features.

- `pip/uv-add jiter` in a `bash` block is shorthand which the site expands into a pair of tabs, one
  with `pip install jiter` and one with `uv add jiter`. mkdocs shows it as written.

- Every Python example is run by `crates/jiter-python/tests/test_docs.py`, which also checks the
  output written after a `print` as `#> ...`. An example marked `test="skip"` is not run. `pytest --update-examples` rewrites those lines.

- Every Rust example is a doctest, included by the `docs` module at the end of `lib.rs`. A page
  with Rust examples has to be listed there, with the feature its examples need.

- `docs/python/api.md` is filled in from the docstrings in `crates/jiter-python/jiter.pyi`.
  `make generate-api-docs` copies the stub to `docs/_stubs/jiter/__init__.pyi`, which is not
  committed, because griffe finds a package but not a stub on its own.

- `docs/rust/api/` is generated from the crate's doc comments by
  [`rustdoc-markdown`](https://github.com/pydantic/rustdoc-markdown) and is not committed.
  `rustdoc-markdown.toml` says which items go on which page, and generation fails for a public
  item that no page lists. To run it:

  ```bash
  # the commit CI uses is `RUSTDOC_MARKDOWN_REV` in .github/workflows/ci.yml
  cargo install --locked --git https://github.com/pydantic/rustdoc-markdown --rev <commit>
  rustup toolchain install "$(rustdoc-markdown --toolchain)" --profile minimal
  make generate-api-docs
  ```

CI builds the docs in the `docs` job. On `main` the `publish-docs` job pushes `mkdocs.yml` and
`docs/`, with the generated pages and the copy of the stub, to the `docs-source` branch, which is what the site
is built from, and asks unified-docs to rebuild.

## Fuzzing

```bash
make fuzz             # compare_to_serde: JsonValue::parse and jiter::serde::from_slice against serde_json
make fuzz-skip        # compare_skip: Jiter::next_skip against JsonValue::parse
make fuzz-serialize   # serialize: JsonWriter and jiter::serde::to_vec against serde_json
make fuzz-partial     # partial: prefixes of a document in partial mode, up to 2048 of them
make fuzz-python      # python: PythonParse in every cache and partial mode against JsonValue::parse
```

`fuzz-python` builds with the fuzz crate's `python` feature and embeds an interpreter, which needs
a Python with a shared library, as `cargo test -F python` does. CPython does not free everything
it allocates, so it runs with `ASAN_OPTIONS=detect_leaks=0`.

All need `cargo install cargo-fuzz` and a nightly toolchain, and run until stopped; add
`-- -max_total_time=300` to the underlying command to bound a run, as CI does. Each target keeps a
list of differences it accepts, such as error kinds that `serde_json` reports differently. When a
change makes the two sides disagree on purpose, narrow that list to the exact case; do not skip
the comparison.

## Benchmarks

```bash
JITER_BENCH_SEED=0 python3 crates/jiter/benches/generate_big.py   # writes big.json, needed once
cargo bench -p jiter -F python,serde             # everything
cargo bench -p jiter -F serde --bench serialize  # the serializer, against serde_json
cargo bench -p jiter -F python -- python_parse_canada
cargo bench -p jiter --bench json_cases          # the corpus, needs JSON_CASES as above
make python-bench                                # the Python package against json and orjson
```

The benchmarks use Criterion through `codspeed-criterion-compat`, and must be run from the
workspace or from `crates/jiter`, since they read their documents by relative path. See
`crates/jiter/benches/README.md` for what each target measures.

CI runs them on CodSpeed and comments on the pull request. Treat its result as the reference and
local numbers as a guide:

- Code layout moves results by several percent between two builds. To compare two versions, build
  each in its own worktree and alternate runs, or put both variants in one binary.
- A CodSpeed regression on a benchmark that does not touch the changed code is usually noise.
  Check it locally before acting on it.
- An error path added inside an `#[inline(always)]` function is copied into every caller. Put it
  in a `#[cold] #[inline(never)]` function.

## Mutation testing

[`cargo-mutants`](https://mutants.rs) changes the source a little at a time and runs the tests
against each change. A mutant that no test fails on is behaviour nothing checks.

```bash
cargo install --locked cargo-mutants cargo-nextest
make mutants-diff                                   # only what this branch changes against origin/main
MUTANTS_BASE=upstream/main make mutants-diff        # or against another ref
make mutants-commits                                # only what the last commit changes
make mutants-commits COMMITS=HEAD~3..HEAD           # or a range of commits, or one by its hash
make mutants ARGS="-f crates/jiter/src/value.rs"    # one file
make mutants ARGS="-F 'in take_value_skip'"         # mutants whose description matches a regex
make mutants                                        # the whole crate, most of an hour
make mutants-python                                 # the code behind the Python package, by pytest
```

Settings are in `.cargo/mutants.toml`. The recipes call `scripts/mutants.py`, which adds the
package, the corpus path and the exclusion of the code not compiled on this architecture; its
header lists the environment variables it reads. Results go to `mutants.out/`, with the survivors
in `missed.txt` and the timeouts in `timeout.txt`. Those of them that no comment accounts for (see
below) are in `unexplained.txt` and `unexplained-timeout.txt`.

Working through the results:

1. Read `unexplained.txt`. For each survivor decide whether it changes behaviour a caller could
   see.
1. If it does, write a test that fails with the mutant, then rerun only those mutants with `-F`
   to confirm they are caught. A test that was not checked this way may not test what it seems to.
1. If it does not, say so in a `mutants-equivalent` comment on the line (see below). Do not write
   a test that pins capacity, speed or an internal detail to kill a mutant.
1. Read `unexplained-timeout.txt` as well. An index that stops advancing loops for ever, and
   that counts as caught: say so in a `mutants-timeout` comment on the line. But a timeout whose
   log in `mutants.out/log/` shows no hung test is a slow test, not a caught mutant.

`make mutants` runs only the Rust tests, so it leaves out the code that pytest tests: `python.rs`,
`py_*.rs` and `crates/jiter-python`. `make mutants-python` covers that code. For each mutant it
runs the unit tests, `crates/jiter/tests/python.rs` and the ignored test
`crates/jiter-python/tests/pytest_harness.rs`, which builds the extension with maturin and runs
pytest, in an environment of its own under `target/`. It needs `uv`, and takes about ten
minutes.

cargo-mutants replaces a function's body with a value of its return type, and has to be able to
write one. Two things are there for that:

- Return types are written `Result<T, JsonError>`, `Result<T, JiterError>` and `Result<T, PyErr>`,
  not `JsonResult<T>`, `JiterResult<T>` and `PyResult<T>`. cargo-mutants only recognises a type
  named `Result`, and an alias gets replacements that do not compile, which leaves the function
  body without a mutant.
- The `mutant_values` module at the end of `python.rs`, compiled only with `--cfg mutants`, gives
  it a Python object to return from a function whose type is a `Bound`.

CI runs `make mutants-diff` on every pull request against its base branch, in the `mutants` job.
The survivors and the timeouts that no comment accounts for are listed in the job's summary, and
`mutants.out/` is uploaded as an artifact. The job fails when there are any. It is not required
to merge.

That job goes over the whole of the pull request's diff each time, so on a large pull request it
takes a long time to report on a new commit. Before pushing, run `make mutants-commits` for the commits
that are not pushed yet, which tests only the mutants on the lines they change:

```bash
make mutants-commits                                  # the last commit
make mutants-commits COMMITS=origin/my-branch..HEAD   # everything not yet pushed to the branch
```

`COMMITS` is one commit or a range, as `git diff` takes it. cargo-mutants looks for the changed
lines in the working tree, so the range has to end at `HEAD`: for a commit whose lines a later
one changed, it stops with "The diff might be out of date with this source tree". Changes that
are not committed are not in the diff, but they are in the tree that is tested.

Limits of what a run shows:

- The vector code for the other architecture and most of the scalar fallback are not compiled, so
  they are not covered. Run again on the other architecture, or on an Apple Silicon Mac with
  `MUTANTS_ARCH=x86_64 scripts/mutants.py -f crates/jiter/src/simd/x86_64.rs --cargo-arg=--target=x86_64-apple-darwin`.
- The scalar fallback is only compiled where there is no vector code. To mutate it, switch the
  vector code off in a scratch copy of the tree, by changing each `target_arch = "aarch64"` and
  `target_arch = "x86_64"` under `crates/jiter/src` to a name that never matches, and run
  `cargo mutants` there.
- cargo-mutants does not mutate an `unsafe fn`. A function that is `unsafe` only because it
  passes on a promise made by its caller is never tested this way, so put the promise in a type
  with an `unsafe` constructor and keep the function safe, as `MaybeAsciiStr` does in
  `py_string_cache.rs`.
- The `simdjson` feature is off, so `simd/simdjson.rs` and the branch of `simd::from_utf8` that calls it are not
  tested this way.
- The `num-bigint` feature is on, so the branches that replace it are not mutated. A run without
  it needs a copy of `.cargo/mutants.toml` with `features = ["serde"]`, passed as
  `--config <file> --no-default-features`. The survivors it adds are not gaps: those in the
  `#[cfg(feature = "num-bigint")]` blocks of `decode_bigint` and `NumberInt::parse` are in code
  that build leaves out, and those in `decode_int_chunk_big` and what it calls are in code it
  compiles but never calls. The `NumberOutOfRange` branches that take the place of big integers
  are compiled and run, and a survivor there would be real.

Both of those, and the Python run, were last done in December 2026 and found nothing the tests
miss apart from two gaps in the Python tests, since closed.

Two kinds of mutant are no gap in the tests, and the line one lands on says so in a comment,
which names the mutation and gives the reason:

```rust
// mutants-equivalent: `- with +`, `- with /` only a capacity
tape.reserve((data.len() - start).min(MAX_TAPE_RESERVE));
// mutants-timeout: `+= with -=` the parser never finishes
index += 1;
```

- `mutants-equivalent` is for a survivor that changes nothing a caller could see, which no test
  can catch.
- `mutants-timeout` is for a mutant that hangs the tests, which did notice it.
- The comment goes at the end of the mutated line or in the comment lines directly above it.
- Each text in backticks is looked for in cargo-mutants' description of the mutant, such as
  `replace - with + in decode_to_tape`. Name the mutation and not just the line, so that another
  mutant that later survives or hangs on the same line is still reported.
- The rest of the comment is the reason, which is required. Keep it to a few words.

`scripts/mutants.py` reads the comments with `scripts/mutants_equivalent.py`, and
`MUTANTS_COMMENTS` says what it does with the mutants they name:

- `skip` leaves them out of the run, so they are not built or tested. That is the default for
  `make mutants-diff`, and so for CI: those mutants are the slowest, since a survivor runs every
  test and a hang runs until the time limit.
- `check` runs them, then leaves them out of `unexplained.txt`, `unexplained-timeout.txt` and the
  exit status. It also lists the mutants that were caught although a `mutants-equivalent` comment
  names them. That happens where a mutant is only equivalent on some targets, as with the vector
  code, and otherwise means the comment should go. It is the default for `make mutants` and
  `make mutants-python`.

Nothing checks a comment under `skip`, so after writing one, run its mutants with
`MUTANTS_COMMENTS=check` to confirm that they survive or hang as it says:

```bash
MUTANTS_COMMENTS=check make mutants-diff
make mutants ARGS="-F 'in take_value_skip'"         # `check` is the default without --diff
```

## Conventions

- Comments say what the code does or why, in terms that stay true. The history of a change and
  the reasoning behind a fix go in the commit message.
- Document parameters in a `# Arguments` list in the doc comment.
- Write a fallible return type as `Result<T, E>` with the error type spelled out. The aliases
  `JsonResult` and `JiterResult` are public and kept for callers, but are not used in this
  repository, and no new alias for a `Result` should be added (see
  [Mutation testing](#mutation-testing)).
- A change in behaviour is checked against `serde_json` in the test where an equivalent exists.
- Markdown is formatted with `mdformat` (`make format-md`), which covers this file, the README,
  `docs` apart from the API pages, and everything under `crates` but `vendor`.
