"""Budget-threshold and large-charge alerts, sent at most once each.

Evaluation is stateless: `evaluate_alerts` looks at the data as it is now and returns
every alert that applies; the sent log (through `send_once`) is what makes repeats
no-ops. So it is safe to evaluate after every sync, recategorization, or by hand.

- **Threshold alerts.** For each budget, the fraction of its cap spent in the period
  (pending included, refunds subtracted). Every threshold at or under that fraction
  is crossed. One alert names the highest crossed threshold and *covers* the lower
  ones, so a later drop and rise never re-announces a lower threshold. Keyed
  `(budget_threshold, period start, category, threshold)`.
- **Large-charge alerts.** A single charge whose spend is over the limit, keyed by
  its lineage, so the posted version of an alerted pending charge stays quiet.
  Charges in categories that don't count toward spend (transfers, card payments)
  never alert; charges not yet categorized do.

Only recent data alerts: transactions dated within `RECENT_DAYS` of today, and
periods that overlap that window. A newly linked Item's two years of history
therefore can't flood the inbox.
"""

import logging
from collections.abc import Callable, Iterable, Mapping, Sequence
from dataclasses import dataclass
from datetime import date, datetime, timedelta
from decimal import Decimal

from goldman.core.clock import Clock
from goldman.core.errors import NotifierError
from goldman.core.models import (
    Budget,
    Category,
    SentLogKey,
    SentStatus,
    Transaction,
)
from goldman.core.money import Money
from goldman.core.notifications import CLAIM_TTL, SendOutcome, send_once
from goldman.core.periods import (
    MONDAY,
    Period,
    PeriodKind,
    next_period,
    period_containing,
)
from goldman.core.ports import Notification, Notifier
from goldman.core.reconcile import is_superseded
from goldman.core.repositories import Database, TransactionFilter
from goldman.core.transaction_categories import (
    budget_categories_by_transaction_category,
)

log = logging.getLogger(__name__)

THRESHOLD_KIND = 'budget_threshold'
CHARGE_KIND = 'single_charge'
ALERT_KINDS = (THRESHOLD_KIND, CHARGE_KIND)
RECENT_DAYS = 7
"""How far back (in days before today) a transaction or period can still alert."""


@dataclass(frozen=True, slots=True)
class ThresholdAlert:
    """A budget's spend has reached one or more thresholds in `period`.

    `crossed` is every threshold reached, lowest first; the alert is about the last.
    `transaction` is the newest recent charge in the category, if there is one.
    """

    category: Category
    budget: Budget
    period: Period
    spent: Money
    crossed: tuple[float, ...]
    transaction: Transaction | None = None

    @property
    def cap(self) -> Money:
        assert self.budget.cap is not None
        return self.budget.cap

    @property
    def threshold(self) -> float:
        return self.crossed[-1]

    @property
    def fraction(self) -> float:
        return self.spent.cents / self.cap.cents

    @property
    def remaining(self) -> Money:
        return self.cap - self.spent

    def _key(self, threshold: float) -> SentLogKey:
        return SentLogKey(
            THRESHOLD_KIND, self.period.start, self.category.category_id, threshold
        )

    @property
    def key(self) -> SentLogKey:
        return self._key(self.threshold)

    @property
    def covers(self) -> tuple[SentLogKey, ...]:
        return tuple(self._key(t) for t in self.crossed[:-1])

    @property
    def keys(self) -> tuple[SentLogKey, ...]:
        return (self.key, *self.covers)


@dataclass(frozen=True, slots=True)
class ChargeAlert:
    """One charge over the single-charge limit. `category` is None until classified."""

    transaction: Transaction
    account_name: str
    category: Category | None
    limit: Money

    @property
    def key(self) -> SentLogKey:
        return SentLogKey(CHARGE_KIND, subject_id=self.transaction.lineage_id)

    @property
    def covers(self) -> tuple[SentLogKey, ...]:
        return ()

    @property
    def keys(self) -> tuple[SentLogKey, ...]:
        return (self.key,)


type Alert = ThresholdAlert | ChargeAlert


# --- Pure rules --------------------------------------------------------------------


def crossed_thresholds(
    spent: Money, cap: Money, thresholds: Iterable[float]
) -> tuple[float, ...]:
    """The thresholds (fractions of `cap`) that `spent` has reached, lowest first.

    Compared in exact decimal arithmetic, so $70 of $100 reaches 0.7.
    """
    return tuple(
        sorted(t for t in set(thresholds) if Decimal(str(t)) * cap.cents <= spent.cents)
    )


def is_large_charge(txn: Transaction, category: Category | None, limit: Money) -> bool:
    """True for a current charge whose spend is over `limit`, unless its category
    doesn't count toward spend. Refunds and other currencies never are."""
    if txn.removed_at is not None or txn.amount.currency != limit.currency:
        return False
    if category is not None and not category.counts_toward_spend:
        return False
    return txn.spend.cents > limit.cents


def limit_for(
    category: Category | None, default: Money, category_limits: Mapping[str, Money]
) -> Money:
    """The single-charge limit for `category`: its own, matched by name ignoring
    case, else `default`. Uncategorized charges use `default`."""
    if category is None:
        return default
    return category_limits.get(category.name.casefold(), default)


def recent_periods(
    kind: PeriodKind, today: date, week_start: int = MONDAY
) -> list[Period]:
    """The periods of `kind` that overlap the last `RECENT_DAYS` days and today."""
    period = period_containing(kind, today - timedelta(days=RECENT_DAYS), week_start)
    periods = []
    while period.start <= today:
        periods.append(period)
        period = next_period(period)
    return periods


# --- Evaluation --------------------------------------------------------------------


def _newest(
    recent: Sequence[tuple[Transaction, Category | None]],
    category_id: int | None,
    period: Period,
) -> Transaction | None:
    matching = [
        t
        for t, c in recent
        if c is not None
        and c.category_id == category_id
        and period.contains(t.period_date)
        and t.spend.cents > 0
    ]
    return max(
        matching,
        key=lambda t: (t.period_date, t.first_seen_at, t.transaction_id),
        default=None,
    )


def _threshold_alerts(
    db: Database,
    today: date,
    default_thresholds: Sequence[float],
    week_start: int,
    recent: Sequence[tuple[Transaction, Category | None]],
) -> list[ThresholdAlert]:
    analytics = db.analytics()
    alerts = []
    for kind in PeriodKind:
        for period in recent_periods(kind, today, week_start):
            for status in analytics.budget_status(period):
                assert status.budget.cap is not None
                thresholds = status.budget.thresholds or default_thresholds
                crossed = crossed_thresholds(status.spent, status.budget.cap, thresholds)
                if not crossed:
                    continue
                alerts.append(
                    ThresholdAlert(
                        status.category,
                        status.budget,
                        period,
                        status.spent,
                        crossed,
                        _newest(recent, status.category.category_id, period),
                    )
                )
    return alerts


def evaluate_alerts(
    db: Database,
    today: date,
    *,
    thresholds: Sequence[float],
    single_charge_over: Money,
    category_limits: Mapping[str, Money] | None = None,
    week_start: int = MONDAY,
) -> list[ThresholdAlert | ChargeAlert]:
    """Every alert that applies to committed data as of `today`, sent or not.

    `thresholds` are the defaults for budgets that don't set their own.
    `category_limits` maps casefolded category names to their own single-charge
    limit, replacing `single_charge_over` for charges in that category. Threshold
    alerts come first (by period kind, period, category), then charges, oldest first.
    """
    since = today - timedelta(days=RECENT_DAYS)
    with db.unit_of_work() as uow:
        budget_of = budget_categories_by_transaction_category(uow)
        accounts = {a.account_id: a.name for a in uow.accounts.list(include_retired=True)}
        recent: list[tuple[Transaction, Category | None]] = []
        with_settlements: list[tuple[Transaction, Category | None]] = []
        everything = uow.transactions.list(
            TransactionFilter(since=since, include_superseded=True)
        )
        superseded = {
            t.transaction_id for t in everything if is_superseded(uow, t.transaction_id)
        }
        detail_ids = {
            link.detail_id
            for settlement_id in superseded
            for link in uow.links.for_settlement(settlement_id)
        }
        for txn in reversed(everything):
            current = uow.classifications.current(txn.transaction_id)
            tcid = None if current is None else current.transaction_category_id
            pair = (txn, budget_of.get(tcid) if tcid is not None else None)
            with_settlements.append(pair)
            if txn.transaction_id not in superseded:
                recent.append(pair)

    alerts: list[ThresholdAlert | ChargeAlert] = []
    alerts.extend(_threshold_alerts(db, today, thresholds, week_start, recent))
    charges: dict[SentLogKey, ChargeAlert] = {}
    for txn, category in with_settlements:
        if txn.transaction_id in detail_ids:
            continue  # the charge that paid for it alerts, once

        limit = limit_for(category, single_charge_over, category_limits or {})
        if is_large_charge(txn, category, limit):
            alert = ChargeAlert(
                txn,
                accounts.get(txn.account_id, txn.account_id),
                category,
                limit,
            )
            charges[alert.key] = alert  # later (newer) lineage members win
    alerts.extend(charges.values())
    return alerts


def unsent[A: (ThresholdAlert, ChargeAlert)](
    db: Database, alerts: Iterable[A], now: datetime
) -> list[A]:
    """The alerts still to send: their key is not logged, or only claimed by a run
    that stopped more than `CLAIM_TTL` ago."""
    pending = []
    with db.unit_of_work() as uow:
        for alert in alerts:
            entry = uow.sent_log.get(alert.key)
            if entry is None or (
                entry.status is SentStatus.CLAIMED and entry.claimed_at < now - CLAIM_TTL
            ):
                pending.append(alert)
    return pending


# --- Sending -----------------------------------------------------------------------


@dataclass(frozen=True, slots=True)
class AlertRun:
    """What `send_alerts` did. `error` stopped it; `not_sent` alerts are left for
    the next run."""

    sent: list[ThresholdAlert | ChargeAlert]
    error: NotifierError | None = None
    not_sent: int = 0


def send_alerts(
    db: Database,
    notifier: Notifier,
    alerts: Sequence[ThresholdAlert | ChargeAlert],
    render: Callable[[ThresholdAlert | ChargeAlert], Notification],
    clock: Clock,
) -> AlertRun:
    """Send each alert once. Stops at the first `NotifierError` (the mail server is
    probably down); the rest are sent by a later run."""
    sent: list[ThresholdAlert | ChargeAlert] = []
    for index, alert in enumerate(alerts):
        try:
            outcome = send_once(db.unit_of_work, notifier, render(alert), clock)
        except NotifierError as e:
            log.error('Alert %s not sent: %s', alert.key, e)
            return AlertRun(sent, e, len(alerts) - index)
        if outcome is SendOutcome.SENT:
            sent.append(alert)
    return AlertRun(sent)
