"""Write values of every type `to_json` supports, compact and indented, as part of the workload a PGO build is
trained on.

`bench.py` writes only what `json.loads` returns, so without this the code for the other types would be laid
out as code that rarely runs.
"""

import dataclasses
import datetime
import enum
import uuid
from decimal import Decimal

import jiter

ROUNDS = 200


class Colour(enum.Enum):
    RED = 'red'
    GREEN = 'green'


class Size(enum.IntEnum):
    SMALL = 1
    LARGE = 2


@dataclasses.dataclass
class Row:
    id: uuid.UUID
    at: datetime.datetime
    at_utc: datetime.datetime
    on: datetime.date
    time: datetime.time
    colour: Colour
    size: Size
    price: Decimal
    ratio: float
    tags: tuple[str, ...]
    note: str | None


def rows() -> list[Row]:
    utc = datetime.UTC
    return [
        Row(
            id=uuid.UUID(int=i),
            at=datetime.datetime(  # noqa: DTZ001 naive, which is written without an offset
                2026, 1, 1 + i % 28, i % 24, i % 60, i % 60, i * 7 % 1_000_000
            ),
            at_utc=datetime.datetime(2026, 6, 1 + i % 28, i % 24, i % 60, tzinfo=utc),
            on=datetime.date(2026, 1 + i % 12, 1 + i % 28),
            time=datetime.time(i % 24, i % 60),
            colour=Colour.RED if i % 2 else Colour.GREEN,
            size=Size.SMALL if i % 3 else Size.LARGE,
            price=Decimal(f'{i}.{i % 100:02d}'),
            ratio=i / 7,
            tags=('a', 'é', 'line\nbreak') if i % 5 == 0 else ('a',),
            note=None if i % 4 else f'note "{i}"',
        )
        for i in range(2_000)
    ]


def keyed() -> list[dict[object, object]]:
    return [
        {
            i: 'int',
            i + 0.5: 'float',
            True: 'bool',
            None: 'none',
            Colour.RED: 'enum',
            f'k{i}': [i, -i, 2**70],
        }
        for i in range(2_000)
    ]


def main() -> None:
    lossless = jiter.from_json(
        b'[1.5, 0.1000000000000000000001, 1e400, NaN]', float_mode='lossless-float'
    )
    decimals = jiter.from_json(
        b'[1.5, 0.1000000000000000000001, 12345678901234567890.5]', float_mode='decimal'
    )
    values = [rows(), keyed(), [lossless] * 500, [decimals] * 500]
    fallback_values = [
        [{i, i + 1} for i in range(2_000)],
        [b'bytes', bytearray(b'x'), frozenset({1})] * 500,
    ]
    for _ in range(ROUNDS):
        for value in values:
            jiter.to_json(value)
            jiter.to_json(value, indent=2)
        for value in fallback_values:
            jiter.to_json(
                value,
                fallback=lambda v: (
                    sorted(v) if isinstance(v, (set, frozenset)) else repr(v)
                ),
            )
            jiter.to_json(value, indent=4, fallback=repr)
    print(
        f'to_json: {len(values) + len(fallback_values)} payloads of other types, {ROUNDS} rounds'
    )


if __name__ == '__main__':
    main()
