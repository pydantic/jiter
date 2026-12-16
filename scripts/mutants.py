#!/usr/bin/env python3
"""Run cargo-mutants over the jiter crate, see the "Mutation testing" section of AGENTS.md.

Usage: scripts/mutants.py [--diff | --python] [cargo-mutants arguments]

  --diff     mutate only the lines this branch changes against MUTANTS_BASE, or only those
             that MUTANTS_COMMITS change
  --python   mutate the code behind the Python package and judge it with pytest, which needs uv

Environment:
  JSON_CASES        the json-cases checkout, ../json-cases by default
  JSON_CASES_SKIP   set to run without the corpus, which leaves the tests that use it out
  MUTANTS_JOBS      mutants tested at once, 4 by default
  MUTANTS_BASE      the ref --diff compares with, origin/main by default
  MUTANTS_COMMITS   a commit or a range such as `HEAD~3..HEAD`, whose changes --diff takes in
                    place of the branch's. The lines are looked for in the working tree, so
                    the range should end at HEAD.
  MUTANTS_ARCH      the architecture being built, that of this machine by default
  MUTANTS_COMMENTS  what to do with a mutant that a comment names: `skip` or `check`

A `mutants-equivalent` comment names a survivor that no test can catch, and a `mutants-timeout`
comment a mutant that hangs the tests, see `scripts/mutants_equivalent.py`.

  skip    does not run the mutants that either kind of comment names. The default with --diff.
  check   runs them. A survivor is then left out of the result where a `mutants-equivalent`
          comment names it, and a timeout where a `mutants-timeout` comment does, and a mutant
          that was caught although a `mutants-equivalent` comment names it is listed. The
          default without --diff.

cargo-mutants' own annotations are switched off, since it would warn about the mutants that a
comment accounts for. In GitHub Actions the mutants that are left get a warning each instead.

The exit status is 3 if a mutant that no comment accounts for timed out, otherwise 2 if one
survived, and those are listed in `unexplained-timeout.txt` and `unexplained.txt`.
"""

from __future__ import annotations

import os
import platform
import subprocess
import sys
from collections.abc import Mapping
from pathlib import Path

import mutants_equivalent

ROOT = Path(__file__).resolve().parent.parent
SIMD = 'crates/jiter/src/simd'
# where the comments that name mutants are looked for
SOURCES = ['crates/jiter/src', 'crates/jiter-python/src']
DIFF = Path('target/mutants.diff')


def main(argv: list[str], env: Mapping[str, str]) -> int:
    os.chdir(ROOT)
    mode, args = split_mode(argv[1:])
    jobs = env.get('MUTANTS_JOBS') or '4'
    child_env = dict(env)
    try:
        comments = comments_mode(env.get('MUTANTS_COMMENTS'), mode)
        if mode == '--python':
            child_env['RUSTFLAGS'] = f'{env.get("RUSTFLAGS", "")} --cfg mutants'
            args = python_arguments(jobs, args)
        else:
            if not env.get('JSON_CASES_SKIP'):
                child_env['JSON_CASES'] = corpus(
                    env.get('JSON_CASES') or '../json-cases'
                )
            arch = env.get('MUTANTS_ARCH') or platform.machine()
            diff = None
            if mode == '--diff':
                diff = DIFF
                revisions = diff_revisions(
                    env.get('MUTANTS_COMMITS'), env.get('MUTANTS_BASE')
                )
                if not write_diff(revisions, diff):
                    print(f'nothing in crates/jiter/src changes in {revisions}')
                    return 0
            args = rust_arguments(jobs, arch, diff, args)
        if comments == 'skip':
            regexes = mutants_equivalent.exclusions(SOURCES)
            args = [arg for regex in regexes for arg in ('-E', regex)] + args
            print(
                f'not running the {len(regexes)} mutations that comments name, '
                'MUTANTS_COMMENTS=check runs them',
                file=sys.stderr,
            )
    except (UsageError, mutants_equivalent.ReadError) as e:
        print(f'error: {e}', file=sys.stderr)
        return 1

    out = output_dir(args, env) / 'mutants.out'
    before = result_stamp(out)
    status = subprocess.run(
        ['cargo', 'mutants', '--annotations=none', *args],
        env=child_env,
        check=False,
    ).returncode
    # 2 is a mutant that survived and 3 one that timed out; anything else is not a result
    if is_listing(args) or status not in (0, 2, 3):
        return status
    if result_stamp(out) in (None, before):
        print('no mutants were run')
        return status
    return mutants_equivalent.judge_run(out, env.get('GITHUB_ACTIONS') == 'true')


class UsageError(Exception):
    """A setting that cannot be used."""


def split_mode(args: list[str]) -> tuple[str, list[str]]:
    """Take `--diff` or `--python` off the front of the arguments.

    Returns:
        The mode, empty for neither, and the rest of the arguments, which are cargo-mutants'.
    """
    if args and args[0] in ('--diff', '--python'):
        return args[0], args[1:]
    return '', args


def comments_mode(setting: str | None, mode: str) -> str:
    """What to do with the mutants that a comment names, `skip` or `check`.

    Args:
        setting: the value of `MUTANTS_COMMENTS`, if it is set.
        mode: `--diff`, `--python` or empty.
    """
    if not setting:
        return 'skip' if mode == '--diff' else 'check'
    if setting not in ('skip', 'check'):
        raise UsageError(
            f'MUTANTS_COMMENTS is `{setting}`, it has to be `skip` or `check`'
        )
    return setting


def python_arguments(jobs: str, args: list[str]) -> list[str]:
    """The arguments of cargo-mutants for the code behind the Python package.

    Each mutant is built into a wheel by `pytest_harness.rs` and tested with pytest, and the unit
    tests and `crates/jiter/tests/python.rs` run as well. The settings in `.cargo/mutants.toml`
    are for the other Rust tests and exclude this code, so they are not read.

    The caller sets `--cfg mutants`, which compiles the `mutant_values` module of `python.rs`.
    That gives cargo-mutants a Python object to return in place of a function's body. The
    `--error` values do the same for the two error types.

    Args:
        jobs: the number of mutants tested at once.
        args: the arguments given to this script.
    """
    return [
        '--no-config',
        *('--minimum-test-timeout', '400'),
        *('-j', jobs),
        *('-p', 'jiter', '-p', 'jiter-python'),
        *('--test-package', 'jiter,jiter-python'),
        *('-f', 'crates/jiter/src/python.rs'),
        *('-f', 'crates/jiter/src/py_*.rs'),
        *('-f', 'crates/jiter-python/src/**'),
        *('--error', '::pyo3::exceptions::PyValueError::new_err("mutated")'),
        *(
            '--error',
            'crate::JsonError::new(crate::JsonErrorType::InternalError("mutated".to_owned()), 0)',
        ),
        *args,
        '--',
        *('--lib', '--test', 'pytest_harness', '--test', 'python'),
        '--',
        '--include-ignored',
    ]


def rust_arguments(
    jobs: str, arch: str, diff: Path | None, args: list[str]
) -> list[str]:
    """The arguments of cargo-mutants for the jiter crate.

    Args:
        jobs: the number of mutants tested at once.
        arch: the architecture being built.
        diff: a diff to keep the mutants to the lines of, if any.
        args: the arguments given to this script.
    """
    in_diff = ['--in-diff', str(diff)] if diff else []
    return ['-p', 'jiter', '-j', jobs, *arch_exclusions(arch), *in_diff, *args]


def arch_exclusions(arch: str) -> list[str]:
    """The arguments that leave out the code that is not compiled for an architecture, none of
    whose mutants could be caught: the vector code for the other one, and the scalar digit
    classifier wherever there is vector code."""
    classifier = ['-E', 'fallback_int.rs.*classify_digit_chunk']
    if arch == 'x86_64':
        return ['-e', f'{SIMD}/aarch64.rs', *classifier]
    if arch in ('arm64', 'aarch64'):
        return ['-e', f'{SIMD}/x86_64.rs', *classifier]
    return ['-e', f'{SIMD}/aarch64.rs', '-e', f'{SIMD}/x86_64.rs']


def corpus(path: str) -> str:
    """The absolute path of the json-cases checkout: mutants are built and tested in a copy of
    the tree, where a relative one would lead somewhere else."""
    if not Path(path, 'cases.json').is_file():
        raise UsageError(
            f'no built json-cases checkout at {path}: '
            'set JSON_CASES, or JSON_CASES_SKIP=1 to run without it'
        )
    return str(Path(path).resolve())


def diff_revisions(commits: str | None, base: str | None) -> str:
    """The revisions to give `git diff` for the changes that `--diff` mutates.

    Args:
        commits: the value of `MUTANTS_COMMITS`, a commit or a range, if it is set.
        base: the value of `MUTANTS_BASE`, if it is set. It is used without `commits`, for
            what the branch changes since it left that ref.
    """
    if not commits:
        return f'{base or "origin/main"}...HEAD'
    if commits.startswith('-'):
        raise UsageError(f'MUTANTS_COMMITS is `{commits}`, which is not a revision')
    # `rev^!` is the commit alone, against its parent
    return commits if '..' in commits else f'{commits}^!'


def write_diff(revisions: str, diff: Path) -> bool:
    """Write what a range of commits changes in the jiter crate.

    Args:
        revisions: the commits, as `git diff` takes them.
        diff: the file to write.

    Returns:
        Whether it changes anything. cargo-mutants makes no `mutants.out` for an empty diff.
    """
    diff.parent.mkdir(parents=True, exist_ok=True)
    command = ['git', 'diff', revisions, '--', 'crates/jiter/src']
    result = subprocess.run(command, capture_output=True, check=False)
    if result.returncode != 0:
        raise UsageError(result.stderr.decode(errors='replace').strip())
    diff.write_bytes(result.stdout)
    return bool(result.stdout.strip())


def is_listing(args: list[str]) -> bool:
    """Whether cargo-mutants is asked to list and not to run, which leaves no result to judge."""
    return any(arg in ('--list', '--list-files') for arg in own_arguments(args))


def output_dir(args: list[str], env: Mapping[str, str]) -> Path:
    """The directory cargo-mutants makes `mutants.out` in."""
    out = env.get('CARGO_MUTANTS_OUTPUT') or '.'
    own = own_arguments(args)
    for previous, arg in zip([''] + own, own):
        if arg.startswith('--output='):
            out = arg.removeprefix('--output=')
        elif previous in ('-o', '--output'):
            out = arg
    return Path(out)


def result_stamp(out: Path) -> int | None:
    """When cargo-mutants last started a result in `out`, the `mutants.out` directory, if it has.

    It writes none when a diff leaves it no mutants, and the result of an earlier run may still
    be there, so a run has a result of its own only if this changes over it.
    """
    try:
        return (out / 'lock.json').stat().st_mtime_ns
    except FileNotFoundError:
        return None


def own_arguments(args: list[str]) -> list[str]:
    """The arguments that are cargo-mutants' own, which those for the test tool follow `--`."""
    return args[: args.index('--')] if '--' in args else args


if __name__ == '__main__':
    sys.exit(main(sys.argv, os.environ))
