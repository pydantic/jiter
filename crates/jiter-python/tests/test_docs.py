"""Run the Python examples in `docs/`, and check the output they say they print."""

from pathlib import Path

import pytest

# not installed in the Pyodide test environment
pytest.importorskip('pytest_examples')

from pytest_examples import CodeExample, EvalExample, find_examples

DOCS = Path(__file__).parents[3] / 'docs'


@pytest.mark.parametrize('example', list(find_examples(DOCS)), ids=str)
def test_docs_examples(
    example: CodeExample, eval_example: EvalExample, monkeypatch: pytest.MonkeyPatch
):
    # ruff takes modules in the working directory, such as `jiter.pyi`, as first-party
    monkeypatch.chdir(DOCS.parent)
    eval_example.set_config(quotes='single', line_length=120, target_version='py311')
    eval_example.lint_ruff(example)
    if example.prefix_settings().get('test', '').startswith('skip'):
        pytest.skip('example not run')
    if eval_example.update_examples:
        eval_example.run_print_update(example)
    else:
        eval_example.run_print_check(example)
