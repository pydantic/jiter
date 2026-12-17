"""Render `docs/img/performance-python.svg` and `docs/img/performance-rust.svg` from the times in this file.

The times come from the run behind the tables in `docs/performance/index.md`: `cargo bench -p jiter -F python,serde`
for Rust, where reading a document is its `*_jiter_value_parse` benchmark and any other task its `*_jiter_value`
one, and `crates/jiter-python/bench.py --mode both jiter jiter-cache json orjson ujson` for Python, where jiter's
reading time is `jiter-cache`, `from_json` with its default settings. Change them together, then run this script.

Each chart has a column of tasks for reading JSON and one for writing it. A task has a bar for each library,
whose length is its time as a share of the slowest library's time for that task, so a shorter bar is faster and
bars are only comparable within a task. The label after a bar is the time, and for a library other than jiter
how many times jiter's time that is. jiter is the first library of each chart.
The SVGs use mid-grey text and bars, so they read on both light and dark backgrounds.
"""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path

IMG = Path(__file__).parent.parent / 'docs' / 'img'

# a task is (name, times in microseconds in the order of the chart's libraries)
Task = tuple[str, tuple[float, ...]]


@dataclass
class Chart:
    file: str
    title: str
    libraries: tuple[str, ...]
    reading: list[Task]
    writing: list[Task]


PYTHON = Chart(
    file='performance-python.svg',
    title="Time to read and to write JSON in Python, with jiter, orjson, ujson and the standard library's json",
    libraries=('jiter', 'orjson', 'ujson', 'json'),
    reading=[
        ('twitter', (720.74, 554.88, 1132.77, 2378.86)),
        ('citm_catalog', (1750.16, 1353.51, 2219.39, 4858.14)),
        ('canada', (4206.22, 3470.76, 7311.44, 18105.86)),
        ('medium_response', (2.79, 2.6, 4.87, 7.13)),
        ('floats_array', (24.14, 16.8, 67.63, 160.13)),
        ('string_array_unique', (250.13, 168.76, 194.34, 233.16)),
    ],
    writing=[
        ('twitter', (196.89, 161.22, 749.97, 889.69)),
        ('citm_catalog', (452.39, 320.79, 1475.61, 1903.6)),
        ('canada', (1688.79, 2586.53, 8969.51, 32076.89)),
        ('medium_response', (1.13, 0.91, 3.65, 5.44)),
        ('floats_array', (12.82, 21.49, 71.15, 276.58)),
        ('string_array_unique', (53.29, 46.67, 133.11, 180.89)),
    ],
)

RUST = Chart(
    file='performance-rust.svg',
    title='Time to read and to write JSON in Rust, with jiter and serde_json',
    libraries=('jiter', 'serde_json'),
    reading=[
        ('twitter', (422.47, 1426.0)),
        ('citm_catalog', (1385.4, 3365.1)),
        ('canada', (3823.2, 13859.0)),
        ('medium_response', (1.9177, 6.4664)),
        ('string_array', (0.7742, 2.7758)),
        ('floats_array', (19.495, 105.08)),
        ('bigints_array', (12.534, 63.772)),
        ('json_cases_all', (22025.0, 86262.0)),
    ],
    writing=[
        ('twitter', (82.844, 260.76)),
        ('citm_catalog', (143.32, 335.57)),
        ('canada', (1290.5, 1489.0)),
        ('micro_ints_mixed', (45.819, 73.728)),
        ('micro_floats_short', (63.988, 131.31)),
        ('micro_strings_medium', (13.845, 65.47)),
        ('micro_strings_non_ascii', (11.727, 56.417)),
        ('micro_struct_records', (74.488, 207.2)),
    ],
)

# shown in red after the library's name
TAGS = {'orjson': 'Unmaintained', 'ujson': 'Unmaintained'}

WIDTH = 760
COLUMN_GAP = 30
COLUMN_WIDTH = (WIDTH - COLUMN_GAP) // 2
LABEL_WIDTH = 126
TIME_WIDTH = 92
BAR_WIDTH = COLUMN_WIDTH - LABEL_WIDTH - TIME_WIDTH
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
    for chart in (PYTHON, RUST):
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
    columns = (('Reading JSON', chart.reading), ('Writing JSON', chart.writing))
    for column, (heading, tasks) in enumerate(columns):
        x = column * (COLUMN_WIDTH + COLUMN_GAP)
        parts.append(text(x + LABEL_WIDTH, 18, heading, size=15, weight=600))
        parts.append(
            text(
                x + LABEL_WIDTH,
                36,
                'shorter is faster, 2.0x is twice the time jiter takes',
                size=11,
            )
        )
        for index, (name, times) in enumerate(tasks):
            parts.extend(task(chart, x, MARGIN_TOP + index * task_height, name, times))
    parts.append('</svg>')
    return '\n'.join(parts) + '\n'


def task(
    chart: Chart, x: float, y: float, name: str, times: tuple[float, ...]
) -> list[str]:
    """One task: its name, then a labelled bar for each library."""
    parts = [text(x + LABEL_WIDTH, y + 13, name, size=12, weight=600)]
    slowest = max(times)
    y += TASK_HEADING
    for library, time in zip(chart.libraries, times, strict=True):
        baseline = y + BAR_HEIGHT - 2
        label = library
        if library in TAGS:
            label = f"<tspan fill='{TAG}' font-size='9' font-weight='600'>{TAGS[library]}</tspan> {library}"
        parts.append(text(x + LABEL_WIDTH - 8, baseline, label, anchor='end'))
        width = max(2.0, BAR_WIDTH * time / slowest)
        parts.append(bar(x + LABEL_WIDTH, y, width, jiter=library == 'jiter'))
        after = format_time(time)
        if library != 'jiter':
            after += f" <tspan font-weight='700'>{time / times[0]:.1f}x</tspan>"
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


if __name__ == '__main__':
    main()
