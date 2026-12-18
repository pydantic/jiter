import argparse
import gc
import json
import math
import statistics
import subprocess
import sys
import tempfile
import timeit
from pathlib import Path

BENCHES_DIR = Path(__file__).parent.parent / 'jiter/benches/'


def load_cases() -> dict[str, str | bytes]:
    """The documents to benchmark, by name: some generated, and every JSON file in `BENCHES_DIR`."""
    cases: dict[str, str | bytes] = {
        'array_short_strings': '[{}]'.format(
            ', '.join('"123"' for _ in range(100_000))
        ),
        'object_short_strings': '{%s}'  # noqa UP031
        % ', '.join(f'"{i}": "{i}x"' for i in range(100_000)),
        'array_short_arrays': '[{}]'.format(
            ', '.join('["a", "b", "c", "d"]' for _ in range(10_000))
        ),
        'one_long_string': json.dumps('x' * 100),
        'one_short_string': b'"foobar"',
        '1m_strings': json.dumps([str(i) for i in range(1_000_000)]),
    }
    for p in BENCHES_DIR.glob('*.json'):
        cases[p.stem] = p.read_bytes()
    return cases


def run_bench(func, d, fast: bool):
    timer = timeit.Timer(
        'func(json_data)', setup='', globals={'func': func, 'json_data': d}
    )
    if fast:
        return timer.timeit(1)
    else:
        n, t = timer.autorange()
        iter_time = t / n
        # print(f'{func.__module__}.{func.__name__}', iter_time)
        return iter_time


def setup_orjson():
    import orjson

    return lambda data: orjson.loads(data)


def setup_jiter_cache():
    import jiter

    return lambda data: jiter.from_json(data, cache_mode=True)


def setup_jiter():
    import jiter

    return lambda data: jiter.from_json(data, cache_mode=False)


def setup_jiter_keys():
    import jiter

    return lambda data: jiter.from_json(data, cache_mode='keys')


def setup_ujson():
    import ujson

    return lambda data: ujson.loads(data)


def setup_json():
    import json

    return lambda data: json.loads(data)


PARSERS = {
    'orjson': setup_orjson,
    'jiter-cache': setup_jiter_cache,
    'jiter-keys': setup_jiter_keys,
    'jiter': setup_jiter,
    'ujson': setup_ujson,
    'json': setup_json,
}


def setup_orjson_dumps():
    import orjson

    return lambda value: orjson.dumps(value)


def setup_jiter_dumps():
    import jiter

    return lambda value: jiter.to_json(value)


def setup_jiter_indent_dumps():
    import jiter

    return lambda value: jiter.to_json(value, indent=2)


def setup_ujson_dumps():
    import ujson

    return lambda value: ujson.dumps(value)


def setup_msgspec_dumps():
    import msgspec

    return lambda value: msgspec.json.encode(value)


def setup_json_dumps():
    import json

    return lambda value: json.dumps(value)


def setup_json_compact_dumps():
    import json

    return lambda value: json.dumps(
        value, ensure_ascii=False, separators=(',', ':')
    ).encode()


# `json` is `json.dumps` as it is called by default, which returns a `str` with spaces after the
# separators and non-ASCII characters escaped. `json-compact` is asked for what the others give:
# compact UTF-8 bytes.
DUMPERS = {
    'orjson': setup_orjson_dumps,
    'jiter': setup_jiter_dumps,
    'jiter-indent': setup_jiter_indent_dumps,
    'msgspec': setup_msgspec_dumps,
    'ujson': setup_ujson_dumps,
    'json': setup_json_dumps,
    'json-compact': setup_json_compact_dumps,
}


def main():
    if len(sys.argv) == 4 and sys.argv[1] == '--memory-of':
        print(peak_memory(sys.argv[2], Path(sys.argv[3])))
        return
    all_cases = load_cases()
    parser = argparse.ArgumentParser()
    parser.add_argument('--case', default='all', choices=[*all_cases.keys(), 'all'])
    parser.add_argument('--fast', action='store_true', default=False)
    parser.add_argument(
        '--mode',
        default='loads',
        choices=['loads', 'dumps', 'both', 'memory'],
        help='benchmark parsing, serialization or one after the other, or measure the memory parsing takes',
    )
    parser.add_argument(
        'packages',
        nargs='*',
        default='all',
        choices=sorted({*PARSERS.keys(), *DUMPERS.keys(), 'all'}),
    )
    args = parser.parse_args()

    cases = all_cases if args.case == 'all' else {args.case: all_cases[args.case]}
    if args.mode == 'memory':
        run_memory(args.packages, cases)
        return
    if args.mode != 'dumps':
        run_mode('loads', PARSERS, args.packages, cases, args.fast)
    if args.mode != 'loads':
        run_mode('dumps', DUMPERS, args.packages, cases, args.fast)


def run_mode(
    mode: str, setups: dict, selected, cases: dict[str, str | bytes], fast: bool
) -> None:
    """Benchmark every case with each selected package which `setups` has and which is installed.

    Args:
        mode: `'loads'` to time parsing each case, `'dumps'` to time serializing what it parses to
        setups: the functions which build the callable to time, by package name
        selected: the package names asked for, or `'all'`
        cases: the documents to run, by name
        fast: run each callable once, without repeating it for an accurate time
    """
    funcs = {}
    for name, setup in setups.items():
        if 'all' in selected or name in selected:
            try:
                funcs[name] = setup()
            except ImportError:
                print(f'{name}: not installed, skipped')
    if not funcs:
        print(f'{mode}: none of the packages asked for can be run, skipped')
        return
    slowdowns: dict[str, list[float]] = {name: [] for name in funcs}

    for name, json_data in cases.items():
        print(f'Case: {name} ({mode})')

        if isinstance(json_data, str):
            json_data = json_data.encode()
        value = json.loads(json_data)
        expected = json.dumps(value)
        times = []
        for package, func in funcs.items():
            try:
                if mode == 'loads':
                    time = run_bench(func, json_data, fast)
                    valid = json.dumps(func(json_data)) == expected
                else:
                    time = run_bench(func, value, fast)
                    valid = json.dumps(json.loads(func(value))) == expected
            except Exception:  # noqa: BLE001
                times.append((package, None, False))
                continue
            times.append((package, time, valid))

        times.sort(key=lambda x: (not x[2], x[1] or math.inf))
        best = times[0][1]

        print(f'{"package":>12} | {"time µs":>10} | slowdown')
        print(f'{"-" * 13}|{"-" * 12}|{"-" * 9}')
        for name, time, valid in times:
            if time is None:
                print(f'{name:>12} | {"-":>10} | {"error":>8}')
            elif valid:
                print(f'{name:>12} | {time * 1_000_000:10.2f} | {time / best:8.2f}')
                slowdowns[name].append(time / best)
            else:
                print(f'{name:>12} | {time * 1_000_000:10.2f} | {"invalid":>8}')
        print()

    if len(cases) > 1:
        print_summary(slowdowns)


MEMORY_RUNS = 5
# reading a smaller document changes the resident memory by too little to measure
MEMORY_MIN_SIZE = 500_000


def run_memory(selected, cases: dict[str, str | bytes]) -> None:
    """Print the most memory each selected parser holds at once while parsing each case of `MEMORY_MIN_SIZE` or more.

    Each measurement is in a new process, and the figure is the median of `MEMORY_RUNS` of them.

    Args:
        selected: the package names asked for, or `'all'`
        cases: the documents to run, by name
    """
    packages = [name for name in PARSERS if 'all' in selected or name in selected]
    with tempfile.TemporaryDirectory() as tmp:
        for name, json_data in cases.items():
            if isinstance(json_data, str):
                json_data = json_data.encode()
            if len(json_data) < MEMORY_MIN_SIZE:
                print(f'Case: {name}: under {MEMORY_MIN_SIZE:,} bytes, skipped')
                continue
            path = Path(tmp) / f'{name}.json'
            path.write_bytes(json_data)
            print(f'Case: {name} (memory, {len(json_data):,} bytes)')
            peaks = []
            for package in packages:
                runs = []
                for _ in range(MEMORY_RUNS):
                    out = subprocess.run(
                        [sys.executable, __file__, '--memory-of', package, str(path)],
                        capture_output=True,
                        check=False,
                        text=True,
                    )
                    if out.returncode != 0:
                        break
                    runs.append(int(out.stdout))
                if len(runs) < MEMORY_RUNS:
                    print(f'{package}: failed or not installed, skipped')
                    continue
                peaks.append((package, statistics.median(runs)))

            peaks.sort(key=lambda x: x[1])
            least = peaks[0][1] if peaks else 0
            print(f'{"package":>12} | {"peak kB":>10} | ratio')
            print(f'{"-" * 13}|{"-" * 12}|{"-" * 9}')
            for package, peak in peaks:
                ratio = f'{peak / least:8.2f}' if least else f'{"-":>8}'
                print(f'{package:>12} | {peak / 1000:10.0f} | {ratio}')
            print()


def peak_memory(package: str, path: Path) -> int:
    """The bytes of memory the process's peak resident size grows by while `package` parses the file.

    The value parsing returns is included. Run in a new process, since the peak can't be reset.

    Args:
        package: the name of a parser in `PARSERS`
        path: the JSON document to parse
    """
    func = PARSERS[package]()
    data = path.read_bytes()
    # whatever a parser sets up on its first call is not counted
    func(b'{"a": [1, 2.5, "x", null, true]}')
    gc.collect()
    before = max_resident()
    value = func(data)
    after = max_resident()
    del value
    return after - before


def max_resident() -> int:
    """The most memory the process has had resident, in bytes."""
    # not on Windows, where the PGO build runs the other modes of this script
    import resource

    peak = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    # bytes on macOS, kilobytes on Linux
    return peak if sys.platform == 'darwin' else peak * 1024


def print_summary(slowdowns: dict[str, list[float]]) -> None:
    rows = []
    for parser, ratios in slowdowns.items():
        if not ratios:
            print(f'{parser}: no valid results, excluded from summary')
            continue
        geomean = math.exp(sum(map(math.log, ratios)) / len(ratios))
        rows.append((parser, geomean, max(ratios), sum(r == 1 for r in ratios)))
    if not rows:
        return
    rows.sort(key=lambda r: r[1])
    best = rows[0][1]

    print(
        'Summary (slowdown relative to the fastest package in each case, '
        'excluding cases where the package returned the wrong result):'
    )
    print(
        f'{"rank":>4} | {"package":>12} | {"geomean":>8} | {"vs best":>8} | {"worst":>8} | {"wins":>4}'
    )
    print(f'{"-" * 5}|{"-" * 14}|{"-" * 10}|{"-" * 10}|{"-" * 10}|{"-" * 5}')
    for rank, (parser, geomean, worst, wins) in enumerate(rows, start=1):
        print(
            f'{rank:>4} | {parser:>12} | {geomean:8.2f} | {geomean / best:8.2f} | {worst:8.2f} | {wins:>4}'
        )


if __name__ == '__main__':
    main()
