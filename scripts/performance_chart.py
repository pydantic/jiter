"""Render `docs/img/performance.svg` from the times in `GROUPS`.

The times are the ones in the summary table at the top of `docs/performance/index.md` and under
Benchmarks in `README.md`, so change all three together, then run this script.

Each bar is how many times faster jiter is than the library it is compared with, on one document.
The SVG has one grey for its text and gridlines, the one the chart in Monty's docs uses. It is visible on both
light and dark backgrounds, with less contrast on either than the page's own text has.
"""

from __future__ import annotations

from pathlib import Path

# (heading, [(document, jiter microseconds, other library's microseconds)])
GROUPS: list[tuple[str, list[tuple[str, float, float]]]] = [
    (
        'Rust, reading: JsonValue against serde_json::Value',
        [
            ('twitter', 422.5, 1426.0),
            ('citm_catalog', 1385.4, 3365.1),
            ('canada', 3823.2, 13858.7),
        ],
    ),
    (
        'Rust, writing: jiter::serde::to_vec against serde_json::to_vec',
        [
            ('twitter', 82.8, 260.8),
            ('citm_catalog', 143.3, 335.6),
            ('canada', 1290.5, 1489.0),
        ],
    ),
    (
        'Python, reading: jiter.from_json against json.loads',
        [
            ('twitter', 892.5, 2218.1),
            ('citm_catalog', 2010.2, 4601.6),
            ('canada', 4411.1, 21078.9),
        ],
    ),
    (
        'Python, writing: jiter.to_json against json.dumps',
        [
            ('twitter', 406.0, 753.3),
            ('citm_catalog', 899.96, 1754.97),
            ('canada', 2988.5, 31143.2),
        ],
    ),
]

OUTPUT = Path(__file__).parent.parent / 'docs' / 'img' / 'performance.svg'

WIDTH = 760
LABEL_WIDTH = 120
BAR_HEIGHT = 18
ROW_GAP = 6
HEADING_HEIGHT = 30
GROUP_GAP = 10
MARGIN_TOP = 34
MARGIN_BOTTOM = 40
AXIS_MAX = 11
PLOT_WIDTH = WIDTH - LABEL_WIDTH - 70
CAPTION = 'How many times faster jiter is'
TITLE = "How many times faster jiter is than serde_json and than Python's json module"

TEXT = '#8a8f98'
BAR = '#e520e9'
FONT = "font-family='ui-sans-serif, system-ui, sans-serif'"


def main() -> None:
    rows = sum(len(documents) for _, documents in GROUPS)
    height = (
        MARGIN_TOP
        + len(GROUPS) * (HEADING_HEIGHT + GROUP_GAP)
        + rows * (BAR_HEIGHT + ROW_GAP)
        + MARGIN_BOTTOM
    )
    svg = (
        f"<svg xmlns='http://www.w3.org/2000/svg' width='{WIDTH}' height='{height}' "
        f"viewBox='0 0 {WIDTH} {height}' role='img' aria-labelledby='title'>"
    )
    caption = (
        f"<text x='{LABEL_WIDTH + PLOT_WIDTH / 2:.1f}' y='18' text-anchor='middle' fill='{TEXT}' "
        f"font-size='15' font-weight='600' {FONT}>{CAPTION}</text>"
    )
    parts = [svg, f"<title id='title'>{TITLE}</title>", caption]
    y = MARGIN_TOP
    for heading, documents in GROUPS:
        y += GROUP_GAP
        parts.append(
            f"<text x='{LABEL_WIDTH + 8}' y='{y + HEADING_HEIGHT * 0.62:.1f}' fill='{TEXT}' "
            f"font-size='13' font-weight='600' {FONT}>{heading}</text>"
        )
        y += HEADING_HEIGHT
        parts.extend(gridlines(y - 4, y + len(documents) * (BAR_HEIGHT + ROW_GAP)))
        for document, jiter_us, other_us in documents:
            ratio = other_us / jiter_us
            width = x_for(ratio) - LABEL_WIDTH
            baseline = y + BAR_HEIGHT * 0.74
            parts.append(
                f"<text x='{LABEL_WIDTH - 10}' y='{baseline:.1f}' text-anchor='end' "
                f"fill='{TEXT}' font-size='13' {FONT}>{document}</text>"
            )
            parts.append(bar(y, width))
            parts.append(
                f"<text x='{LABEL_WIDTH + width + 8:.1f}' y='{baseline:.1f}' "
                f"fill='{TEXT}' font-size='13' {FONT}>{ratio:.1f}x</text>"
            )
            y += BAR_HEIGHT + ROW_GAP
    parts.extend(axis_labels(y + 20))
    parts.append('</svg>')
    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    OUTPUT.write_text('\n'.join(parts) + '\n')
    print(f'wrote {OUTPUT}')


def bar(y: float, width: float) -> str:
    """A bar which is square where it meets the axis and rounded at its other end."""
    r = min(4.0, width / 2)
    x0, x1, y1 = LABEL_WIDTH, LABEL_WIDTH + width, y + BAR_HEIGHT
    return (
        f"<path d='M{x0},{y} H{x1 - r:.1f} A{r:.1f},{r:.1f} 0 0 1 {x1:.1f},{y + r:.1f} V{y1 - r:.1f} "
        f"A{r:.1f},{r:.1f} 0 0 1 {x1 - r:.1f},{y1} H{x0} Z' fill='{BAR}'/>"
    )


def gridlines(top: float, bottom: float) -> list[str]:
    """A line for each whole number of times beside one group's bars. The line at 1x, the same speed, is darker."""
    parts: list[str] = []
    for tick in range(AXIS_MAX + 1):
        x = x_for(tick)
        opacity = 0.7 if tick == 1 else 0.3
        parts.append(
            f"<line x1='{x:.1f}' y1='{top:.1f}' x2='{x:.1f}' y2='{bottom:.1f}' "
            f"stroke='{TEXT}' stroke-opacity='{opacity}'/>"
        )
    return parts


def axis_labels(y: float) -> list[str]:
    """A label under every second gridline."""
    parts: list[str] = []
    for tick in range(1, AXIS_MAX + 1, 2):
        label = '1x, the same speed' if tick == 1 else f'{tick}x'
        parts.append(
            f"<text x='{x_for(tick):.1f}' y='{y:.1f}' text-anchor='middle' fill='{TEXT}' "
            f"font-size='12' {FONT}>{label}</text>"
        )
    return parts


def x_for(ratio: float) -> float:
    return LABEL_WIDTH + PLOT_WIDTH * ratio / AXIS_MAX


if __name__ == '__main__':
    main()
