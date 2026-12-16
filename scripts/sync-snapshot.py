"""Run the sync scenario through the Python sync and dump every table.

The scenario (crates/goldman/tests/fixtures/sync-parity/scenario.json) is a list of
steps. Each syncs some Items against canned Plaid answers at a fixed time, then links
and classifies what changed (rules only), as `goldman sync` does. Plaid's answers go
through the SDK's model (as a real response does, which types floats and datetimes)
and then the Python gateway's own parsing. The Rust test
`crates/goldman/tests/sync_parity.rs` runs the same steps through the Rust sync and
compares its tables with the committed expected.json.

Run it from the repository root when the scenario or the schema changes:

    uv run python scripts/sync-snapshot.py
"""

import json
import sqlite3
import tempfile
from contextlib import closing
from datetime import date, datetime
from pathlib import Path

from plaid.configuration import Configuration
from plaid.model.transaction import Transaction
from plaid.model_utils import validate_and_convert_types

from goldman.adapters.plaid_gateway import _account_info, sync_page
from goldman.adapters.sqlite import open_database
from goldman.core.budgets import init_categories
from goldman.core.classification import classify_transactions, init_rules
from goldman.core.errors import ItemLoginRequiredError, PlaidError
from goldman.core.reconcile import reconcile_database
from goldman.core.secrets import Secret
from goldman.core.sync import LinkedItem, sync_items

FIXTURES = Path('crates/goldman/tests/fixtures')
OUT = FIXTURES / 'sync-parity'


class _Clock:
    def __init__(self, at: str):
        self.at = datetime.fromisoformat(at)

    def now(self) -> datetime:
        return self.at

    def today(self) -> date:
        return self.at.date()


class _Plaid:
    """One step's answers: per access token, a login error, or accounts (None when
    `/accounts/get` fails) and a chain of pages, each named file or inline."""

    def __init__(self, answers: dict):
        self.answers = answers
        self.next_page: dict[str, int] = {}

    def sync_transactions(self, access_token: Secret, cursor: str | None):
        token = access_token.reveal()
        answer = self.answers[token]
        if 'error' in answer:
            raise ItemLoginRequiredError(f'Plaid transactions/sync failed: {token}')
        index = self.next_page.get(token, 0)
        self.next_page[token] = index + 1
        page = answer['pages'][index]
        if isinstance(page, str):
            page = json.loads((FIXTURES / 'plaid' / page).read_text())
        return sync_page(_as_sdk_model(page))

    def get_accounts(self, access_token: Secret):
        accounts = self.answers[access_token.reveal()]['accounts']
        if accounts is None:
            raise PlaidError('Plaid accounts/get failed', code='INTERNAL')
        return [_account_info(a) for a in accounts]


def _typed(value, model):
    """`value` (a dict for `model`) with each field converted by the SDK to the type
    the model declares, as in a real response: whole numbers in float fields become
    floats, datetimes become `datetime`s. Field by field, because the scenario's inline
    records leave out fields the SDK would require."""
    out = {}
    for key, item in value.items():
        types = model.openapi_types.get(key)
        if types is None or item is None:
            out[key] = item
            continue
        nested = next((t for t in types if hasattr(t, 'openapi_types')), None)
        if nested is not None and isinstance(item, dict):
            out[key] = _typed(item, nested)
        elif isinstance(item, list):
            out[key] = item  # no list of floats or datetimes in a transaction
        else:
            out[key] = validate_and_convert_types(
                item, types, [key], True, True, Configuration()
            )
    return out


def _as_sdk_model(page: dict) -> dict:
    """`page` with its transactions typed as the SDK types a real response."""
    typed = dict(page)
    for key in ('added', 'modified'):
        typed[key] = [_typed(t, Transaction) for t in page.get(key, ())]
    return typed


def _linked(item: dict) -> LinkedItem:
    return LinkedItem(
        item_id=item['item_id'],
        access_token=Secret(item['access_token']),
        institution_id=item['institution_id'],
        institution_name=item['institution_name'],
        replaces=tuple(item['replaces']),
    )


def _dump(path: Path) -> dict:
    """Every table's rows as SQLite stores them, in column order."""
    with closing(sqlite3.connect(path)) as conn:
        tables = [
            name
            for (name,) in conn.execute(
                "SELECT name FROM sqlite_master WHERE type = 'table' "
                "AND name NOT LIKE 'sqlite_%' ORDER BY name"
            )
        ]
        out = {}
        for table in tables:
            columns = len(conn.execute(f'PRAGMA table_info("{table}")').fetchall())
            order = ', '.join(str(n) for n in range(1, columns + 1))
            rows = conn.execute(f'SELECT * FROM "{table}" ORDER BY {order}')
            out[table] = [list(row) for row in rows]
    return out


def main() -> None:
    scenario = json.loads((OUT / 'scenario.json').read_text())
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / 'goldman.db'
        db = open_database(path)
        with db.unit_of_work() as uow:
            init_categories(uow, with_transaction_categories=True)
            init_rules(uow)
            uow.commit()
        for step in scenario['steps']:
            clock = _Clock(step['at'])
            outcomes = sync_items(
                db.unit_of_work,
                _Plaid(step['plaid']),
                [_linked(i) for i in step['items']],
                clock,
                sleep=lambda _: None,
            )
            reconcile_database(db, clock)
            ids = [
                tid
                for o in outcomes
                if o.result
                for tid in (
                    *o.result.new_transaction_ids,
                    *o.result.modified_transaction_ids,
                )
            ]
            classify_transactions(db, ids, None, clock)
        tables = _dump(path)
    # One row per line, so a change to the expected dump is readable.
    body = ',\n'.join(
        f'{json.dumps(name)}: [\n'
        + ',\n'.join(json.dumps(row, ensure_ascii=False) for row in rows)
        + '\n]'
        for name, rows in tables.items()
    )
    (OUT / 'expected.json').write_text('{\n' + body + '\n}\n')


if __name__ == '__main__':
    main()
