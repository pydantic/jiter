"""Render the charts of `docs/performance/index.md` into `docs/img/` from the figures in this file.

The times come from the run behind the tables in `docs/performance/index.md`: `cargo bench -p jiter -F python,serde`
for Rust, where reading a document is its `*_jiter_value_parse` benchmark and any other task its `*_jiter_value`
one, and `crates/jiter-python/bench.py --mode both jiter jiter-cache jiter-keys json orjson ujson` with a PGO build
for Python, where jiter's reading time is the fastest of its three cache modes, which the task's note names.
Change them together, then run this script.

The memory charts are from `crates/jiter-python/bench.py --mode memory jiter-cache orjson ujson json` for Python,
and `cargo run --release --manifest-path crates/memory/Cargo.toml` for Rust, in bytes.

A time chart has a column of tasks for reading JSON and one for writing it, and a memory chart only the column for
reading. A task has a bar for each library, whose length is its figure as a share of the largest for that task, so
a shorter bar is faster or uses less memory, and bars are only comparable within a task. The label after a bar is
the figure, and for a library other than jiter how many times jiter's figure that is. jiter is the first library
of each chart.
The SVGs use mid-grey text and bars, so they read on both light and dark backgrounds.
"""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path

IMG = Path(__file__).parent.parent / 'docs' / 'img'

# a task is (name, figures in the order of the chart's libraries, and a note shown before jiter's name, such as
# the cache mode its time is for, or ''); a figure is in microseconds on a time chart and bytes on a memory one
Task = tuple[str, tuple[float, ...], str]


@dataclass
class Chart:
    file: str
    title: str
    libraries: tuple[str, ...]
    reading: list[Task]
    # empty for a chart with only a column for reading
    writing: list[Task]
    # 'time', in microseconds, or 'memory', in bytes
    measure: str = 'time'


PYTHON = Chart(
    file='performance-python.svg',
    title="Time to read and to write JSON in Python, with jiter, orjson, ujson and the standard library's json",
    libraries=('jiter', 'orjson', 'ujson', 'json'),
    reading=[
        ('twitter', (731.26, 555.32, 1145.48, 2397.21), 'cache=all'),
        ('citm_catalog', (1735.72, 1363.56, 2246.63, 4894.78), 'cache=all'),
        ('canada', (4076.83, 3477.94, 7330.37, 18126.69), 'cache=keys'),
        ('medium_response', (2.73, 2.54, 4.87, 7.02), 'cache=all'),
        ('floats_array', (23.53, 16.55, 66.63, 156.24), 'cache=keys'),
        ('string_array_unique', (168.84, 173.79, 198.3, 236.13), 'cache=keys'),
    ],
    writing=[
        ('twitter', (195.65, 162.29, 748.36, 896.6), ''),
        ('citm_catalog', (446.33, 319.33, 1495.69, 1902.95), ''),
        ('canada', (1700.49, 2236.4, 8924.94, 31922.88), ''),
        ('medium_response', (1.09, 0.89, 3.61, 5.4), ''),
        ('floats_array', (12.45, 14.79, 69.73, 271.08), ''),
        ('string_array_unique', (55.29, 47.14, 134.04, 189.21), ''),
    ],
)

RUST = Chart(
    file='performance-rust.svg',
    title='Time to read and to write JSON in Rust, with jiter and serde_json',
    libraries=('jiter', 'serde_json'),
    reading=[
        ('twitter', (422.47, 1426.0), ''),
        ('citm_catalog', (1385.4, 3365.1), ''),
        ('canada', (3823.2, 13859.0), ''),
        ('medium_response', (1.9177, 6.4664), ''),
        ('string_array', (0.7742, 2.7758), ''),
        ('floats_array', (19.495, 105.08), ''),
        ('bigints_array', (12.534, 63.772), ''),
        ('json_cases_all', (22025.0, 86262.0), ''),
    ],
    writing=[
        ('twitter', (82.844, 260.76), ''),
        ('citm_catalog', (143.32, 335.57), ''),
        ('canada', (1290.5, 1489.0), ''),
        ('micro_ints_mixed', (45.819, 73.728), ''),
        ('micro_floats_short', (63.988, 131.31), ''),
        ('micro_strings_medium', (13.845, 65.47), ''),
        ('micro_strings_non_ascii', (11.727, 56.417), ''),
        ('micro_struct_records', (74.488, 207.2), ''),
    ],
)

PYTHON_MEMORY = Chart(
    file='performance-python-memory.svg',
    title="Peak memory to read JSON in Python, with jiter, orjson, ujson and the standard library's json",
    libraries=('jiter', 'orjson', 'ujson', 'json'),
    reading=[
        ('twitter', (1_081_344, 2_228_224, 1_818_624, 3_358_720), ''),
        ('citm_catalog', (3_670_016, 6_225_920, 4_947_968, 7_159_808), ''),
        ('canada', (8_601_600, 13_189_120, 9_289_728, 11_517_952), ''),
        ('big', (6_340_608, 13_074_432, 6_520_832, 9_306_112), ''),
        ('array_short_strings', (1_867_776, 7_962_624, 5_668_864, 6_340_608), ''),
        ('object_short_strings', (17_432_576, 22_675_456, 17_285_120, 26_050_560), ''),
        ('1m_strings', (66_469_888, 82_149_376, 58_195_968, 68_091_904), ''),
    ],
    writing=[],
    measure='memory',
)

RUST_MEMORY = Chart(
    file='performance-rust-memory.svg',
    title='Peak memory to read JSON in Rust, with jiter and serde_json',
    libraries=('jiter', 'serde_json'),
    reading=[
        ('twitter', (889_964, 2_071_269), ''),
        ('citm_catalog', (2_388_583, 7_681_413), ''),
        ('canada', (8_116_712, 9_754_170), ''),
        ('big', (8_131_008, 10_749_056), ''),
        ('medium_response', (5_656, 12_814), ''),
        ('string_array', (6_144, 6_339), ''),
        ('floats_array', (49_152, 49_152), ''),
        ('bigints_array', (49_152, 49_152), ''),
    ],
    writing=[],
    measure='memory',
)

# shown in red after the library's name
TAGS = {'orjson': 'Unmaintained', 'ujson': 'Unmaintained'}

WIDTH = 760
COLUMN_GAP = 30
LABEL_WIDTH = 126
TIME_WIDTH = 92
BAR_HEIGHT = 12
ROW_GAP = 4
TASK_HEADING = 22
TASK_GAP = 10
MARGIN_TOP = 52
MARGIN_BOTTOM = 10

TEXT = '#8a8f98'
JITER_BAR = '#e520e9'
OTHER_BAR = '#8a8f98'
TAG = '#e5484d'
FONT = "font-family='ui-sans-serif, system-ui, sans-serif'"


def main() -> None:
    IMG.mkdir(parents=True, exist_ok=True)
    for chart in (PYTHON, RUST, PYTHON_MEMORY, RUST_MEMORY):
        path = IMG / chart.file
        path.write_text(render(chart))
        print(f'wrote {path}')


def render(chart: Chart) -> str:
    rows = max(len(chart.reading), len(chart.writing))
    task_height = (
        TASK_HEADING + len(chart.libraries) * (BAR_HEIGHT + ROW_GAP) + TASK_GAP
    )
    height = MARGIN_TOP + rows * task_height + MARGIN_BOTTOM
    svg = (
        f"<svg xmlns='http://www.w3.org/2000/svg' width='{WIDTH}' height='{height}' "
        f"viewBox='0 0 {WIDTH} {height}' role='img' aria-labelledby='title'>"
    )
    parts = [svg, f"<title id='title'>{chart.title}</title>"]
    if chart.measure == 'memory':
        columns = [('Peak memory reading JSON', chart.reading)]
        subtitle = 'shorter is less memory, 2.0x is twice what jiter holds'
    else:
        columns = [('Reading JSON', chart.reading), ('Writing JSON', chart.writing)]
        subtitle = 'shorter is faster, 2.0x is twice the time jiter takes'
    column_width = (WIDTH - COLUMN_GAP * (len(columns) - 1)) // len(columns)
    for column, (heading, tasks) in enumerate(columns):
        x = column * (column_width + COLUMN_GAP)
        parts.append(text(x + LABEL_WIDTH, 18, heading, size=15, weight=600))
        parts.append(text(x + LABEL_WIDTH, 36, subtitle, size=11))
        for index, (name, values, note) in enumerate(tasks):
            y = MARGIN_TOP + index * task_height
            parts.extend(task(chart, x, y, column_width, name, values, note))
    parts.append('</svg>')
    return '\n'.join(parts) + '\n'


def task(
    chart: Chart,
    x: float,
    y: float,
    column_width: int,
    name: str,
    values: tuple[float, ...],
    note: str,
) -> list[str]:
    """One task: its name, then a labelled bar for each library."""
    parts = [text(x + LABEL_WIDTH, y + 13, name, size=12, weight=600)]
    bar_width = column_width - LABEL_WIDTH - TIME_WIDTH
    largest = max(values)
    form = format_bytes if chart.measure == 'memory' else format_time
    y += TASK_HEADING
    for library, value in zip(chart.libraries, values, strict=True):
        baseline = y + BAR_HEIGHT - 2
        label = library
        if library in TAGS:
            label = f"<tspan fill='{TAG}' font-size='9' font-weight='600'>{TAGS[library]}</tspan> {library}"
        elif library == 'jiter' and note:
            label = f"<tspan font-size='9'>{note}</tspan> {library}"
        parts.append(text(x + LABEL_WIDTH - 8, baseline, label, anchor='end'))
        width = max(2.0, bar_width * value / largest)
        parts.append(bar(x + LABEL_WIDTH, y, width, jiter=library == 'jiter'))
        after = form(value)
        if library != 'jiter':
            after += f" <tspan font-weight='700'>{value / values[0]:.1f}x</tspan>"
        parts.append(text(x + LABEL_WIDTH + width + 6, baseline, after, size=11))
        y += BAR_HEIGHT + ROW_GAP
    return parts


def bar(x: float, y: float, width: float, *, jiter: bool) -> str:
    """A bar which is square at its left end and rounded at its right."""
    r = min(3.0, width / 2)
    x1, y1 = x + width, y + BAR_HEIGHT
    fill = f"fill='{JITER_BAR}'" if jiter else f"fill='{OTHER_BAR}' fill-opacity='0.55'"
    return (
        f"<path d='M{x},{y} H{x1 - r:.1f} A{r:.1f},{r:.1f} 0 0 1 {x1:.1f},{y + r:.1f} V{y1 - r:.1f} "
        f"A{r:.1f},{r:.1f} 0 0 1 {x1 - r:.1f},{y1} H{x} Z' {fill}/>"
    )


def text(
    x: float,
    y: float,
    content: str,
    *,
    size: int = 12,
    weight: int = 400,
    anchor: str = 'start',
) -> str:
    return (
        f"<text x='{x:.1f}' y='{y:.1f}' text-anchor='{anchor}' fill='{TEXT}' font-size='{size}' "
        f"font-weight='{weight}' {FONT}>{content}</text>"
    )


def format_time(microseconds: float) -> str:
    if microseconds < 1:
        return f'{microseconds * 1000:.0f} ns'
    if microseconds < 1000:
        return f'{microseconds:.3g} µs'
    return f'{microseconds / 1000:.3g} ms'


def format_bytes(size: float) -> str:
    # below 999.5 kB, so that `.3g` never rounds a figure up to `1e+03 kB`
    if size < 999_500:
        return f'{size / 1000:.3g} kB'
    return f'{size / 1_000_000:.3g} MB'


if __name__ == '__main__':
    main()
