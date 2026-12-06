"""`goldman sync` and `goldman transactions`."""

import os
from collections.abc import Sequence
from datetime import date
from typing import Annotated

import typer

from goldman.adapters.token_store import TokenEntry
from goldman.app import container
from goldman.app.alerts_cli import AlertCheck, check_alerts
from goldman.app.config import Config
from goldman.app.output import table
from goldman.core.classification import ClassifySummary, classify_transactions
from goldman.core.errors import GoldmanError, ItemLoginRequiredError, PlaidError
from goldman.core.models import Account, ItemId, Transaction
from goldman.core.reconcile import reconcile_database
from goldman.core.repositories import Database, TransactionFilter, UnitOfWork
from goldman.core.sync import ItemOutcome, LinkedItem, SyncResult, sync_items

REFRESH_REFUSED = (
    '--refresh calls Plaid /transactions/refresh, a separately billed add-on. '
    'Set plaid.refresh_enabled = true in config.toml to allow it.'
)


def _config(ctx: typer.Context) -> Config:
    from goldman.app.cli import load_or_exit

    return load_or_exit(ctx)


def _fail(message: str) -> typer.Exit:
    typer.echo(f'error: {message}', err=True)
    return typer.Exit(1)


def linked_item(entry: TokenEntry) -> LinkedItem:
    return LinkedItem(
        item_id=ItemId(entry.item_id),
        access_token=entry.access_token,
        institution_id=entry.institution_id,
        institution_name=entry.institution_name,
        replaces=tuple(ItemId(i) for i in entry.replaces),
    )


def _summary(outcome: ItemOutcome) -> str:
    label = outcome.item.label
    if isinstance(outcome.error, ItemLoginRequiredError):
        return f'{label}: needs a new login; run goldman link and choose Fix login'
    if outcome.error is not None:
        return f'{label}: failed: {outcome.error}'
    r = outcome.result
    assert r is not None
    return f'{label}: +{r.added} ~{r.modified} -{r.removed}'


def sync(
    ctx: typer.Context,
    item_id: Annotated[
        str | None,
        typer.Option('--item', metavar='ITEM_ID', help='Sync only this Item.'),
    ] = None,
    refresh: Annotated[
        bool,
        typer.Option(
            '--refresh',
            help='Ask Plaid to fetch new data first (paid add-on; needs '
            'plaid.refresh_enabled).',
        ),
    ] = False,
) -> None:
    """Fetch new, changed, and removed transactions for every linked Item."""
    config = _config(ctx)
    environment = config.plaid.environment
    if refresh and not config.plaid.refresh_enabled:
        raise _fail(REFRESH_REFUSED)
    try:
        entries = container.build_token_store(config, os.environ).items(environment)
    except GoldmanError as e:
        raise _fail(str(e)) from None
    if item_id is not None:
        entries = [e for e in entries if e.item_id == item_id]
        if not entries:
            raise _fail(f'No linked Item {item_id} in the {environment} environment')
    if not entries:
        typer.echo(
            f'No linked Items for the {environment} environment; '
            'run goldman link to add one.'
        )
        return
    try:
        gateway = container.build_plaid_gateway(config, os.environ)
        db = container.build_database(config)
    except GoldmanError as e:
        raise _fail(str(e)) from None
    items = [linked_item(e) for e in entries]
    failed = False
    if refresh:
        for item in items:
            try:
                gateway.refresh_transactions(item.access_token)
            except PlaidError as e:
                typer.echo(f'error: {item.label}: refresh failed: {e}', err=True)
                failed = True
    try:
        outcomes = sync_items(
            db.unit_of_work, gateway, items, container.build_clock(config)
        )
    except GoldmanError as e:
        raise _fail(str(e)) from None
    for outcome in outcomes:
        typer.echo(_summary(outcome))
    _classify_synced_cli(config, db, outcomes)
    try:
        alerts = check_alerts(config, db, container.build_clock(config), quiet=True)
    except GoldmanError as e:
        raise _fail(f'checking alerts failed: {e}') from None
    if alerts is AlertCheck.FAILED:
        failed = True
    if failed or not all(o.ok for o in outcomes):
        raise typer.Exit(1)


def classify_synced(
    config: Config, db: Database, results: Sequence[SyncResult]
) -> ClassifySummary | None:
    """Link new charges to the order lines that explain them, then classify what syncs
    added or changed (those not yet classified; a linked charge is skipped). None when
    there was nothing to classify. Raises `GoldmanError`."""
    reconcile_database(db, container.build_clock(config))
    ids = [
        tid
        for r in results
        for tid in (*r.new_transaction_ids, *r.modified_transaction_ids)
    ]
    if not ids:
        return None
    return classify_transactions(
        db,
        ids,
        container.build_classifier(config, os.environ),
        container.build_clock(config),
        config.classification.min_confidence,
    )


def _classify_synced_cli(
    config: Config, db: Database, outcomes: Sequence[ItemOutcome]
) -> None:
    results = [o.result for o in outcomes if o.result is not None]
    try:
        summary = classify_synced(config, db, results)
    except GoldmanError as e:
        raise _fail(f'classifying failed: {e}') from None
    if summary is not None and summary.total:
        typer.echo(summary.describe())


def _parse_date(text: str | None) -> date | None:
    if text is None:
        return None
    try:
        return date.fromisoformat(text)
    except ValueError:
        raise typer.BadParameter(
            f'{text!r} is not a date; use YYYY-MM-DD', param_hint='--since'
        ) from None


def _find_account(uow: UnitOfWork, text: str) -> Account:
    accounts = uow.accounts.list(include_retired=True)
    by_id = [a for a in accounts if a.account_id == text]
    matches = by_id or [a for a in accounts if a.name.casefold() == text.casefold()]
    if not matches:
        raise _fail(f'No account named {text!r}')
    if len(matches) > 1:
        ids = ', '.join(a.account_id for a in matches)
        raise _fail(f'{len(matches)} accounts are named {text!r}; use an id: {ids}')
    return matches[0]


def transactions(
    ctx: typer.Context,
    since: Annotated[
        str | None,
        typer.Option('--since', metavar='YYYY-MM-DD', help='From this day on.'),
    ] = None,
    account: Annotated[
        str | None,
        typer.Option('--account', metavar='NAME', help='Account name or id.'),
    ] = None,
    limit: Annotated[
        int, typer.Option('--limit', min=1, help='Show at most this many.')
    ] = 20,
) -> None:
    """List stored transactions, newest first. Purchases are negative."""
    start = _parse_date(since)
    config = _config(ctx)
    try:
        db = container.build_database(config)
        with db.unit_of_work() as uow:
            account_id = (
                None if account is None else _find_account(uow, account).account_id
            )
            found = uow.transactions.list(
                TransactionFilter(since=start, account_id=account_id, limit=limit)
            )
            rows = _rows(uow, found)
    except GoldmanError as e:
        raise _fail(str(e)) from None
    if not rows:
        typer.echo('No transactions')
        return
    table(
        ['DATE', 'ACCOUNT', 'AMOUNT', 'DESCRIPTION', 'CATEGORY', 'PENDING'],
        rows,
        right=(2,),
    )


def _rows(uow: UnitOfWork, found: Sequence[Transaction]) -> list[list[str]]:
    accounts = {a.account_id: a.name for a in uow.accounts.list(include_retired=True)}
    categories = {
        c.transaction_category_id: c.name
        for c in uow.transaction_categories.list(include_archived=True)
    }
    rows = []
    for t in found:
        current = uow.classifications.current(t.transaction_id)
        category_id = None if current is None else current.transaction_category_id
        rows.append(
            [
                t.period_date.isoformat(),
                accounts.get(t.account_id, t.account_id),
                t.amount.format(),
                t.merchant_name or t.name,
                '' if category_id is None else categories[category_id],
                'yes' if t.pending else '',
            ]
        )
    return rows
