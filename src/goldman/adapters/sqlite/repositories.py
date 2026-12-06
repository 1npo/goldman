"""SQLite implementations of the repository protocols and the unit of work."""

import sqlite3
from collections.abc import Iterator, Mapping, Sequence
from contextlib import contextmanager
from datetime import datetime
from pathlib import Path
from typing import Any, Self

from goldman.adapters.sqlite import mappers as m
from goldman.adapters.sqlite.connection import connect
from goldman.core.errors import DuplicateError, NotFoundError, RepositoryError
from goldman.core.models import (
    Account,
    AccountId,
    BalanceSnapshot,
    Budget,
    Category,
    Classification,
    Item,
    ItemId,
    ItemStatus,
    LinkMethod,
    Rule,
    SentLogEntry,
    SentLogKey,
    SyncCursor,
    Transaction,
    TransactionCategory,
    TransactionId,
    TransactionLink,
)
from goldman.core.periods import Period
from goldman.core.repositories import TransactionFilter


@contextmanager
def translate_errors(what: str) -> Iterator[None]:
    """Turn `sqlite3` errors into goldman's repository errors (without parameters)."""
    try:
        yield
    except sqlite3.IntegrityError as e:
        text = str(e)
        if 'FOREIGN KEY' in text:
            raise NotFoundError(f'{what}: a record it refers to does not exist') from None
        if 'UNIQUE' in text:
            raise DuplicateError(f'{what}: a record with the same key exists') from None
        raise RepositoryError(f'{what}: {text}') from None
    except sqlite3.OperationalError as e:
        if 'locked' in str(e) or 'busy' in str(e):
            raise RepositoryError(f'{what}: the database is busy; try again') from None
        raise RepositoryError(f'{what}: {e}') from None


def _insert(
    table: str,
    row: Mapping[str, Any],
    *,
    upsert_key: str | None = None,
    keep: tuple[str, ...] = (),
) -> str:
    """`INSERT` of `row`'s columns; with `upsert_key`, a conflict on it updates every
    other column except those in `keep`."""
    columns = list(row)
    names = ', '.join(columns)
    values = ', '.join(f':{c}' for c in columns)
    sql = f'INSERT INTO {table} ({names}) VALUES ({values})'
    if upsert_key is not None:
        updates = ', '.join(
            f'{c} = excluded.{c}' for c in columns if c != upsert_key and c not in keep
        )
        sql += f' ON CONFLICT ({upsert_key}) DO UPDATE SET {updates}'
    return sql


class _Repo:
    def __init__(self, uow: 'SqliteUnitOfWork'):
        self._uow = uow

    def _run(self, what: str, sql: str, params: Mapping[str, Any] | tuple = ()):
        conn = self._uow._live_connection()
        with translate_errors(what):
            return conn.execute(sql, params)

    def _new_row(self, what: str, table: str, row: dict[str, Any], id_column: str) -> int:
        row = {k: v for k, v in row.items() if k != id_column}
        return self._run(what, _insert(table, row), row).lastrowid


class _Items(_Repo):
    def upsert(self, item: Item) -> None:
        self._run(
            'Saving an Item',
            _insert('items', m.item_row(item), upsert_key='item_id'),
            m.item_row(item),
        )

    def get(self, item_id: ItemId) -> Item | None:
        row = self._run(
            'Reading an Item', 'SELECT * FROM items WHERE item_id = ?', (item_id,)
        ).fetchone()
        return None if row is None else m.to_item(row)

    def list(self) -> list[Item]:
        rows = self._run('Listing Items', 'SELECT * FROM items ORDER BY item_id')
        return [m.to_item(r) for r in rows]

    def set_status(
        self, item_id: ItemId, status: ItemStatus, error_code: str | None, at: datetime
    ) -> None:
        cur = self._run(
            'Setting Item status',
            'UPDATE items SET status = ?, error_code = ?, updated_at = ?'
            ' WHERE item_id = ?',
            (status.value, error_code, m.ts(at), item_id),
        )
        if cur.rowcount == 0:
            raise NotFoundError(f'No Item {item_id}')


class _Accounts(_Repo):
    def upsert(self, account: Account) -> None:
        row = m.account_row(account)
        self._run(
            'Saving an account', _insert('accounts', row, upsert_key='account_id'), row
        )

    def get(self, account_id: AccountId) -> Account | None:
        row = self._run(
            'Reading an account',
            'SELECT * FROM accounts WHERE account_id = ?',
            (account_id,),
        ).fetchone()
        return None if row is None else m.to_account(row)

    def list(
        self, item_id: ItemId | None = None, *, include_retired: bool = False
    ) -> list[Account]:
        rows = self._run(
            'Listing accounts',
            'SELECT * FROM accounts WHERE (:item_id IS NULL OR item_id = :item_id)'
            ' AND (:all OR retired_at IS NULL) ORDER BY account_id',
            {'item_id': item_id, 'all': int(include_retired)},
        )
        return [m.to_account(r) for r in rows]

    def retire(self, item_id: ItemId, at: datetime) -> int:
        return self._run(
            'Retiring accounts',
            'UPDATE accounts SET retired_at = ? WHERE item_id = ? AND retired_at IS NULL',
            (m.ts(at), item_id),
        ).rowcount


class _Balances(_Repo):
    def add(self, snapshot: BalanceSnapshot) -> None:
        row = m.balance_row(snapshot)
        self._run('Saving a balance', _insert('balance_snapshots', row), row)

    def latest(self, account_id: AccountId) -> BalanceSnapshot | None:
        row = self._run(
            'Reading a balance',
            'SELECT * FROM balance_snapshots WHERE account_id = ?'
            ' ORDER BY taken_at DESC, snapshot_id DESC LIMIT 1',
            (account_id,),
        ).fetchone()
        return None if row is None else m.to_balance(row)

    def latest_all(self) -> list[BalanceSnapshot]:
        rows = self._run(
            'Listing balances',
            'SELECT b.* FROM balance_snapshots AS b WHERE b.snapshot_id = ('
            ' SELECT s.snapshot_id FROM balance_snapshots AS s'
            ' WHERE s.account_id = b.account_id'
            ' ORDER BY s.taken_at DESC, s.snapshot_id DESC LIMIT 1)'
            ' ORDER BY b.account_id',
        )
        return [m.to_balance(r) for r in rows]

    def history(
        self, account_id: AccountId | None = None, since: datetime | None = None
    ) -> list[BalanceSnapshot]:
        rows = self._run(
            'Reading balance history',
            'SELECT * FROM balance_snapshots WHERE (:account_id IS NULL OR'
            ' account_id = :account_id) AND (:since IS NULL OR taken_at >= :since)'
            ' ORDER BY taken_at, snapshot_id',
            {'account_id': account_id, 'since': m.ts(since)},
        )
        return [m.to_balance(r) for r in rows]


class _Transactions(_Repo):
    def upsert(self, txn: Transaction) -> None:
        row = m.transaction_row(txn)
        sql = _insert(
            'transactions', row, upsert_key='transaction_id', keep=('first_seen_at',)
        )
        self._run('Saving a transaction', sql, row)

    def get(self, transaction_id: TransactionId) -> Transaction | None:
        row = self._run(
            'Reading a transaction',
            'SELECT * FROM transactions WHERE transaction_id = ?',
            (transaction_id,),
        ).fetchone()
        return None if row is None else m.to_transaction(row)

    def mark_removed(self, transaction_id: TransactionId, at: datetime) -> bool:
        cur = self._run(
            'Removing a transaction',
            'UPDATE transactions SET removed_at = :at, updated_at = :at'
            ' WHERE transaction_id = :id AND removed_at IS NULL',
            {'at': m.ts(at), 'id': transaction_id},
        )
        if cur.rowcount:
            return True
        if self.get(transaction_id) is None:
            raise NotFoundError(f'No transaction {transaction_id}')
        return False

    def by_lineage(self, lineage_id: TransactionId) -> list[Transaction]:
        rows = self._run(
            'Reading a lineage',
            'SELECT * FROM transactions WHERE lineage_id = ?'
            ' ORDER BY first_seen_at, transaction_id',
            (lineage_id,),
        )
        return [m.to_transaction(r) for r in rows]

    def list(self, filter: TransactionFilter | None = None) -> list[Transaction]:
        f = filter or TransactionFilter()
        rows = self._run(
            'Listing transactions',
            'SELECT * FROM transactions'
            ' WHERE (:removed OR removed_at IS NULL)'
            ' AND (:since IS NULL OR period_date >= :since)'
            ' AND (:until IS NULL OR period_date < :until)'
            ' AND (:account IS NULL OR account_id = :account)'
            ' AND (:superseded OR NOT EXISTS ('
            '  SELECT 1 FROM transaction_links AS l'
            '  JOIN transactions AS d ON d.transaction_id = l.detail_id'
            '  WHERE l.settlement_id = transactions.transaction_id'
            '  AND d.removed_at IS NULL))'
            ' ORDER BY period_date DESC, transaction_id'
            ' LIMIT :limit',
            {
                'removed': int(f.include_removed),
                'superseded': int(f.include_superseded),
                'since': m.day(f.since),
                'until': m.day(f.until),
                'account': f.account_id,
                'limit': -1 if f.limit is None else f.limit,
            },
        )
        return [m.to_transaction(r) for r in rows]


class _Links(_Repo):
    def add(self, link: TransactionLink) -> None:
        row = m.link_row(link)
        self._run(
            'Saving a transaction link',
            _insert('transaction_links', row, upsert_key='detail_id'),
            row,
        )
        if link.method is LinkMethod.MANUAL:
            self._run(
                'Clearing a link rejection',
                'DELETE FROM transaction_link_rejections'
                ' WHERE detail_id = ? AND settlement_id = ?',
                (link.detail_id, link.settlement_id),
            )

    def reject(
        self, detail_id: TransactionId, settlement_id: TransactionId, created_at: datetime
    ) -> None:
        self._run(
            'Saving a link rejection',
            'INSERT OR IGNORE INTO transaction_link_rejections'
            ' (detail_id, settlement_id, created_at) VALUES (?, ?, ?)',
            (detail_id, settlement_id, m.ts(created_at)),
        )

    def rejected_for(self, detail_ids: Sequence[TransactionId]) -> set[TransactionId]:
        found: set[TransactionId] = set()
        for detail_id in detail_ids:
            rows = self._run(
                'Reading link rejections',
                'SELECT settlement_id FROM transaction_link_rejections'
                ' WHERE detail_id = ?',
                (detail_id,),
            )
            found.update(TransactionId(r['settlement_id']) for r in rows)
        return found

    def remove(self, detail_id: TransactionId) -> bool:
        cur = self._run(
            'Removing a transaction link',
            'DELETE FROM transaction_links WHERE detail_id = ?',
            (detail_id,),
        )
        return cur.rowcount == 1

    def for_detail(self, detail_id: TransactionId) -> TransactionLink | None:
        row = self._run(
            'Reading a transaction link',
            'SELECT * FROM transaction_links WHERE detail_id = ?',
            (detail_id,),
        ).fetchone()
        return None if row is None else m.to_link(row)

    def for_settlement(self, settlement_id: TransactionId) -> list[TransactionLink]:
        rows = self._run(
            'Reading transaction links',
            'SELECT * FROM transaction_links WHERE settlement_id = ? ORDER BY detail_id',
            (settlement_id,),
        )
        return [m.to_link(r) for r in rows]

    def settlements_with_links(self) -> list[TransactionId]:
        rows = self._run(
            'Reading transaction links',
            'SELECT DISTINCT settlement_id FROM transaction_links ORDER BY settlement_id',
        )
        return [TransactionId(r['settlement_id']) for r in rows]


class _Categories(_Repo):
    def add(self, category: Category) -> Category:
        new_id = self._new_row(
            f'Adding category {category.name!r}',
            'categories',
            m.category_row(category),
            'category_id',
        )
        return self.get(new_id)

    def get(self, category_id: int) -> Category | None:
        row = self._run(
            'Reading a category',
            'SELECT * FROM categories WHERE category_id = ?',
            (category_id,),
        ).fetchone()
        return None if row is None else m.to_category(row)

    def by_name(self, name: str) -> Category | None:
        row = self._run(
            'Reading a category', 'SELECT * FROM categories WHERE name = ?', (name,)
        ).fetchone()
        return None if row is None else m.to_category(row)

    def list(self, *, include_archived: bool = False) -> list[Category]:
        rows = self._run(
            'Listing categories',
            'SELECT * FROM categories WHERE (? OR archived_at IS NULL)'
            ' ORDER BY name, category_id',
            (int(include_archived),),
        )
        return [m.to_category(r) for r in rows]

    def update(self, category: Category) -> None:
        cur = self._run(
            f'Updating category {category.name!r}',
            'UPDATE categories SET name = :name,'
            ' counts_toward_spend = :counts_toward_spend, archived_at = :archived_at'
            ' WHERE category_id = :category_id',
            m.category_row(category),
        )
        if cur.rowcount == 0:
            raise NotFoundError(f'No category {category.category_id}')


class _TransactionCategories(_Repo):
    def add(self, category: TransactionCategory) -> TransactionCategory:
        new_id = self._new_row(
            f'Adding transaction category {category.name!r}',
            'transaction_categories',
            m.transaction_category_row(category),
            'transaction_category_id',
        )
        return self.get(new_id)

    def get(self, transaction_category_id: int) -> TransactionCategory | None:
        row = self._run(
            'Reading a transaction category',
            'SELECT * FROM transaction_categories WHERE transaction_category_id = ?',
            (transaction_category_id,),
        ).fetchone()
        return None if row is None else m.to_transaction_category(row)

    def by_name(self, name: str) -> TransactionCategory | None:
        row = self._run(
            'Reading a transaction category',
            'SELECT * FROM transaction_categories WHERE name = ?',
            (name,),
        ).fetchone()
        return None if row is None else m.to_transaction_category(row)

    def list_for_budget(self, category_id: int) -> list[TransactionCategory]:
        rows = self._run(
            'Listing transaction categories',
            'SELECT * FROM transaction_categories'
            ' WHERE budget_category_id = ? AND archived_at IS NULL'
            ' ORDER BY name, transaction_category_id',
            (category_id,),
        )
        return [m.to_transaction_category(r) for r in rows]

    def list(self, *, include_archived: bool = False) -> list[TransactionCategory]:
        rows = self._run(
            'Listing transaction categories',
            'SELECT * FROM transaction_categories WHERE (? OR archived_at IS NULL)'
            ' ORDER BY name, transaction_category_id',
            (int(include_archived),),
        )
        return [m.to_transaction_category(r) for r in rows]

    def update(self, category: TransactionCategory) -> None:
        cur = self._run(
            f'Updating transaction category {category.name!r}',
            'UPDATE transaction_categories SET name = :name,'
            ' budget_category_id = :budget_category_id, description = :description,'
            ' archived_at = :archived_at'
            ' WHERE transaction_category_id = :transaction_category_id',
            m.transaction_category_row(category),
        )
        if cur.rowcount == 0:
            raise NotFoundError(
                f'No transaction category {category.transaction_category_id}'
            )


class _Budgets(_Repo):
    def add_version(self, budget: Budget) -> Budget:
        new_id = self._new_row(
            'Adding a budget', 'budgets', m.budget_row(budget), 'budget_id'
        )
        row = self._run(
            'Reading a budget', 'SELECT * FROM budgets WHERE budget_id = ?', (new_id,)
        ).fetchone()
        return m.to_budget(row)

    def in_effect(self, category_id: int, period: Period) -> Budget | None:
        row = self._run(
            'Reading a budget',
            'SELECT * FROM budgets WHERE category_id = ? AND effective_from <= ?'
            ' ORDER BY effective_from DESC, budget_id DESC LIMIT 1',
            (category_id, m.day(period.start)),
        ).fetchone()
        if row is None or row['cap_cents'] is None:
            return None
        return m.to_budget(row)

    def history(self, category_id: int) -> list[Budget]:
        rows = self._run(
            'Reading budget history',
            'SELECT * FROM budgets WHERE category_id = ?'
            ' ORDER BY effective_from, budget_id',
            (category_id,),
        )
        return [m.to_budget(r) for r in rows]


class _Classifications(_Repo):
    def add(self, classification: Classification) -> Classification:
        # Insert first (not current), so a bad reference fails before any other row
        # changes. Then clear the old current row before setting the new one, so the
        # one-current-per-transaction index never sees two.
        row = m.classification_row(classification) | {'is_current': 0}
        new_id = self._new_row('Classifying a transaction', 'classifications', row, 'id')
        self._run(
            'Classifying a transaction',
            'UPDATE classifications SET is_current = 0'
            ' WHERE transaction_id = ? AND is_current = 1',
            (classification.transaction_id,),
        )
        self._run(
            'Classifying a transaction',
            'UPDATE classifications SET is_current = 1 WHERE id = ?',
            (new_id,),
        )
        found = self._run(
            'Reading a classification',
            'SELECT * FROM classifications WHERE id = ?',
            (new_id,),
        ).fetchone()
        return m.to_classification(found)

    def current(self, transaction_id: TransactionId) -> Classification | None:
        row = self._run(
            'Reading a classification',
            'SELECT * FROM classifications WHERE transaction_id = ? AND is_current = 1',
            (transaction_id,),
        ).fetchone()
        return None if row is None else m.to_classification(row)

    def history(self, transaction_id: TransactionId) -> list[Classification]:
        rows = self._run(
            'Reading classifications',
            'SELECT * FROM classifications WHERE transaction_id = ? ORDER BY id',
            (transaction_id,),
        )
        return [m.to_classification(r) for r in rows]


class _Rules(_Repo):
    def add(self, rule: Rule) -> Rule:
        new_id = self._new_row('Adding a rule', 'rules', m.rule_row(rule), 'rule_id')
        return self.get(new_id)

    def get(self, rule_id: int) -> Rule | None:
        row = self._run(
            'Reading a rule', 'SELECT * FROM rules WHERE rule_id = ?', (rule_id,)
        ).fetchone()
        return None if row is None else m.to_rule(row)

    def list(self, *, include_disabled: bool = False) -> list[Rule]:
        rows = self._run(
            'Listing rules',
            'SELECT * FROM rules WHERE (? OR enabled = 1) ORDER BY priority, rule_id',
            (int(include_disabled),),
        )
        return [m.to_rule(r) for r in rows]

    def set_enabled(self, rule_id: int, enabled: bool) -> None:
        cur = self._run(
            'Updating a rule',
            'UPDATE rules SET enabled = ? WHERE rule_id = ?',
            (int(enabled), rule_id),
        )
        if cur.rowcount == 0:
            raise NotFoundError(f'No rule {rule_id}')


class _SyncCursors(_Repo):
    def get(self, item_id: ItemId) -> SyncCursor | None:
        row = self._run(
            'Reading a sync cursor',
            'SELECT * FROM sync_cursors WHERE item_id = ?',
            (item_id,),
        ).fetchone()
        return None if row is None else m.to_sync_cursor(row)

    def set(self, cursor: SyncCursor) -> None:
        row = m.sync_cursor_row(cursor)
        self._run(
            'Saving a sync cursor',
            _insert('sync_cursors', row, upsert_key='item_id'),
            row,
        )


_KEY_MATCH = (
    'kind = :kind AND period_start = :period_start AND category_id = :category_id'
    ' AND threshold = :threshold AND subject_id = :subject_id'
)


class _SentLog(_Repo):
    def claim(self, key: SentLogKey, at: datetime) -> bool:
        row = m.sent_log_key_row(key) | {'status': 'claimed', 'claimed_at': m.ts(at)}
        cur = self._run(
            'Claiming a sent-log key',
            _insert('sent_log', row) + ' ON CONFLICT DO NOTHING',
            row,
        )
        return cur.rowcount == 1

    def reclaim(self, key: SentLogKey, at: datetime, stale_before: datetime) -> bool:
        params = m.sent_log_key_row(key) | {'at': m.ts(at), 'stale': m.ts(stale_before)}
        cur = self._run(
            'Reclaiming a sent-log key',
            f'UPDATE sent_log SET claimed_at = :at WHERE {_KEY_MATCH}'
            " AND status = 'claimed' AND claimed_at < :stale",
            params,
        )
        return cur.rowcount == 1

    def mark_sent(self, key: SentLogKey, at: datetime) -> None:
        params = m.sent_log_key_row(key) | {'at': m.ts(at)}
        cur = self._run(
            'Marking a sent-log key sent',
            f"UPDATE sent_log SET status = 'sent', sent_at = :at WHERE {_KEY_MATCH}",
            params,
        )
        if cur.rowcount == 0:
            raise NotFoundError(f'Sent-log key was never claimed: {key}')

    def get(self, key: SentLogKey) -> SentLogEntry | None:
        row = self._run(
            'Reading the sent log',
            f'SELECT * FROM sent_log WHERE {_KEY_MATCH}',
            m.sent_log_key_row(key),
        ).fetchone()
        return None if row is None else m.to_sent_log_entry(row)

    def stale_claims(self, older_than: datetime) -> list[SentLogEntry]:
        rows = self._run(
            'Reading the sent log',
            "SELECT * FROM sent_log WHERE status = 'claimed' AND claimed_at < ?"
            ' ORDER BY claimed_at, id',
            (m.ts(older_than),),
        )
        return [m.to_sent_log_entry(r) for r in rows]

    def list(self, since: datetime | None = None) -> list[SentLogEntry]:
        rows = self._run(
            'Reading the sent log',
            'SELECT * FROM sent_log WHERE (:since IS NULL OR claimed_at >= :since)'
            ' ORDER BY claimed_at, id',
            {'since': m.ts(since)},
        )
        return [m.to_sent_log_entry(r) for r in rows]


class SqliteUnitOfWork:
    """One `BEGIN IMMEDIATE` transaction on its own connection, opened on entry."""

    def __init__(self, path: Path):
        self._path = path
        self._conn: sqlite3.Connection | None = None
        self.items = _Items(self)
        self.accounts = _Accounts(self)
        self.balances = _Balances(self)
        self.transactions = _Transactions(self)
        self.links = _Links(self)
        self.categories = _Categories(self)
        self.transaction_categories = _TransactionCategories(self)
        self.budgets = _Budgets(self)
        self.classifications = _Classifications(self)
        self.rules = _Rules(self)
        self.sync_cursors = _SyncCursors(self)
        self.sent_log = _SentLog(self)

    def _live_connection(self) -> sqlite3.Connection:
        if self._conn is None:
            raise RepositoryError('This unit of work has ended')
        return self._conn

    def __enter__(self) -> Self:
        conn = connect(self._path)
        try:
            with translate_errors('Starting a database transaction'):
                conn.execute('BEGIN IMMEDIATE')
        except BaseException:
            conn.close()
            raise
        self._conn = conn
        return self

    def __exit__(self, *exc: object) -> None:
        if self._conn is not None:
            conn, self._conn = self._conn, None
            try:
                conn.execute('ROLLBACK')
            finally:
                conn.close()

    def commit(self) -> None:
        conn = self._live_connection()
        with translate_errors('Committing'):
            conn.execute('COMMIT')
        self._conn = None
        conn.close()
