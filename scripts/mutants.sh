#!/usr/bin/env bash
# Run cargo-mutants over the jiter crate, see the "Mutation testing" section of AGENTS.md.
#
# Usage: scripts/mutants.sh [--diff | --python] [cargo-mutants arguments]
#
#   --diff     mutate only the lines this branch changes against MUTANTS_BASE
#   --python   mutate the code behind the Python package and judge it with pytest, which needs uv
#
# Environment:
#   JSON_CASES        the json-cases checkout, ../json-cases by default
#   JSON_CASES_SKIP   set to run without the corpus, which leaves the tests that use it out
#   MUTANTS_JOBS      mutants tested at once, 4 by default
#   MUTANTS_BASE      the ref --diff compares with, origin/main by default
#   MUTANTS_ARCH      the architecture being built, `uname -m` by default
#   MUTANTS_COMMENTS  what to do with a mutant that a comment names: `skip` or `check`
#
# A `mutants-equivalent` comment names a survivor that no test can catch, and a `mutants-timeout`
# comment a mutant that hangs the tests, see `scripts/mutants_equivalent.py`.
#
#   skip    does not run the mutants that either kind of comment names. The default with --diff.
#   check   runs them. A survivor is then left out of the result where a `mutants-equivalent`
#           comment names it, and a timeout where a `mutants-timeout` comment does, and a mutant
#           that was caught although a `mutants-equivalent` comment names it is listed. The
#           default without --diff.
#
# The exit status is 3 if a mutant that no comment accounts for timed out, otherwise 2 if one
# survived, and those are listed in `unexplained-timeout.txt` and `unexplained.txt`.
set -euo pipefail

cd "$(dirname "$0")/.."

jobs=${MUTANTS_JOBS:-4}

comments=${MUTANTS_COMMENTS:-}
if [ -z "$comments" ]; then
  if [ "${1:-}" = --diff ]; then comments=skip; else comments=check; fi
fi

# Run cargo-mutants with the arguments given, then judge its survivors.
run() {
  local status=0 out=${CARGO_MUTANTS_OUTPUT:-.} previous='' arg regex
  case "$comments" in
    skip)
      mkdir -p target
      python3 scripts/mutants_equivalent.py --exclude crates/jiter/src crates/jiter-python/src \
        > target/mutants-exclude.txt
      while IFS= read -r regex; do
        set -- -E "$regex" "$@"
      done < target/mutants-exclude.txt
      regex=$(grep -c '' target/mutants-exclude.txt || true)
      echo "not running the $regex mutations that comments name, MUTANTS_COMMENTS=check runs them" >&2
      ;;
    check) ;;
    *)
      echo "MUTANTS_COMMENTS is \`$comments\`, it has to be \`skip\` or \`check\`" >&2
      exit 1
      ;;
  esac
  for arg in "$@"; do
    case "$arg" in
      --list | --list-files) exec cargo mutants "$@" ;;
      --output=*) out=${arg#--output=} ;;
      --) break ;;
    esac
    case "$previous" in -o | --output) out=$arg ;; esac
    previous=$arg
  done
  cargo mutants "$@" || status=$?
  # 2 is a mutant that survived and 3 one that timed out; anything else is not a result
  case "$status" in
    0 | 2 | 3) exec python3 scripts/mutants_equivalent.py "$out/mutants.out" ;;
    *) exit "$status" ;;
  esac
}

# Each mutant is built into a wheel by `pytest_harness.rs` and tested with pytest, and the unit
# tests and `crates/jiter/tests/python.rs` run as well. The settings in `.cargo/mutants.toml` are
# for the other Rust tests and exclude this code, so they are not read.
#
# `--cfg mutants` compiles the `mutant_values` module of `python.rs`, which gives cargo-mutants a
# Python object to return in place of a function's body. The `--error` values do the same for the
# two error types.
if [ "${1:-}" = --python ]; then
  shift
  export RUSTFLAGS="${RUSTFLAGS:-} --cfg mutants"
  run --no-config --minimum-test-timeout 400 -j "$jobs" \
    -p jiter -p jiter-python --test-package jiter,jiter-python \
    -f crates/jiter/src/python.rs -f 'crates/jiter/src/py_*.rs' -f 'crates/jiter-python/src/**' \
    --error '::pyo3::exceptions::PyValueError::new_err("mutated")' \
    --error 'crate::JsonError::new(crate::JsonErrorType::InternalError("mutated".to_owned()), 0)' \
    "$@" -- --lib --test pytest_harness --test python -- --include-ignored
fi

# mutants are built and tested in a copy of the tree, so the corpus has to be an absolute path
if [ -z "${JSON_CASES_SKIP:-}" ]; then
  corpus=${JSON_CASES:-../json-cases}
  if [ ! -f "$corpus/cases.json" ]; then
    echo "no built json-cases checkout at $corpus: set JSON_CASES, or JSON_CASES_SKIP=1 to run without it" >&2
    exit 1
  fi
  JSON_CASES=$(cd "$corpus" && pwd)
  export JSON_CASES
fi

# Code that is not compiled for this architecture, none of whose mutants could be caught: the
# vector code for the other one, and the scalar digit classifier wherever there is vector code.
simd=crates/jiter/src/simd
case "${MUTANTS_ARCH:-$(uname -m)}" in
  x86_64) exclude=(-e "$simd/aarch64.rs" -E 'fallback_int.rs.*classify_digit_chunk') ;;
  arm64 | aarch64) exclude=(-e "$simd/x86_64.rs" -E 'fallback_int.rs.*classify_digit_chunk') ;;
  *) exclude=(-e "$simd/aarch64.rs" -e "$simd/x86_64.rs") ;;
esac

if [ "${1:-}" = --diff ]; then
  shift
  mkdir -p target
  git diff "${MUTANTS_BASE:-origin/main}...HEAD" -- crates/jiter/src > target/mutants.diff
  exclude+=(--in-diff target/mutants.diff)
fi

run -p jiter -j "$jobs" "${exclude[@]}" "$@"
