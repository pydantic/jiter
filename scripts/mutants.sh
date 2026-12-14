#!/usr/bin/env bash
# Run cargo-mutants over the jiter crate, see the "Mutation testing" section of AGENTS.md.
#
# Usage: scripts/mutants.sh [--diff] [cargo-mutants arguments]
#
#   --diff   mutate only the lines this branch changes against MUTANTS_BASE
#
# Environment:
#   JSON_CASES        the json-cases checkout, ../json-cases by default
#   JSON_CASES_SKIP   set to run without the corpus, which leaves the tests that use it out
#   MUTANTS_JOBS      mutants tested at once, 4 by default
#   MUTANTS_BASE      the ref --diff compares with, origin/main by default
#   MUTANTS_ARCH      the architecture being built, `uname -m` by default
set -euo pipefail

cd "$(dirname "$0")/.."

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

exec cargo mutants -p jiter -j "${MUTANTS_JOBS:-4}" "${exclude[@]}" "$@"
