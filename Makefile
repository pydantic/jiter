.DEFAULT_GOAL := all
python_sources = crates/jiter/benches/prepare_documents.py crates/jiter/benches/generate_big.py crates/jiter/benches/criterion_table.py crates/jiter-python/bench.py crates/jiter-python/pgo_corpus.py crates/jiter-python/pgo_types.py crates/jiter-python/jiter.pyi crates/jiter-python/tests scripts

.PHONY: .uv
.uv:
	@uv -V || echo 'Please install uv: https://docs.astral.sh/uv/getting-started/installation/'

.PHONY: format
format:
	@cargo fmt --version
	cargo fmt

.PHONY: lint
lint:
	@cargo clippy --version
	cargo clippy -- -D warnings
	# build without any simd arch active
	cargo clippy --target wasm32-wasip1 -p jiter -- -D warnings
	cargo doc

.PHONY: lint-python
lint-python: .uv
	uv run --group linting ruff check $(python_sources)
	uv run --group linting ruff format --check $(python_sources)

.PHONY: format-python
format-python: .uv
	uv run --group linting ruff format $(python_sources)
	uv run --group linting ruff check --fix --fix-only $(python_sources)

# The API pages are left out: the Rust pages are generated, and mdformat would join up the lines of the
# `::: jiter` block in the Python page. `vendor` holds other projects
md_args = --exclude '**/.*/**' --exclude '**/target/**' --exclude 'docs/rust/api/**' --exclude 'docs/python/api.md' --exclude 'crates/jiter/vendor/**' README.md AGENTS.md crates docs

.PHONY: format-md
format-md: .uv
	uv run --group linting mdformat $(md_args)

.PHONY: lint-md
lint-md: .uv
	uv run --group linting mdformat --check $(md_args)

.PHONY: test
test:
	cargo test

# the python feature calls into CPython, which miri cannot run; of the json-cases corpus, only the
# known-vulnerability documents up to 32 KB are run, since miri reads about a kilobyte a second
.PHONY: miri
miri:
	MIRIFLAGS=-Zmiri-disable-isolation cargo +nightly miri nextest run -p jiter --features serde --lib --test main --test serde --test mutants
	MIRIFLAGS=-Zmiri-disable-isolation cargo +nightly miri nextest run -p jiter --test json_cases known_vulnerabilities

.PHONY: python-install
python-install:
	uv sync --all-groups --all-packages

.PHONY: python-dev
python-dev:
	uv run maturin develop --uv -m crates/jiter-python/Cargo.toml

.PHONY: python-test
python-test: python-dev
	uv run pytest crates/jiter-python/tests

.PHONY: test-docs
test-docs: python-dev  ## run the examples in docs/, Python then Rust
	uv run pytest crates/jiter-python/tests/test_docs.py
	cargo test -p jiter --doc -F python,serde

.PHONY: generate-api-docs
generate-api-docs:  ## write what the API reference is built from: docs/rust/api/ and docs/_stubs/ (both gitignored)
	@rustdoc-markdown --toolchain > /dev/null || (echo 'Please install rustdoc-markdown, see "Documentation" in AGENTS.md' && exit 1)
	rustdoc-markdown
	# griffe, which reads the docstrings for the Python page, finds a package but not a lone stub
	mkdir -p docs/_stubs/jiter
	cp crates/jiter-python/jiter.pyi docs/_stubs/jiter/__init__.pyi

.PHONY: docs
docs: generate-api-docs .uv  ## build the docs with mkdocs, to check them
	uv run --group docs mkdocs build --strict

.PHONY: docs-serve
docs-serve: generate-api-docs .uv  ## serve the docs locally with mkdocs
	uv run --group docs mkdocs serve

.PHONY: docs-dev
docs-dev: generate-api-docs  ## preview this checkout in a sibling pydantic/unified-docs checkout (../unified-docs)
	pnpm --dir ../unified-docs docs:dev --library jiter --source $(CURDIR)

.PHONY: python-dev-release
python-dev-release:
	uv run maturin develop --uv -m crates/jiter-python/Cargo.toml --release

.PHONY: python-dev-pgo
python-dev-pgo:
	uv run maturin develop --uv -m crates/jiter-python/Cargo.toml --release --pgo

.PHONY: python-bench
python-bench:
	uv sync --group bench
	$(MAKE) python-dev-release
	uv run --no-sync crates/jiter-python/bench.py

.PHONY: bench
bench:
	python3 crates/jiter/benches/prepare_documents.py
	cargo bench -p jiter -F python,serde

.PHONY: bench-table-display
bench-table-display:
	uv run crates/jiter/benches/criterion_table.py

.PHONY: bench-table
bench-table:
	rm -rf target/criterion
	$(MAKE) bench
	$(MAKE) bench-table-display

.PHONY: fuzz
fuzz:
	cargo +nightly fuzz run --fuzz-dir crates/fuzz compare_to_serde --release

.PHONY: fuzz-skip
fuzz-skip:
	cargo +nightly fuzz run --fuzz-dir crates/fuzz compare_skip --release

.PHONY: fuzz-serialize
fuzz-serialize:
	cargo +nightly fuzz run --fuzz-dir crates/fuzz serialize --release

.PHONY: fuzz-partial
fuzz-partial:
	cargo +nightly fuzz run --fuzz-dir crates/fuzz partial --release

.PHONY: fuzz-python
fuzz-python:
	ASAN_OPTIONS=detect_leaks=0 cargo +nightly fuzz run --fuzz-dir crates/fuzz python --features python --release

.PHONY: mutants
mutants:  ## mutate the whole of the jiter crate, pass extra arguments as ARGS="-f crates/jiter/src/value.rs"
	scripts/mutants.py $(ARGS)

.PHONY: mutants-diff
mutants-diff:  ## mutate only the lines this branch changes against origin/main
	scripts/mutants.py --diff $(ARGS)

.PHONY: mutants-commits
mutants-commits: export MUTANTS_COMMITS = $(or $(COMMITS),HEAD)
mutants-commits:  ## mutate only the lines that commits change, as COMMITS=HEAD~3..HEAD, the last commit by default
	scripts/mutants.py --diff $(ARGS)

.PHONY: mutants-python
mutants-python:  ## mutate the code behind the Python package, judged by pytest
	scripts/mutants.py --python $(ARGS)

.PHONY: test-scripts
test-scripts: .uv  ## test the scripts
	uv run --no-project --with pytest pytest scripts

.PHONY: all
all: format lint test test-python
