"""Import the Amazon fixture with the Python build, for tests/amazon_parity.rs.

Zips the CSVs in `crates/goldman/tests/fixtures/amazon`, imports them, and writes
what was read and every table to `expected.json`. Run with
`uv run python scripts/amazon-snapshot.py` after changing the CSVs or the Python
importer.
"""

import json
import sqlite3
import tempfile
import zipfile
from datetime import UTC, date, datetime
from pathlib import Path

from goldman.adapters.amazon_export import read_amazon_export
from goldman.adapters.sqlite import open_database
from goldman.core.orders import apply_amazon_export

FIXTURES = Path(__file__).parent.parent / 'crates/goldman/tests/fixtures/amazon'
MEMBERS = {
    'orders.csv': 'Your Amazon Orders/Order History.csv',
    'refunds.csv': 'Your Returns & Refunds/Refund Details.csv',
    'digital.csv': 'Your Amazon Orders/Digital Content Orders.csv',
}
NOW = datetime(2026, 11, 21, 12, tzinfo=UTC)
SINCE = date(2026, 1, 1)


class Clock:
    def now(self) -> datetime:
        return NOW


def dump(path: Path) -> dict[str, list]:
    connection = sqlite3.connect(path)
    names = [
        name
        for (name,) in connection.execute(
            "SELECT name FROM sqlite_master WHERE type = 'table' "
            "AND name NOT LIKE 'sqlite_%'"
        )
    ]
    tables = {}
    for name in names:
        columns = len(connection.execute(f'SELECT * FROM "{name}"').description)
        order = ', '.join(str(n) for n in range(1, columns + 1))
        rows = connection.execute(f'SELECT * FROM "{name}" ORDER BY {order}')
        tables[name] = [list(row) for row in rows]
    connection.close()
    return tables


def main() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        archive = Path(tmp) / 'Your Orders.zip'
        with zipfile.ZipFile(archive, 'w', zipfile.ZIP_DEFLATED) as out:
            for source, member in MEMBERS.items():
                out.write(FIXTURES / source, member)
        export = read_amazon_export(archive)
        path = Path(tmp) / 'goldman.db'
        db = open_database(path)
        with db.unit_of_work() as uow:
            result = apply_amazon_export(
                uow, list(export.lines), list(export.refunds), Clock(), SINCE
            )
            uow.commit()
        expected = {
            'rows_read': export.rows_read,
            'skipped': export.skipped,
            'before_start': result.skipped['before the start date'],
            'changed_ids': result.changed_ids,
            'tables': dump(path),
        }
    text = json.dumps(expected, indent=1, sort_keys=True) + '\n'
    (FIXTURES / 'expected.json').write_text(text)


if __name__ == '__main__':
    main()
