.DEFAULT_GOAL := all
python_sources = crates/jiter/benches/prepare_documents.py crates/jiter/benches/generate_big.py crates/jiter/benches/criterion_table.py crates/jiter-python/bench.py crates/jiter-python/jiter.pyi crates/jiter-python/tests/test_jiter.py scripts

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

.PHONY: format-md
format-md: .uv
	uv run --group linting mdformat --exclude '**/.*/**' --exclude '**/target/**' README.md AGENTS.md crates

.PHONY: lint-md
lint-md: .uv
	uv run --group linting mdformat --check --exclude '**/.*/**' --exclude '**/target/**' README.md AGENTS.md crates

.PHONY: test
test:
	cargo test

# the python feature calls into CPython, which miri cannot run
.PHONY: miri
miri:
	MIRIFLAGS=-Zmiri-disable-isolation cargo +nightly miri nextest run -p jiter --features serde --lib --test main --test serde --test mutants

.PHONY: python-install
python-install:
	uv sync --all-groups --all-packages

.PHONY: python-dev
python-dev:
	uv run maturin develop --uv -m crates/jiter-python/Cargo.toml

.PHONY: python-test
python-test: python-dev
	uv run pytest crates/jiter-python/tests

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
