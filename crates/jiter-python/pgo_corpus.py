"""Read and write every document of the json-cases corpus, as part of the workload a PGO build is trained on.

The corpus is looked for in `$JSON_CASES`, then in `json-cases` at the root of the repository, where CI checks
it out, then next to the repository. Without a corpus nothing is run, so a local PGO build works without one.
"""

import os
from pathlib import Path

import jiter

REPO = Path(__file__).resolve().parents[2]
ROUNDS = 3


def find_cases() -> Path | None:
    candidates = [REPO / 'json-cases', REPO.parent / 'json-cases']
    if env := os.environ.get('JSON_CASES'):
        candidates.insert(0, Path(env))
    for root in candidates:
        if (root / 'cases').is_dir():
            return root / 'cases'
    return None


def main() -> None:
    cases = find_cases()
    if cases is None:
        print('json-cases corpus not found, skipped')
        return
    documents = [p.read_bytes() for p in sorted(cases.rglob('*.json'))]
    print(f'json-cases: {len(documents):,} documents from {cases}')
    for _ in range(ROUNDS):
        for data in documents:
            for cache_mode in ('all', 'keys', 'none'):
                try:
                    value = jiter.from_json(data, cache_mode=cache_mode)
                except ValueError:
                    continue
                try:
                    jiter.to_json(value)
                    jiter.to_json(value, indent=2)
                except (ValueError, RecursionError):
                    pass
            try:
                jiter.from_json(data, partial_mode='trailing-strings')
            except ValueError:
                pass


if __name__ == '__main__':
    main()
