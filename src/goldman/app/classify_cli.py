"""`goldman rules`, `categorize`, `review`, and `reclassify`.

These all deal in transaction categories (`utility-electric`); `goldman budget` and
`goldman txn-category` manage the budget categories they roll up into."""

import os
from collections.abc import Callable
from dataclasses import dataclass
from datetime import date
from enum import StrEnum
from typing import Annotated

import typer

from goldman.app import container
from goldman.app.config import Config
from goldman.app.output import table
from goldman.core import classification as cls
from goldman.core.clock import Clock
from goldman.core.errors import GoldmanError, InvalidAmountError
from goldman.core.models import (
    ClassificationSource,
    MatchKind,
    Rule,
    RuleField,
    RuleOrigin,
    Transaction,
    TransactionCategory,
    TransactionId,
)
from goldman.core.money import Money
from goldman.core.ports import Classifier
from goldman.core.repositories import Database, TransactionFilter, UnitOfWork
from goldman.core.transaction_categories import find_active

rules_app = typer.Typer(help='Manage classification rules.', no_args_is_help=True)


@dataclass(frozen=True, slots=True)
class Context:
    config: Config
    db: Database
    clock: Clock


def _context(ctx: typer.Context) -> Context:
    from goldman.app.cli import fail, load_or_exit

    config = load_or_exit(ctx)
    try:
        db = container.build_database(config)
    except GoldmanError as e:
        raise fail(e) from None
    return Context(config, db, container.build_clock(config))


def _run[T](ctx: typer.Context, action: Callable[[Context], T]) -> T:
    from goldman.app.cli import fail

    try:
        return action(_context(ctx))
    except GoldmanError as e:
        raise fail(e) from None


def _check_alerts(c: Context) -> None:
    """A new category choice can push a budget over a threshold; alert now, not next sync.
    Problems are printed but don't fail the command that changed the category."""
    from goldman.app.alerts_cli import check_alerts

    check_alerts(c.config, c.db, c.clock, quiet=True)


def _category(uow: UnitOfWork, name: str) -> TransactionCategory:
    return find_active(uow, name)


def _parse_amount(text: str | None, option: str) -> Money | None:
    if text is None:
        return None
    try:
        return Money.parse(text)
    except InvalidAmountError as e:
        raise typer.BadParameter(str(e), param_hint=option) from None


def _parse_date(text: str | None, option: str) -> date | None:
    if text is None:
        return None
    try:
        return date.fromisoformat(text)
    except ValueError:
        raise typer.BadParameter(
            f'{text!r} is not a date; use YYYY-MM-DD', param_hint=option
        ) from None


def _spend_text(rule: Rule) -> str:
    low = '' if rule.min_spend is None else rule.min_spend.format()
    high = '' if rule.max_spend is None else rule.max_spend.format()
    return f'{low}..{high}' if low or high else ''


# --- rules -------------------------------------------------------------------------


class FieldChoice(StrEnum):
    MERCHANT = 'merchant'
    NAME = 'name'
    PLAID_PFC = 'plaid_pfc'
    ACCOUNT = 'account'


class KindChoice(StrEnum):
    EXACT = 'exact'
    CONTAINS = 'contains'
    REGEX = 'regex'


@rules_app.command('init')
def rules_init(ctx: typer.Context) -> None:
    """Create a rule for each Plaid category that maps to a default transaction
    category."""

    def action(c: Context) -> None:
        with c.db.unit_of_work() as uow:
            created, missing = cls.init_rules(uow)
            uow.commit()
        if created:
            typer.echo(f'Created {len(created)} rules from Plaid categories')
        else:
            typer.echo('Rules from Plaid categories already exist')
        if missing:
            typer.echo(
                f'Skipped transaction categories that do not exist: {", ".join(missing)} '
                '(run goldman budget init)'
            )

    _run(ctx, action)


@rules_app.command('list')
def rules_list(
    ctx: typer.Context,
    all_: Annotated[bool, typer.Option('--all', help='Include disabled rules.')] = False,
) -> None:
    """List rules in the order they are tried."""

    def action(c: Context) -> None:
        with c.db.unit_of_work() as uow:
            names = {
                cat.transaction_category_id: cat.name
                for cat in uow.transaction_categories.list(include_archived=True)
            }
            rules = uow.rules.list(include_disabled=all_)
        if not rules:
            typer.echo('No rules')
            return
        table(
            ['ID', 'PRIORITY', 'FIELD', 'MATCH', 'PATTERN', 'SPEND', 'CATEGORY', 'ON'],
            [
                [
                    str(r.rule_id),
                    str(r.priority),
                    r.field.value,
                    r.match_kind.value,
                    r.pattern,
                    _spend_text(r),
                    names.get(r.transaction_category_id, str(r.transaction_category_id)),
                    'yes' if r.enabled else 'no',
                ]
                for r in rules
            ],
            right=(0, 1),
        )

    _run(ctx, action)


@rules_app.command('add')
def rules_add(
    ctx: typer.Context,
    field: Annotated[
        FieldChoice, typer.Argument(help='What the pattern is matched against.')
    ],
    pattern: Annotated[str, typer.Argument(help='Text to match, ignoring case.')],
    category: Annotated[str, typer.Argument(help='Transaction category name.')],
    kind: Annotated[
        KindChoice, typer.Option('--kind', help='How to match.')
    ] = KindChoice.EXACT,
    priority: Annotated[
        int, typer.Option('--priority', help='Lower is tried first.')
    ] = cls.DEFAULT_RULE_PRIORITY,
    min_spend: Annotated[
        str | None,
        typer.Option('--min', metavar='AMOUNT', help='Only spend of at least this.'),
    ] = None,
    max_spend: Annotated[
        str | None,
        typer.Option('--max', metavar='AMOUNT', help='Only spend of at most this.'),
    ] = None,
) -> None:
    """Add a rule: transactions whose FIELD matches PATTERN go to the transaction
    category CATEGORY."""
    low = _parse_amount(min_spend, '--min')
    high = _parse_amount(max_spend, '--max')

    def action(c: Context) -> None:
        with c.db.unit_of_work() as uow:
            target = _category(uow, category)
            added = cls.add_rule(
                uow,
                Rule(
                    priority=priority,
                    field=RuleField(field.value),
                    pattern=pattern,
                    match_kind=MatchKind(kind.value),
                    transaction_category_id=target.transaction_category_id,
                    created_from=RuleOrigin.USER,
                    min_spend=low,
                    max_spend=high,
                ),
            )
            uow.commit()
        typer.echo(
            f'Added rule {added.rule_id}: {field.value} {kind.value} '
            f'{pattern!r} -> {target.name}'
        )

    _run(ctx, action)


def _set_enabled(ctx: typer.Context, rule_id: int, enabled: bool) -> None:
    def action(c: Context) -> None:
        with c.db.unit_of_work() as uow:
            uow.rules.set_enabled(rule_id, enabled)
            uow.commit()
        typer.echo(f'Rule {rule_id} {"enabled" if enabled else "disabled"}')

    _run(ctx, action)


@rules_app.command('disable')
def rules_disable(ctx: typer.Context, rule_id: Annotated[int, typer.Argument()]) -> None:
    """Stop using a rule. Existing classifications stay."""
    _set_enabled(ctx, rule_id, False)


@rules_app.command('enable')
def rules_enable(ctx: typer.Context, rule_id: Annotated[int, typer.Argument()]) -> None:
    """Use a disabled rule again."""
    _set_enabled(ctx, rule_id, True)


@rules_app.command('test')
def rules_test(
    ctx: typer.Context,
    text: Annotated[str, typer.Argument(help='A merchant name to try.')],
) -> None:
    """Show which rule would match TEXT, tried as merchant, name, Plaid category, and
    account. Spend limits are ignored."""
    from goldman.core.models import AccountId
    from goldman.core.models import TransactionId as Tid

    def action(c: Context) -> None:
        probe = Transaction(
            transaction_id=Tid('probe'),
            account_id=AccountId('probe'),
            lineage_id=Tid('probe'),
            pending_transaction_id=None,
            amount=Money(-100),
            date=c.clock.today(),
            authorized_date=None,
            name=text,
            merchant_name=text,
            pfc_primary=text,
            pfc_detailed=text,
            pending=False,
            raw_json='{}',
            first_seen_at=c.clock.now(),
            updated_at=c.clock.now(),
        )
        with c.db.unit_of_work() as uow:
            names = {
                x.transaction_category_id: x.name
                for x in uow.transaction_categories.list(include_archived=True)
            }
            rules = uow.rules.list()
        for rule in rules:
            if cls.rule_matches(rule, probe, text, check_spend=False):
                target = names.get(
                    rule.transaction_category_id, rule.transaction_category_id
                )
                typer.echo(
                    f'Rule {rule.rule_id} matches: {rule.field.value} '
                    f'{rule.match_kind.value} {rule.pattern!r} -> {target}'
                )
                return
        typer.echo(f'No rule matches {text!r}')

    _run(ctx, action)


# --- categorize --------------------------------------------------------------------


def categorize(
    ctx: typer.Context,
    transaction_id: Annotated[str, typer.Argument(help='Transaction id.')],
    category: Annotated[str, typer.Argument(help='Transaction category name.')],
    rule: Annotated[
        bool, typer.Option('--rule', help='Also add a rule for this merchant.')
    ] = False,
) -> None:
    """Set a transaction's transaction category by hand. The choice is never
    overwritten."""

    def action(c: Context) -> None:
        tid = TransactionId(transaction_id)
        with c.db.unit_of_work() as uow:
            target = _category(uow, category)
            cls.correct(uow, tid, target, c.clock.now())
            txn = uow.transactions.get(tid)
            added = (
                cls.add_rule(
                    uow, cls.rule_for_correction(txn, target.transaction_category_id)
                )
                if rule
                else None
            )
            uow.commit()
        typer.echo(f'{transaction_id} -> {target.name}')
        if added is not None:
            typer.echo(
                f'Added rule {added.rule_id}: {added.field.value} {added.pattern!r} '
                f'-> {target.name}'
            )
        _check_alerts(c)

    _run(ctx, action)


# --- review ------------------------------------------------------------------------


def _describe(item: cls.ReviewItem, position: int, total: int) -> str:
    t = item.transaction
    name = t.merchant_name or t.name
    pending = ' (pending)' if t.pending else ''
    return (
        f'[{position}/{total}] {t.period_date.isoformat()}  {item.account_name}  '
        f'{t.amount.format()}  {name}{pending}'
    )


def _choose(
    categories: list[TransactionCategory], suggestion: TransactionCategory | None
) -> tuple[str, TransactionCategory | None]:
    """Prompt until the user gives a valid answer: `('accept'|'pick', category)`,
    `('skip', None)`, or `('quit', None)`."""
    hint = 'number' if suggestion is None else f'Enter = {suggestion.name}, number'
    while True:
        try:
            answer = typer.prompt(
                f'Category ({hint}, s = skip, q = quit)', default='', show_default=False
            ).strip()
        except typer.Abort:
            return 'quit', None
        if answer == '' and suggestion is not None:
            return 'accept', suggestion
        if answer.lower() == 's':
            return 'skip', None
        if answer.lower() == 'q':
            return 'quit', None
        if answer.isdigit() and 1 <= int(answer) <= len(categories):
            return 'pick', categories[int(answer) - 1]
        typer.echo(f'Enter a number from 1 to {len(categories)}, s, or q.')


def _offer_rule(txn: Transaction, category: TransactionCategory) -> Rule | None:
    """Ask whether to make a rule from a manual pick; returns the rule to add."""
    proposed = cls.rule_for_correction(txn, category.transaction_category_id)
    question = (
        f'Create a rule? {proposed.field.value} = {proposed.pattern!r} '
        f'-> {category.name} [y/N/e(dit)]'
    )
    try:
        answer = typer.prompt(question, default='n', show_default=False).strip().lower()
    except typer.Abort:
        return None
    if answer in ('y', 'yes'):
        return proposed
    if answer in ('e', 'edit'):
        from dataclasses import replace

        pattern = typer.prompt('Pattern', default=proposed.pattern).strip()
        kind = (
            typer.prompt('Match (exact/contains/regex)', default='exact').strip().lower()
        )
        try:
            return replace(proposed, pattern=pattern, match_kind=MatchKind(kind))
        except ValueError:
            typer.echo(f'{kind!r} is not exact, contains, or regex; no rule made.')
    return None


def _print_queue(queue: list[cls.ReviewItem]) -> None:
    table(
        ['DATE', 'ACCOUNT', 'AMOUNT', 'DESCRIPTION', 'SUGGESTION', 'ID'],
        [
            [
                q.transaction.period_date.isoformat(),
                q.account_name,
                q.transaction.amount.format(),
                q.transaction.merchant_name or q.transaction.name,
                '' if q.suggestion is None else q.suggestion.name,
                q.transaction.transaction_id,
            ]
            for q in queue
        ],
        right=(2,),
    )


def review(
    ctx: typer.Context,
    interactive: Annotated[
        bool | None,
        typer.Option(
            '--interactive/--list',
            help='Walk the queue, or just print it (default: walk it on a terminal).',
            show_default=False,
        ),
    ] = None,
) -> None:
    """Give a transaction category to each transaction that has none, oldest first."""
    import sys

    walk = sys.stdin.isatty() if interactive is None else interactive

    def action(c: Context) -> None:
        with c.db.unit_of_work() as uow:
            queue = cls.review_queue(uow)
            categories = uow.transaction_categories.list()
        if not queue:
            typer.echo('Nothing to review')
            return
        if not walk:
            _print_queue(queue)
            return
        _walk(c, queue, categories)

    _run(ctx, action)


def _walk(
    c: Context, queue: list[cls.ReviewItem], categories: list[TransactionCategory]
) -> None:
    typer.echo('Categories:')
    for n, cat in enumerate(categories, 1):
        typer.echo(f'  {n:>2}  {cat.name}')
    done = skipped = 0
    for position, item in enumerate(queue, 1):
        tid = item.transaction.transaction_id
        with c.db.unit_of_work() as uow:  # an earlier rule may have classified it
            current = uow.classifications.current(tid)
        if current is not None and current.transaction_category_id is not None:
            continue
        typer.echo('\n' + _describe(item, position, len(queue)))
        action, chosen = _choose(categories, item.suggestion)
        if action == 'quit':
            break
        if action == 'skip' or chosen is None:
            skipped += 1
            continue
        proposed = _offer_rule(item.transaction, chosen) if action == 'pick' else None
        with c.db.unit_of_work() as uow:
            cls.correct(uow, tid, chosen, c.clock.now())
            if proposed is not None:
                try:
                    added = cls.add_rule(uow, proposed)
                except GoldmanError as e:
                    typer.echo(f'Rule not added: {e}')
                    added = None
            uow.commit()
        done += 1
        if proposed is not None and added is not None:
            rest = [q.transaction.transaction_id for q in queue[position:]]
            summary = cls.classify_transactions(
                c.db,
                rest,
                None,
                c.clock,
                c.config.classification.min_confidence,
                redo={ClassificationSource.JEV},
            )
            typer.echo(f'Added rule {added.rule_id}; it categorized {summary.rule} more')
    typer.echo(f'\nReviewed: {done} categorized, {skipped} skipped')
    if done:
        _check_alerts(c)


# --- reclassify --------------------------------------------------------------------


class RedoSource(StrEnum):
    RULE = 'rule'
    JEV = 'jev'


def reclassify(
    ctx: typer.Context,
    since: Annotated[
        str | None,
        typer.Option('--since', metavar='YYYY-MM-DD', help='From this day on.'),
    ] = None,
    source: Annotated[
        RedoSource | None,
        typer.Option('--source', help='Only redo classifications from this source.'),
    ] = None,
) -> None:
    """Run the rules and Jev again over automatic classifications (useful after
    adding rules). Manual and inherited choices stay.

    Logs one line per transaction unless --log-level says otherwise."""
    from goldman.app.cli import log_level_is_default
    from goldman.app.logging import configure_logging

    if log_level_is_default(ctx):
        configure_logging('WARNING', goldman_level='INFO')
    start = _parse_date(since, '--since')
    redo = (
        {ClassificationSource(source.value)}
        if source
        else {ClassificationSource.RULE, ClassificationSource.JEV}
    )

    def action(c: Context) -> None:
        with c.db.unit_of_work() as uow:
            ids = [
                t.transaction_id
                for t in uow.transactions.list(TransactionFilter(since=start))
            ]
        classifier: Classifier | None = container.build_classifier(c.config, os.environ)
        summary = cls.classify_transactions(
            c.db,
            ids,
            classifier,
            c.clock,
            c.config.classification.min_confidence,
            redo=redo,
        )
        typer.echo(summary.describe())
        _check_alerts(c)

    _run(ctx, action)
