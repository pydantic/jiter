.DEFAULT_GOAL := all
python_sources = crates/jiter/benches/prepare_documents.py crates/jiter/benches/generate_big.py crates/jiter/benches/criterion_table.py crates/jiter-python/bench.py crates/jiter-python/jiter.pyi crates/jiter-python/tests/test_jiter.py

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
	cargo bench -p jiter -F python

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

# the corpus has to be an absolute path, mutants are built and tested in a copy of the tree
JSON_CASES ?= $(abspath ../json-cases)
MUTANTS_JOBS ?= 4
MUTANTS_BASE ?= origin/main
# code that is not compiled for this architecture, so none of its mutants can be caught: the vector
# code for the other one, and the scalar digit classifier wherever there is vector code at all
mutants_arch = $(shell uname -m)
mutants_scalar = -E 'fallback_int.rs.*classify_digit_chunk'
ifeq ($(mutants_arch),x86_64)
MUTANTS_EXCLUDE ?= -e crates/jiter/src/simd/aarch64.rs $(mutants_scalar)
else ifneq ($(filter arm64 aarch64,$(mutants_arch)),)
MUTANTS_EXCLUDE ?= -e crates/jiter/src/simd/x86_64.rs $(mutants_scalar)
else
MUTANTS_EXCLUDE ?= -e crates/jiter/src/simd/aarch64.rs -e crates/jiter/src/simd/x86_64.rs
endif
mutants = JSON_CASES=$(JSON_CASES) cargo mutants -p jiter -j $(MUTANTS_JOBS) $(MUTANTS_EXCLUDE)

.PHONY: mutants
mutants:  ## mutate the whole of the jiter crate, pass extra arguments as ARGS="-f crates/jiter/src/value.rs"
	$(mutants) $(ARGS)

.PHONY: mutants-diff
mutants-diff:  ## mutate only the lines this branch changes against MUTANTS_BASE, origin/main by default
	mkdir -p target
	git diff $(MUTANTS_BASE)...HEAD -- crates/jiter/src > target/mutants.diff
	$(mutants) --in-diff target/mutants.diff $(ARGS)

.PHONY: all
all: format lint test test-python
