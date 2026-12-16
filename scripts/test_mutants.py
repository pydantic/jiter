"""Tests of `mutants.py` and `mutants_equivalent.py`, run with `make test-scripts`."""

from __future__ import annotations

import os
import re
from pathlib import Path

import mutants
import mutants_equivalent
import pytest

SOURCE = """\
fn decode(data: &[u8]) -> usize {
    // mutants-equivalent: `- with +`, `- with /` only a capacity
    let capacity = data.len() - 1;
    let mut index = 0;
    while index < capacity {
        index += 1; // mutants-timeout: `+= with -=` the loop never ends
    }
    // mutants-equivalent: `with 0` nothing reads it, a reason
    // that takes two lines
    // mutants-timeout: `with (1)` it never returns
    index
}
"""


@pytest.fixture(autouse=True)
def source(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Path:
    """A crate with one source file, as the current directory."""
    mutants_equivalent.names_at.cache_clear()
    mutants_equivalent.source_lines.cache_clear()
    monkeypatch.chdir(tmp_path)
    path = Path('src/decode.rs')
    path.parent.mkdir()
    path.write_text(SOURCE)
    return path


def test_exclusions_match_the_named_mutants_only():
    regexes = mutants_equivalent.exclusions(['src'])
    assert regexes == [
        r'^src/decode\.rs:3:\d+: .*- with \+',
        r'^src/decode\.rs:3:\d+: .*- with /',
        r'^src/decode\.rs:6:\d+: .*\+= with -=',
        r'^src/decode\.rs:11:\d+: .*with 0',
        r'^src/decode\.rs:11:\d+: .*with \(1\)',
    ]
    names = {
        'src/decode.rs:3:31: replace - with + in decode': True,
        'src/decode.rs:3:31: replace - with / in decode': True,
        'src/decode.rs:3:31: replace - with * in decode': False,
        'src/decode.rs:4:9: replace - with + in decode': False,
        'src/decode.rs:6:15: replace += with -= in decode': True,
        'src/decode.rs:6:15: replace += with *= in decode': False,
        'src/decode.rs:11:5: replace decode -> usize with 0': True,
        'src/decode.rs:11:5: replace decode -> usize with 1': False,
        'src/decode_rs:3:31: replace - with + in decode': False,
        'other/src/decode.rs:3:31: replace - with + in decode': False,
    }
    for name, excluded in names.items():
        assert any(re.search(regex, name) for regex in regexes) == excluded, name


def test_exclusions_take_a_file_or_a_directory(source: Path):
    assert mutants_equivalent.exclusions(
        [str(source)]
    ) == mutants_equivalent.exclusions(['src'])
    with pytest.raises(mutants_equivalent.ReadError, match='no such file'):
        mutants_equivalent.exclusions(['missing'])


@pytest.mark.parametrize(
    'comment,error',
    [
        ('// mutants-equivalent: only a capacity', 'names no mutation'),
        ('// mutants-timeout: `+ with -`', 'gives no reason'),
    ],
)
def test_exclusions_reject_a_comment_that_cannot_be_read(
    source: Path, comment: str, error: str
):
    source.write_text(f'{comment}\nlet x = 1 + 2;\n')
    with pytest.raises(mutants_equivalent.ReadError, match=error):
        mutants_equivalent.exclusions(['src'])


def test_judge_run(tmp_path: Path, capsys: pytest.CaptureFixture[str]):
    out = tmp_path / 'mutants.out'
    out.mkdir()
    (out / 'missed.txt').write_text(
        'src/decode.rs:3:31: replace - with + in decode\n'
        'src/decode.rs:3:31: replace - with * in decode\n'
    )
    (out / 'timeout.txt').write_text(
        'src/decode.rs:6:15: replace += with -= in decode\n'
    )
    (out / 'caught.txt').write_text(
        'src/decode.rs:11:5: replace decode -> usize with 0\n'
    )

    assert mutants_equivalent.judge_run(out) == 2
    unexplained = 'src/decode.rs:3:31: replace - with * in decode\n'
    assert (out / 'unexplained.txt').read_text() == unexplained
    assert (out / 'unexplained-timeout.txt').read_text() == ''
    assert capsys.readouterr().out == (
        '1 survivor accounted for by a `mutants-equivalent:` comment\n'
        '1 timeout accounted for by a `mutants-timeout:` comment\n'
        '1 mutant caught that a `mutants-equivalent:` comment says cannot be:\n'
        '  src/decode.rs:11:5: replace decode -> usize with 0\n'
        '1 survivor not accounted for:\n'
        f'  {unexplained}'
    )

    # a mutant that hangs is not accounted for by a `mutants-equivalent` comment
    (out / 'missed.txt').write_text('')
    (out / 'timeout.txt').write_text('src/decode.rs:3:31: replace - with + in decode\n')
    assert mutants_equivalent.judge_run(out) == 3

    # nor one that survives by a `mutants-timeout` comment
    (out / 'missed.txt').write_text(
        'src/decode.rs:6:15: replace += with -= in decode\n'
    )
    (out / 'timeout.txt').write_text('')
    assert mutants_equivalent.judge_run(out) == 2


def test_judge_run_annotates(tmp_path: Path, capsys: pytest.CaptureFixture[str]):
    out = tmp_path / 'mutants.out'
    out.mkdir()
    (out / 'missed.txt').write_text(
        'src/decode.rs:3:31: replace - with + in decode\n'
        "src/decode.rs:3:31: replace - with * in Writer<'a, F>::decode\n"
    )
    (out / 'timeout.txt').write_text(
        'src/decode.rs:6:15: replace += with -= in decode\n'
        'src/decode.rs:6:15: replace += with *= in decode\n'
    )

    assert mutants_equivalent.judge_run(out, annotate=True) == 3
    # only the mutants that no comment accounts for
    warning = '::warning file=src/decode.rs'
    assert [
        line for line in capsys.readouterr().out.splitlines() if line.startswith('::')
    ] == [
        f"{warning},line=3,col=31,title=Missed mutant::replace - with * in Writer<'a, F>::decode",
        f'{warning},line=6,col=15,title=Mutant timed out::replace += with *= in decode',
    ]

    assert mutants_equivalent.judge_run(out) == 3
    assert '::warning' not in capsys.readouterr().out


def test_annotations_escape():
    mutant = mutants_equivalent.Mutant('src/a,b:c.rs', 1, 2, 'replace % with / in f')
    assert mutants_equivalent.annotations([mutant], 'Missed mutant') == (
        '::warning file=src/a%2Cb%3Ac.rs,line=1,col=2,title=Missed mutant'
        '::replace %25 with / in f\n'
    )


def test_comments_mode():
    assert mutants.comments_mode(None, '--diff') == 'skip'
    assert mutants.comments_mode('', '--diff') == 'skip'
    assert mutants.comments_mode(None, '') == 'check'
    assert mutants.comments_mode(None, '--python') == 'check'
    assert mutants.comments_mode('check', '--diff') == 'check'
    assert mutants.comments_mode('skip', '') == 'skip'
    with pytest.raises(mutants.UsageError, match='`skip` or `check`'):
        mutants.comments_mode('no', '')


def test_diff_revisions():
    assert mutants.diff_revisions(None, None) == 'origin/main...HEAD'
    assert mutants.diff_revisions('', 'upstream/main') == 'upstream/main...HEAD'
    assert mutants.diff_revisions('HEAD', 'upstream/main') == 'HEAD^!'
    assert mutants.diff_revisions('abc123', None) == 'abc123^!'
    assert mutants.diff_revisions('HEAD~3..HEAD', None) == 'HEAD~3..HEAD'
    assert mutants.diff_revisions('HEAD~3..', None) == 'HEAD~3..'
    with pytest.raises(mutants.UsageError, match='not a revision'):
        mutants.diff_revisions('--output=x', None)


def test_split_mode():
    assert mutants.split_mode([]) == ('', [])
    assert mutants.split_mode(['--diff', '-F', 'x']) == ('--diff', ['-F', 'x'])
    assert mutants.split_mode(['--python']) == ('--python', [])
    assert mutants.split_mode(['-F', '--diff']) == ('', ['-F', '--diff'])


def test_rust_arguments():
    simd = 'crates/jiter/src/simd'
    classifier = ['-E', 'fallback_int.rs.*classify_digit_chunk']
    assert mutants.rust_arguments('4', 'arm64', None, ['-F', 'x']) == [
        *('-p', 'jiter', '-j', '4'),
        *('-e', f'{simd}/x86_64.rs', *classifier),
        *('-F', 'x'),
    ]
    assert mutants.rust_arguments('2', 'x86_64', Path('target/d.diff'), []) == [
        *('-p', 'jiter', '-j', '2'),
        *('-e', f'{simd}/aarch64.rs', *classifier),
        *('--in-diff', 'target/d.diff'),
    ]
    assert mutants.arch_exclusions('aarch64') == mutants.arch_exclusions('arm64')
    assert mutants.arch_exclusions('wasm32') == [
        *('-e', f'{simd}/aarch64.rs'),
        *('-e', f'{simd}/x86_64.rs'),
    ]


def test_python_arguments_put_those_given_before_the_test_tools():
    args = mutants.python_arguments('3', ['-F', 'x'])
    assert args[:4] == ['--no-config', '--minimum-test-timeout', '400', '-j']
    assert args[args.index('--') - 2 :] == [
        *('-F', 'x'),
        *('--', '--lib', '--test', 'pytest_harness', '--test', 'python'),
        *('--', '--include-ignored'),
    ]


def test_output_dir():
    assert mutants.output_dir([], {}) == Path('.')
    assert mutants.output_dir([], {'CARGO_MUTANTS_OUTPUT': 'env'}) == Path('env')
    assert mutants.output_dir(['-o', 'a'], {'CARGO_MUTANTS_OUTPUT': 'env'}) == Path('a')
    assert mutants.output_dir(['-j', '2', '--output', 'b'], {}) == Path('b')
    assert mutants.output_dir(['--output=c', '-F', 'x'], {}) == Path('c')
    # what follows `--` is for the test tool
    assert mutants.output_dir(['-o', 'a', '--', '-o', 'd'], {}) == Path('a')


def test_result_stamp(tmp_path: Path):
    out = tmp_path / 'mutants.out'
    assert mutants.result_stamp(out) is None
    out.mkdir()
    assert mutants.result_stamp(out) is None
    lock = out / 'lock.json'
    lock.write_text('{}')
    os.utime(lock, ns=(1000, 1000))
    assert mutants.result_stamp(out) == 1000
    os.utime(lock, ns=(2000, 2000))
    assert mutants.result_stamp(out) == 2000


def test_is_listing():
    assert mutants.is_listing(['-F', 'x', '--list'])
    assert mutants.is_listing(['--list-files'])
    assert not mutants.is_listing(['-F', 'x'])
    assert not mutants.is_listing(['--', '--list'])


def test_corpus(tmp_path: Path):
    with pytest.raises(mutants.UsageError, match='no built json-cases checkout'):
        mutants.corpus('cases')
    Path('cases').mkdir()
    Path('cases/cases.json').write_text('[]')
    assert mutants.corpus('cases') == str(tmp_path.resolve() / 'cases')
