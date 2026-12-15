"""Tests of `mutants_equivalent.py`, run with `make test-scripts`."""

from __future__ import annotations

import contextlib
import io
import os
import tempfile
import unittest
from pathlib import Path

import mutants_equivalent

SOURCE = """\
fn decode(first: usize, rest: usize) -> usize {
    // mutants-equivalent: `+ with *` the sum is only a capacity
    let capacity = first + rest;
    let index = first - rest; // mutants-equivalent: `- with +`, `- with /` never read
    // mutants-equivalent: `with true`
    // the guard is checked again by the caller
    let guard = first > rest;
    let plain = first * rest;
    capacity + index + usize::from(guard) + plain
}
"""


class MutantsEquivalentTest(unittest.TestCase):
    def setUp(self):
        mutants_equivalent.source_lines.cache_clear()
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(tmp.name)
        Path('src').mkdir()
        Path('src/lib.rs').write_text(SOURCE)
        Path('out').mkdir()

    def run_script(self, **files: list[str]) -> tuple[int, str]:
        """Write the result files and run the script over them.

        Args:
            files: the lines of `missed.txt`, `caught.txt` and `timeout.txt`, by the name before the dot.
        """
        for name, lines in files.items():
            Path('out', f'{name}.txt').write_text(
                ''.join(f'{line}\n' for line in lines)
            )
        output = io.StringIO()
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(output):
            status = mutants_equivalent.main(['mutants_equivalent.py', 'out'])
        return status, output.getvalue()

    def unexplained(self) -> list[str]:
        return Path('out/unexplained.txt').read_text().splitlines()

    def test_comment_above_the_line(self):
        status, output = self.run_script(
            missed=['src/lib.rs:3:26: replace + with * in decode']
        )
        self.assertEqual(status, 0)
        self.assertEqual(self.unexplained(), [])
        self.assertIn('1 survivor accounted for', output)

    def test_comment_at_the_end_of_the_line_with_two_names(self):
        status, _ = self.run_script(
            missed=[
                'src/lib.rs:4:23: replace - with + in decode',
                'src/lib.rs:4:23: replace - with / in decode',
            ]
        )
        self.assertEqual(status, 0)
        self.assertEqual(self.unexplained(), [])

    def test_comment_with_its_reason_on_the_next_line(self):
        status, _ = self.run_script(
            missed=['src/lib.rs:7:17: replace > with true in decode']
        )
        self.assertEqual(status, 0)

    def test_another_mutation_on_a_line_with_a_comment(self):
        missed = ['src/lib.rs:3:26: replace + with - in decode']
        status, output = self.run_script(missed=missed)
        self.assertEqual(status, 2)
        self.assertEqual(self.unexplained(), missed)
        self.assertIn(
            '1 survivor not accounted for:\n  src/lib.rs:3:26: replace + with - in decode\n',
            output,
        )

    def test_line_without_a_comment(self):
        missed = ['src/lib.rs:8:23: replace * with + in decode']
        status, _ = self.run_script(
            missed=[*missed, 'src/lib.rs:3:26: replace + with * in decode']
        )
        self.assertEqual(status, 2)
        self.assertEqual(self.unexplained(), missed)

    def test_comment_does_not_reach_past_a_line_of_code(self):
        status, _ = self.run_script(
            missed=['src/lib.rs:9:14: replace + with * in decode']
        )
        self.assertEqual(status, 2)

    def test_timeout_alone(self):
        status, output = self.run_script(
            missed=[], timeout=['src/lib.rs:8:23: replace * with + in decode']
        )
        self.assertEqual(status, 3)
        self.assertIn('1 mutant timed out:', output)

    def test_survivor_takes_precedence_over_timeout(self):
        line = 'src/lib.rs:8:23: replace * with + in decode'
        status, _ = self.run_script(missed=[line], timeout=[line])
        self.assertEqual(status, 2)

    def test_no_result_files(self):
        status, output = self.run_script()
        self.assertEqual(status, 0)
        self.assertEqual(output, '')
        self.assertEqual(self.unexplained(), [])

    def test_caught_mutant_that_a_comment_names(self):
        status, output = self.run_script(
            caught=['src/lib.rs:3:26: replace + with * in decode']
        )
        self.assertEqual(status, 0)
        self.assertIn(
            '1 mutant caught that a `mutants-equivalent:` comment says cannot be:',
            output,
        )

    def test_caught_mutant_whose_name_also_matches_a_survivor(self):
        status, output = self.run_script(
            missed=['src/lib.rs:4:23: replace - with + in decode'],
            caught=[
                'src/lib.rs:4:30: replace - with + in decode',
                'src/lib.rs:3:26: replace + with - in decode',
            ],
        )
        self.assertEqual(status, 0)
        self.assertNotIn('caught', output)

    def test_comment_without_a_reason(self):
        Path('src/lib.rs').write_text(
            'fn f() -> u8 {\n    1 + 1 // mutants-equivalent: `+ with *`\n}\n'
        )
        status, output = self.run_script(
            missed=['src/lib.rs:2:7: replace + with * in f']
        )
        self.assertEqual(status, 1)
        self.assertIn(
            'src/lib.rs:2: the `mutants-equivalent:` comment gives no reason', output
        )

    def test_comment_without_a_name(self):
        Path('src/lib.rs').write_text(
            'fn f() -> u8 {\n    1 + 1 // mutants-equivalent: never read\n}\n'
        )
        status, output = self.run_script(
            missed=['src/lib.rs:2:7: replace + with * in f']
        )
        self.assertEqual(status, 1)
        self.assertIn(
            'src/lib.rs:2: the `mutants-equivalent:` comment names no mutation in backticks',
            output,
        )

    def test_source_file_that_is_gone(self):
        status, _ = self.run_script(missed=['src/gone.rs:2:7: replace + with * in f'])
        self.assertEqual(status, 2)


if __name__ == '__main__':
    unittest.main()
