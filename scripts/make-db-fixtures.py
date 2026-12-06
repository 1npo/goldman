"""Write the Python-built database fixtures the Rust migration tests read.

For each schema version N from 1 to the newest, applies migrations 1..N with the Python
migration runner, with rows seeded at version 1 so the data-moving migrations (006,
008, 009) have something to move, and writes the database as SQL text to
crates/goldman/tests/fixtures/python-db/vNN.sql, ending with `PRAGMA user_version = N`.

Run it from the repository root when a migration is added or changed:

    uv run python scripts/make-db-fixtures.py
"""

import sqlite3
from pathlib import Path

from goldman.adapters.sqlite.connection import load_migrations, migrate

OUT = Path('crates/goldman/tests/fixtures/python-db')
T = '2026-11-21T15:00:00.000000+00:00'

# Rows valid at schema version 1, written right after migration 001. Every version's
# fixture holds these rows and no others, so each migrates to the same latest database.
SEED_V1 = f"""
INSERT INTO items VALUES ('item-1', 'ins_1', 'First Bank', 'ok', NULL, '{T}');
INSERT INTO items VALUES ('item-2', 'ins_2', 'Second Bank', 'login_required',
                          'ITEM_LOGIN_REQUIRED', '{T}');
INSERT INTO accounts VALUES ('acct-1', 'item-1', 'Checking', 'Plaid Checking', '0000',
                             'depository', 'checking', NULL);
INSERT INTO accounts VALUES ('acct-2', 'item-2', 'Card', NULL, '1111', 'credit',
                             'credit card', '{T}');
INSERT INTO transactions VALUES ('txn-1', 'acct-1', 'txn-1', NULL, -1234, 'USD',
    '2026-11-20', '2026-11-19', '2026-11-19', 'COFFEE SHOP', 'Coffee Shop',
    'FOOD_AND_DRINK', 'FOOD_AND_DRINK_COFFEE', 0, '{{}}', '{T}', '{T}', NULL);
INSERT INTO transactions VALUES ('txn-2', 'acct-2', 'txn-2', NULL, -50000, 'USD',
    '2026-11-18', NULL, '2026-11-18', 'Rent', NULL, 'RENT_AND_UTILITIES', NULL, 0,
    '{{"note": "it''s"}}', '{T}', '{T}', NULL);
INSERT INTO transactions VALUES ('txn-3', 'acct-1', 'txn-3', 'txn-0', 250000, 'USD',
    '2026-11-15', NULL, '2026-11-15', 'Payroll', NULL, 'INCOME', 'INCOME_WAGES', 1,
    '{{}}', '{T}', '{T}', '{T}');
INSERT INTO categories VALUES (1, 'Dining', 1, NULL);
INSERT INTO categories VALUES (2, 'Rent', 1, NULL);
INSERT INTO categories VALUES (3, 'Unclassified', 1, '{T}');
INSERT INTO budgets VALUES (1, 1, 'month', 30000, 'USD', '2026-01-01', '[0.5, 1.0]');
INSERT INTO budgets VALUES (2, 2, 'month', NULL, 'USD', '2026-01-01', NULL);
INSERT INTO rules VALUES (1, 10, 'merchant', 'Coffee', 'contains', NULL, 2000, 'USD', 1,
                          'user', 1);
INSERT INTO classifications VALUES (1, 'txn-1', 1, 'rule', NULL, 1, NULL, '{T}', 1);
INSERT INTO classifications VALUES (2, 'txn-2', 2, 'jev', 0.93, NULL, 'jev-1', '{T}', 0);
INSERT INTO classifications VALUES (3, 'txn-2', 2, 'manual', NULL, NULL, NULL, '{T}', 1);
INSERT INTO sync_cursors VALUES ('item-1', 'cursor-abc', '{T}');
INSERT INTO sent_log VALUES (1, 'budget', '2026-11-01', '1', '0.5', '', 'sent', '{T}',
                             '{T}');
"""


def build(version: int, migrations: list, path: Path) -> str:
    path.unlink(missing_ok=True)
    conn = sqlite3.connect(path, autocommit=True)
    try:
        for step in range(1, version + 1):
            migrate(conn, migrations[:step])
            if step == 1:
                conn.executescript(SEED_V1)
        lines = list(conn.iterdump())
    finally:
        conn.close()
    return '\n'.join(lines) + f'\nPRAGMA user_version = {version};\n'


def main() -> None:
    migrations = load_migrations()
    OUT.mkdir(parents=True, exist_ok=True)
    scratch = OUT / 'scratch.sqlite'
    try:
        for version in range(1, len(migrations) + 1):
            text = build(version, migrations, scratch)
            (OUT / f'v{version:02d}.sql').write_text(text, encoding='utf-8')
    finally:
        scratch.unlink(missing_ok=True)
    print(f'wrote {len(migrations)} fixtures to {OUT}')


if __name__ == '__main__':
    main()
