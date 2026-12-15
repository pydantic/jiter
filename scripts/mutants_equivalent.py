#!/usr/bin/env python3
"""Take the survivors that are known to be equivalent out of a cargo-mutants result.

A mutant that changes nothing a caller could see cannot be caught by a test. The line it lands on
says so in a comment, which names the mutation and gives the reason:

    // mutants-equivalent: `+ with *` the sum is only a capacity
    let capacity = first + rest;

The comment is at the end of the mutated line or in the comment lines directly above it. Each
text in backticks is looked for in cargo-mutants' description of the mutant, such as
`replace + with * in decode`, and the rest of the comment is the reason, which is required.

Usage: mutants_equivalent.py MUTANTS_OUT

Reads `missed.txt`, `caught.txt` and `timeout.txt` from MUTANTS_OUT, writes the survivors that no
comment accounts for to `unexplained.txt` there, and prints a summary. Paths in those files are
relative to the current directory.

The exit status is 2 if a survivor is left that no comment accounts for, and otherwise 0. A
mutant that timed out is listed but does not fail the run: it has nearly always made a loop
endless, which the tests did notice. A comment or a result file that cannot be read exits
with 1.
"""

from __future__ import annotations

import re
import sys
from dataclasses import dataclass
from functools import cache
from pathlib import Path

MARKER = 'mutants-equivalent:'


def main(argv: list[str]) -> int:
    if len(argv) != 2:
        print(__doc__, file=sys.stderr)
        return 1
    out_dir = Path(argv[1])
    try:
        result = judge(
            read_mutants(out_dir / 'missed.txt'), read_mutants(out_dir / 'caught.txt')
        )
        timeouts = read_mutants(out_dir / 'timeout.txt')
    except ReadError as e:
        print(f'error: {e}', file=sys.stderr)
        return 1
    (out_dir / 'unexplained.txt').write_text(
        ''.join(f'{m}\n' for m in result.unexplained)
    )

    if result.accounted:
        print(
            f'{count(result.accounted, "survivor")} accounted for by a `{MARKER}` comment'
        )
    if result.stale:
        print(
            f'{count(result.stale, "mutant")} caught that a `{MARKER}` comment says cannot be:'
        )
        print(''.join(f'  {m}\n' for m in result.stale), end='')
    if result.unexplained:
        print(f'{count(result.unexplained, "survivor")} not accounted for:')
        print(''.join(f'  {m}\n' for m in result.unexplained), end='')
    if timeouts:
        print(f'{count(timeouts, "mutant")} timed out, which is taken as caught:')
        print(''.join(f'  {m}\n' for m in timeouts), end='')
    return 2 if result.unexplained else 0


@dataclass(frozen=True)
class Mutant:
    """A line of one of cargo-mutants' result files."""

    path: str
    line: int
    column: int
    description: str

    def __str__(self) -> str:
        return f'{self.path}:{self.line}:{self.column}: {self.description}'


@dataclass
class Result:
    accounted: list[Mutant]
    """Survivors that a comment names."""
    unexplained: list[Mutant]
    """Survivors that no comment names."""
    stale: list[Mutant]
    """Mutants that were caught although a comment names them, and names no survivor on the line."""


class ReadError(Exception):
    """A `mutants-equivalent` comment or a line of a result file that cannot be read."""


def judge(missed: list[Mutant], caught: list[Mutant]) -> Result:
    """Sort the survivors by whether a comment accounts for them.

    Args:
        missed: the mutants no test failed on.
        caught: the mutants a test failed on, which are looked at to find comments that no longer hold.
    """
    result = Result([], [], [])
    matched: set[tuple[str, int, str]] = set()
    for mutant in missed:
        names = [
            name
            for name in names_at(mutant.path, mutant.line)
            if name in mutant.description
        ]
        matched.update((mutant.path, mutant.line, name) for name in names)
        (result.accounted if names else result.unexplained).append(mutant)
    for mutant in caught:
        names = [
            name
            for name in names_at(mutant.path, mutant.line)
            if name in mutant.description
        ]
        if names and not any(
            (mutant.path, mutant.line, name) in matched for name in names
        ):
            result.stale.append(mutant)
    return result


def read_mutants(path: Path) -> list[Mutant]:
    """Read one of cargo-mutants' result files, which it leaves out when the run stops early."""
    if not path.exists():
        return []
    try:
        lines = path.read_text().splitlines()
    except (OSError, UnicodeError) as e:
        raise ReadError(f'{path}: {e}') from e
    mutants = []
    for number, text in enumerate(lines, 1):
        m = re.fullmatch(r'(.+?):(\d+):(\d+): (.*)', text)
        if not m:
            raise ReadError(f'{path}:{number}: not a mutant: {text!r}')
        mutants.append(Mutant(m[1], int(m[2]), int(m[3]), m[4]))
    return mutants


def names_at(path: str, line: int) -> list[str]:
    """The mutations that comments say are equivalent on a line of a source file.

    Args:
        path: the source file.
        line: the line a mutant is on, counted from 1.
    """
    lines = source_lines(path)
    if line > len(lines):
        return []
    first = line
    while first > 1 and lines[first - 2].lstrip().startswith('//'):
        first -= 1
    # each comment runs from its marker to the next one, so that a reason can take several lines
    names = []
    start, comment = first, ''
    for number in range(first, line + 1):
        _, found, after = lines[number - 1].partition(f'// {MARKER}')
        if found:
            names += marker_names(path, start, comment)
            start, comment = number, f'{MARKER}{after}'
        elif comment and number < line:
            comment += lines[number - 1].lstrip().removeprefix('//')
    return names + marker_names(path, start, comment)


@cache
def source_lines(path: str) -> list[str]:
    try:
        return Path(path).read_text().splitlines()
    except FileNotFoundError:
        return []


def marker_names(path: str, line: int, comment: str) -> list[str]:
    """The mutations named by one comment.

    Args:
        path: the source file, for the error.
        line: the line the comment starts on, for the error.
        comment: its text from the marker on, or nothing where there is no comment.
    """
    if not comment:
        return []
    comment = comment.removeprefix(MARKER)
    names = re.findall(r'`([^`]+)`', comment)
    if not names:
        raise ReadError(
            f'{path}:{line}: the `{MARKER}` comment names no mutation in backticks'
        )
    if not re.sub(r'`[^`]+`', '', comment).strip(' ,.:;'):
        raise ReadError(f'{path}:{line}: the `{MARKER}` comment gives no reason')
    return names


def count(items: list[Mutant], noun: str) -> str:
    return f'{len(items)} {noun}{"" if len(items) == 1 else "s"}'


if __name__ == '__main__':
    sys.exit(main(sys.argv))
