#!/usr/bin/env python3
"""Take the mutants that a comment accounts for out of a cargo-mutants run, or out of its result.

`scripts/mutants.py` does both through this module. Run as a script it judges a result again,
for after a comment was added or changed.

Two kinds of mutant are no gap in the tests, and the line one lands on says so in a comment,
which names the mutation and gives the reason:

    // mutants-equivalent: `+ with *` the sum is only a capacity
    let capacity = first + rest;
    // mutants-timeout: `+= with -=`, `+= with *=` the loop never ends
    index += 1;

`mutants-equivalent` is for a survivor that changes nothing a caller could see, which no test can
catch. `mutants-timeout` is for a mutant that hangs the tests, which did notice it.

The comment is at the end of the mutated line or in the comment lines directly above it. Each
text in backticks is looked for in cargo-mutants' description of the mutant, such as
`replace + with * in decode`, and the rest of the comment is the reason, which is required.

Usage: mutants_equivalent.py MUTANTS_OUT

Reads `missed.txt`, `caught.txt` and `timeout.txt` from MUTANTS_OUT, writes the survivors and the
timeouts that no comment accounts for to `unexplained.txt` and `unexplained-timeout.txt` there,
and prints a summary. Paths in those files are relative to the current directory.

In GitHub Actions, where `GITHUB_ACTIONS` is `true`, it also prints a workflow command for each
of those mutants, which GitHub shows as a warning on the line of the pull request's diff.

The exit status is the one cargo-mutants would give without the mutants that are accounted for:
3 if a timeout is left, otherwise 2 if a survivor is left, otherwise 0. A comment or a result
file that cannot be read exits with 1.
"""

from __future__ import annotations

import os
import re
import sys
from dataclasses import dataclass
from functools import cache
from pathlib import Path

EQUIVALENT = 'mutants-equivalent:'
TIMEOUT = 'mutants-timeout:'


def main(argv: list[str]) -> int:
    if len(argv) != 2:
        print(__doc__, file=sys.stderr)
        return 1
    return judge_run(Path(argv[1]), os.environ.get('GITHUB_ACTIONS') == 'true')


def judge_run(out_dir: Path, annotate: bool = False) -> int:
    """Write the mutants of a run that no comment accounts for to `unexplained.txt` and
    `unexplained-timeout.txt`, and print a summary.

    Args:
        out_dir: the `mutants.out` directory of the run.
        annotate: whether to print a GitHub Actions warning for each of those mutants.

    Returns:
        The exit status the run has without the mutants that are accounted for.
    """
    try:
        missed = read_mutants(out_dir / 'missed.txt')
        caught = read_mutants(out_dir / 'caught.txt')
        timeouts = read_mutants(out_dir / 'timeout.txt')
        survivors = judge(missed, EQUIVALENT)
        hangs = judge(timeouts, TIMEOUT)
        stale = [
            mutant
            for mutant in caught
            if (names := named(mutant, EQUIVALENT))
            and not any(
                names & named(other, EQUIVALENT)
                for other in missed
                if (other.path, other.line) == (mutant.path, mutant.line)
            )
        ]
    except ReadError as e:
        print(f'error: {e}', file=sys.stderr)
        return 1
    (out_dir / 'unexplained.txt').write_text(listing(survivors.unexplained, ''))
    (out_dir / 'unexplained-timeout.txt').write_text(listing(hangs.unexplained, ''))

    if survivors.accounted:
        print(
            f'{count(survivors.accounted, "survivor")} accounted for by a `{EQUIVALENT}` comment'
        )
    if hangs.accounted:
        print(
            f'{count(hangs.accounted, "timeout")} accounted for by a `{TIMEOUT}` comment'
        )
    if stale:
        print(
            f'{count(stale, "mutant")} caught that a `{EQUIVALENT}` comment says cannot be:'
        )
        print(listing(stale), end='')
    if annotate:
        print(annotations(survivors.unexplained, 'Missed mutant'), end='')
        print(annotations(hangs.unexplained, 'Mutant timed out'), end='')
    if survivors.unexplained:
        print(f'{count(survivors.unexplained, "survivor")} not accounted for:')
        print(listing(survivors.unexplained), end='')
    if hangs.unexplained:
        print(f'{count(hangs.unexplained, "timeout")} not accounted for:')
        print(listing(hangs.unexplained), end='')
        return 3
    return 2 if survivors.unexplained else 0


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
class Judged:
    accounted: list[Mutant]
    """Mutants that a comment names."""
    unexplained: list[Mutant]
    """Mutants that no comment names."""


class ReadError(Exception):
    """A comment or a line of a result file that cannot be read."""


def judge(mutants: list[Mutant], marker: str) -> Judged:
    """Sort mutants by whether a comment accounts for them.

    Args:
        mutants: the mutants of one result file.
        marker: the kind of comment that accounts for a mutant of that file.
    """
    judged = Judged([], [])
    for mutant in mutants:
        (judged.accounted if named(mutant, marker) else judged.unexplained).append(
            mutant
        )
    return judged


def exclusions(sources: list[str]) -> list[str]:
    """A regex for each mutation that a comment names, matching cargo-mutants' name for the mutant.

    Args:
        sources: Rust files, and directories to look for them in.
    """
    paths: list[Path] = []
    for source in map(Path, sources):
        if not source.exists():
            raise ReadError(f'{source}: no such file or directory')
        paths += sorted(source.rglob('*.rs')) if source.is_dir() else [source]
    regexes = []
    for path in map(Path.as_posix, paths):
        for line, text in enumerate(source_lines(path), 1):
            # a mutant is never on a line that is only a comment
            if text.lstrip().startswith('//'):
                continue
            for marker in (EQUIVALENT, TIMEOUT):
                regexes += [
                    f'^{regex_escape(path)}:{line}:\\d+: .*{regex_escape(name)}'
                    for name in names_at(path, line, marker)
                ]
    return regexes


def regex_escape(text: str) -> str:
    """Escape the characters that the regex syntax of Rust, which cargo-mutants uses, gives a
    meaning to."""
    return re.sub(r'[\\.+*?()|\[\]{}^$]', r'\\\g<0>', text)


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


def named(mutant: Mutant, marker: str) -> set[str]:
    """The names in the comments of one kind on a mutant's line that its description contains."""
    return {
        name
        for name in names_at(mutant.path, mutant.line, marker)
        if name in mutant.description
    }


@cache
def names_at(path: str, line: int, marker: str) -> tuple[str, ...]:
    """The mutations that comments of one kind name on a line of a source file.

    Args:
        path: the source file.
        line: the line a mutant is on, counted from 1.
        marker: the kind of comment.
    """
    lines = source_lines(path)
    if line > len(lines):
        return ()
    first = line
    while first > 1 and lines[first - 2].lstrip().startswith('//'):
        first -= 1
    # each comment runs from its marker to the next one of either kind, so that a reason can take
    # several lines
    names: list[str] = []
    start, kind, comment = first, '', ''
    for number in range(first, line + 1):
        text = lines[number - 1]
        found = re.search(rf'// ({EQUIVALENT}|{TIMEOUT})(.*)', text)
        if found:
            names += marker_names(path, start, kind, comment, marker)
            start, kind, comment = number, found[1], found[2]
        elif kind and number < line:
            comment += text.lstrip().removeprefix('//')
    return (*names, *marker_names(path, start, kind, comment, marker))


@cache
def source_lines(path: str) -> list[str]:
    try:
        return Path(path).read_text().splitlines()
    except FileNotFoundError:
        return []


def marker_names(
    path: str, line: int, kind: str, comment: str, marker: str
) -> list[str]:
    """The mutations named by one comment, if it is of the kind wanted.

    Args:
        path: the source file, for the error.
        line: the line the comment starts on, for the error.
        kind: the marker the comment starts with, or nothing where there is no comment.
        comment: its text after the marker.
        marker: the kind of comment wanted.
    """
    if not kind:
        return []
    names = re.findall(r'`([^`]+)`', comment)
    if not names:
        raise ReadError(
            f'{path}:{line}: the `{kind}` comment names no mutation in backticks'
        )
    if not re.sub(r'`[^`]+`', '', comment).strip(' ,.:;'):
        raise ReadError(f'{path}:{line}: the `{kind}` comment gives no reason')
    return names if kind == marker else []


def listing(mutants: list[Mutant], indent: str = '  ') -> str:
    return ''.join(f'{indent}{mutant}\n' for mutant in mutants)


def annotations(mutants: list[Mutant], title: str) -> str:
    """A GitHub Actions workflow command for each mutant, which puts a warning on its line.

    Args:
        mutants: the mutants to warn about.
        title: the heading of each warning.
    """
    return ''.join(
        f'::warning file={escape_property(mutant.path)},line={mutant.line},'
        f'col={mutant.column},title={escape_property(title)}'
        f'::{escape_data(mutant.description)}\n'
        for mutant in mutants
    )


def escape_data(text: str) -> str:
    """Escape the message of a workflow command."""
    return text.replace('%', '%25').replace('\r', '%0D').replace('\n', '%0A')


def escape_property(text: str) -> str:
    """Escape a property of a workflow command, which `:` and `,` would end."""
    return escape_data(text).replace(':', '%3A').replace(',', '%2C')


def count(items: list[Mutant], noun: str) -> str:
    return f'{len(items)} {noun}{"" if len(items) == 1 else "s"}'


if __name__ == '__main__':
    sys.exit(main(sys.argv))
