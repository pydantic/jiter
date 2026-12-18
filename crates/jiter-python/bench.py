import argparse
import json
import math
import timeit
from pathlib import Path

CASES = {
    'array_short_strings': '[{}]'.format(', '.join('"123"' for _ in range(100_000))),
    'object_short_strings': '{%s}'  # noqa UP031
    % ', '.join(f'"{i}": "{i}x"' for i in range(100_000)),
    'array_short_arrays': '[{}]'.format(
        ', '.join('["a", "b", "c", "d"]' for _ in range(10_000))
    ),
    'one_long_string': json.dumps('x' * 100),
    'one_short_string': b'"foobar"',
    '1m_strings': json.dumps([str(i) for i in range(1_000_000)]),
}

BENCHES_DIR = Path(__file__).parent.parent / 'jiter/benches/'

for p in BENCHES_DIR.glob('*.json'):
    CASES[p.stem] = p.read_bytes()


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
    parser = argparse.ArgumentParser()
    parser.add_argument('--case', default='all', choices=[*CASES.keys(), 'all'])
    parser.add_argument('--fast', action='store_true', default=False)
    parser.add_argument(
        '--mode',
        default='loads',
        choices=['loads', 'dumps', 'both'],
        help='benchmark parsing, serialization or one after the other',
    )
    parser.add_argument(
        'packages',
        nargs='*',
        default='all',
        choices=sorted({*PARSERS.keys(), *DUMPERS.keys(), 'all'}),
    )
    args = parser.parse_args()

    cases = [*CASES.keys()] if args.case == 'all' else [args.case]
    if args.mode != 'dumps':
        run_mode('loads', PARSERS, args.packages, cases, args.fast)
    if args.mode != 'loads':
        run_mode('dumps', DUMPERS, args.packages, cases, args.fast)


def run_mode(mode: str, setups: dict, selected, cases: list[str], fast: bool) -> None:
    """Benchmark every case with each selected package which `setups` has and which is installed.

    Args:
        mode: `'loads'` to time parsing each case, `'dumps'` to time serializing what it parses to
        setups: the functions which build the callable to time, by package name
        selected: the package names asked for, or `'all'`
        cases: the names of the cases to run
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

    for name in cases:
        print(f'Case: {name} ({mode})')

        json_data = CASES[name]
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
