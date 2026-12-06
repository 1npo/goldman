from dataclasses import replace
from datetime import date, timedelta

import pytest

from goldman.core.alerts import (
    CHARGE_KIND,
    RECENT_DAYS,
    THRESHOLD_KIND,
    ChargeAlert,
    ThresholdAlert,
    crossed_thresholds,
    evaluate_alerts,
    is_large_charge,
    limit_for,
    recent_periods,
    send_alerts,
    unsent,
)
from goldman.core.errors import NotifierError
from goldman.core.models import (
    Budget,
    Category,
    Classification,
    ClassificationSource,
    LinkMethod,
    SentLogKey,
    TransactionCategory,
    TransactionId,
    TransactionLink,
)
from goldman.core.money import Money
from goldman.core.notifications import CLAIM_TTL
from goldman.core.periods import Period, PeriodKind, period_containing
from goldman.core.ports import Notification
from tests import builders
from tests.fakes.clock import FixedClock
from tests.fakes.notifier import FakeNotifier
from tests.fakes.repositories import InMemoryDatabase
from tests.helpers import add_category

TODAY = date(2026, 11, 22)
NOV = period_containing(PeriodKind.MONTH, TODAY)
THRESHOLDS = (0.5, 0.8, 1.0)
LIMIT = Money(25000)


def _money(text: str) -> Money:
    return Money.parse(text)


class _World:
    """A database with groceries ($600/month budget), dining, and transfers."""

    def __init__(self) -> None:
        self.db = InMemoryDatabase()
        with self.db.unit_of_work() as uow:
            uow.items.upsert(builders.item())
            uow.accounts.upsert(builders.account())
            self.groceries, self.groceries_txn = add_category(uow, 'groceries')
            self.dining, self.dining_txn = add_category(uow, 'dining')
            self.transfers, self.transfers_txn = add_category(
                uow, 'transfers', counts_toward_spend=False
            )
            self.produce = uow.transaction_categories.add(
                TransactionCategory('produce', self.groceries.category_id)
            )
            self._txn_of = {
                c.category_id: t
                for c, t in (
                    (self.groceries, self.groceries_txn),
                    (self.dining, self.dining_txn),
                    (self.transfers, self.transfers_txn),
                )
            }
            uow.budgets.add_version(
                Budget(
                    self.groceries.category_id,
                    PeriodKind.MONTH,
                    _money('600'),
                    date(2026, 1, 1),
                )
            )
            uow.commit()

    def spend(
        self,
        txn_id: str,
        amount: str,
        category: Category | TransactionCategory | None,
        on: date = date(2026, 11, 20),
        **changes,
    ) -> None:
        with self.db.unit_of_work() as uow:
            uow.transactions.upsert(
                builders.transaction(txn_id, spend=amount, on=on, **changes)
            )
            if category is not None:
                if isinstance(category, Category):
                    category = self._txn_of[category.category_id]
                uow.classifications.add(
                    Classification(
                        TransactionId(txn_id),
                        category.transaction_category_id,
                        ClassificationSource.RULE,
                        builders.T0,
                    )
                )
            uow.commit()

    def budget(self, cap: str, effective: date, **changes) -> None:
        with self.db.unit_of_work() as uow:
            uow.budgets.add_version(
                Budget(
                    self.groceries.category_id,
                    PeriodKind.MONTH,
                    _money(cap),
                    effective,
                    **changes,
                )
            )
            uow.commit()

    def remove(self, txn_id: str) -> None:
        with self.db.unit_of_work() as uow:
            uow.transactions.mark_removed(TransactionId(txn_id), builders.T0)
            uow.commit()

    def evaluate(self, today: date = TODAY, **options):
        settings = {'thresholds': THRESHOLDS, 'single_charge_over': LIMIT} | options
        return evaluate_alerts(self.db, today, **settings)

    def thresholds(self, **options) -> list[ThresholdAlert]:
        return [a for a in self.evaluate(**options) if isinstance(a, ThresholdAlert)]

    def charges(self, **options) -> list[ChargeAlert]:
        return [a for a in self.evaluate(**options) if isinstance(a, ChargeAlert)]

    def mark_sent(self, *alerts) -> None:
        with self.db.unit_of_work() as uow:
            for alert in alerts:
                for key in alert.keys:
                    uow.sent_log.claim(key, builders.T0)
                    uow.sent_log.mark_sent(key, builders.T0)
            uow.commit()


def _render(alert) -> Notification:
    return Notification(alert.key.kind, 'text', 'html', alert.key, alert.covers)


@pytest.fixture
def world() -> _World:
    return _World()


class TestCrossedThresholds:
    @pytest.mark.parametrize(
        ('spent', 'expected'),
        [
            ('0', ()),
            ('299.99', ()),
            ('300', (0.5,)),
            ('479.99', (0.5,)),
            ('480', (0.5, 0.8)),
            ('600', (0.5, 0.8, 1.0)),
            ('900', (0.5, 0.8, 1.0)),
            ('-50', ()),
        ],
        ids=[
            'nothing',
            'just under',
            'exactly half',
            'between',
            'exactly 80',
            'exactly cap',
            'over',
            'refunds',
        ],
    )
    def test_cases_return_expected(self, spent, expected):
        result = crossed_thresholds(_money(spent), _money('600'), THRESHOLDS)

        assert result == expected

    def test_unsorted_duplicates_are_sorted_and_deduped(self):
        result = crossed_thresholds(_money('600'), _money('600'), (1.0, 0.5, 0.5))

        assert result == (0.5, 1.0)

    def test_exact_decimal_threshold_is_not_lost_to_float_rounding(self):
        result = crossed_thresholds(_money('70'), _money('100'), (0.7,))

        assert result == (0.7,)


class TestIsLargeCharge:
    def test_over_the_limit_is_large(self):
        txn = builders.transaction(spend='250.01')

        assert is_large_charge(txn, None, LIMIT)

    def test_exactly_the_limit_is_not_large(self):
        txn = builders.transaction(spend='250.00')

        assert not is_large_charge(txn, None, LIMIT)

    def test_refund_is_never_large(self):
        txn = builders.transaction(amount=Money(90000))

        assert not is_large_charge(txn, None, LIMIT)

    def test_category_that_does_not_count_toward_spend_is_ignored(self):
        txn = builders.transaction(spend='900')
        transfers = Category('transfers', counts_toward_spend=False)

        assert not is_large_charge(txn, transfers, LIMIT)

    def test_other_currency_is_ignored(self):
        txn = builders.transaction(amount=Money(-90000, 'EUR'))

        assert not is_large_charge(txn, None, LIMIT)

    def test_removed_transaction_is_ignored(self):
        txn = builders.transaction(spend='900', removed_at=builders.T0)

        assert not is_large_charge(txn, None, LIMIT)


class TestRecentPeriods:
    def test_month_early_in_the_month_includes_the_previous_month(self):
        periods = recent_periods(PeriodKind.MONTH, date(2026, 12, 3))

        assert [p.label for p in periods] == ['2026-11', '2026-12']

    def test_month_late_in_the_month_is_only_the_current_one(self):
        periods = recent_periods(PeriodKind.MONTH, TODAY)

        assert [p.label for p in periods] == ['2026-11']

    def test_days_cover_the_window_and_today(self):
        periods = recent_periods(PeriodKind.DAY, TODAY)

        assert len(periods) == RECENT_DAYS + 1
        assert periods[-1].start == TODAY


class TestThresholdKeys:
    def test_key_names_the_highest_threshold_and_covers_the_rest(self, world):
        world.spend('g1', '500', world.groceries)

        [alert] = world.thresholds()

        assert alert.key == SentLogKey(
            THRESHOLD_KIND, NOV.start, world.groceries.category_id, 0.8
        )
        assert alert.covers == (
            SentLogKey(THRESHOLD_KIND, NOV.start, world.groceries.category_id, 0.5),
        )


class TestEvaluateAlertsThresholds:
    def test_spend_under_every_threshold_gives_no_alert(self, world):
        world.spend('g1', '100', world.groceries)

        assert world.thresholds() == []

    def test_exactly_at_a_threshold_alerts(self, world):
        world.spend('g1', '300', world.groceries)

        [alert] = world.thresholds()

        assert (alert.threshold, alert.crossed) == (0.5, (0.5,))
        assert alert.fraction == 0.5

    def test_crossing_two_at_once_names_the_highest(self, world):
        world.spend('g1', '100', world.groceries)
        world.spend('g2', '400', world.groceries)

        [alert] = world.thresholds()

        assert alert.crossed == (0.5, 0.8)
        assert alert.threshold == 0.8

    def test_transaction_categories_under_one_budget_alert_once_together(self, world):
        world.spend('g1', '200', world.groceries_txn)
        world.spend('g2', '150', world.produce)

        [alert] = world.thresholds()

        assert alert.category == world.groceries
        assert alert.spent == _money('350')
        assert alert.threshold == 0.5

    def test_pending_spend_counts(self, world):
        world.spend('p1', '320', world.groceries, pending=True)

        [alert] = world.thresholds()

        assert alert.threshold == 0.5

    def test_trigger_is_the_newest_transaction_in_the_category(self, world):
        world.spend('g1', '200', world.groceries, on=date(2026, 11, 3))
        world.spend('g2', '150', world.groceries, on=date(2026, 11, 19))
        world.spend('d1', '20', world.dining, on=date(2026, 11, 21))

        [alert] = world.thresholds()

        assert alert.transaction.transaction_id == 'g2'

    def test_unclassified_spend_does_not_count(self, world):
        world.spend('u1', '500', None)

        assert world.thresholds() == []

    def test_per_budget_thresholds_replace_the_default(self, world):
        world.budget('600', date(2026, 11, 1), thresholds=(0.25,))
        world.spend('g1', '200', world.groceries)

        [alert] = world.thresholds()

        assert alert.crossed == (0.25,)

    def test_budget_changed_mid_period_uses_the_version_from_period_start(self, world):
        world.budget('100', date(2026, 11, 15))
        world.spend('g1', '350', world.groceries)

        [alert] = world.thresholds()

        assert alert.budget.cap == _money('600')
        assert alert.threshold == 0.5

    def test_budget_changed_from_period_start_uses_the_new_cap(self, world):
        world.budget('100', date(2026, 11, 1))
        world.spend('g1', '90', world.groceries)

        [alert] = world.thresholds()

        assert alert.crossed == (0.5, 0.8)

    def test_previous_month_is_checked_early_in_the_month(self, world):
        world.spend('g1', '600', world.groceries, on=date(2026, 11, 30))

        [alert] = world.thresholds(today=date(2026, 12, 2))

        assert alert.period == NOV
        assert alert.threshold == 1.0

    def test_older_periods_are_not_checked(self, world):
        world.spend('g1', '600', world.groceries, on=date(2026, 10, 30))

        assert world.thresholds() == []


class TestEvaluateAlertsLinked:
    def _link(self, world, detail, settlement):
        with world.db.unit_of_work() as uow:
            uow.links.add(
                TransactionLink(
                    TransactionId(detail),
                    TransactionId(settlement),
                    LinkMethod.AUTO,
                    builders.T0,
                )
            )
            uow.commit()

    def test_linked_charge_alerts_once_not_also_for_its_detail(self, world):
        world.spend('charge', '300', None)
        world.spend('line', '300', None)
        self._link(world, 'line', 'charge')

        alerts = world.charges()

        assert [a.transaction.transaction_id for a in alerts] == ['charge']

    def test_unlinked_large_detail_still_alerts(self, world):
        world.spend('line', '300', None)

        assert [a.transaction.transaction_id for a in world.charges()] == ['line']

    def test_linked_charge_does_not_count_toward_a_threshold(self, world):
        world.spend('charge', '320', world.groceries)
        world.spend('line', '10', world.groceries)
        self._link(world, 'line', 'charge')

        assert world.thresholds() == []


class TestEvaluateAlertsSequences:
    """The sent log is what makes repeats no-ops; these walk a few steps."""

    def _pending(self, world: _World) -> list[ThresholdAlert]:
        return [a for a in world.thresholds() if not _was_sent(world, a)]

    def test_already_sent_threshold_is_not_pending(self, world):
        world.spend('g1', '320', world.groceries)
        world.mark_sent(*world.thresholds())

        assert self._pending(world) == []

    def test_pending_then_posted_higher_alerts_only_the_new_threshold(self, world):
        world.spend('p1', '320', world.groceries, pending=True)
        world.mark_sent(*world.thresholds())
        world.remove('p1')
        world.spend('t1', '500', world.groceries, pending_transaction_id='p1')

        [alert] = self._pending(world)

        assert alert.threshold == 0.8

    def test_pending_then_posted_lower_sends_nothing_more(self, world):
        world.spend('p1', '320', world.groceries, pending=True)
        world.mark_sent(*world.thresholds())
        world.remove('p1')
        world.spend('t1', '310', world.groceries)

        assert self._pending(world) == []

    def test_refund_then_new_spend_does_not_repeat_a_covered_threshold(self, world):
        world.spend('g1', '500', world.groceries)
        world.mark_sent(*world.thresholds())
        world.spend('r1', '-200', world.groceries)

        assert self._pending(world) == []

    def test_recategorized_away_leaves_old_category_without_alert(self, world):
        world.spend('g1', '500', world.groceries)
        world.mark_sent(*world.thresholds())
        with world.db.unit_of_work() as uow:
            uow.classifications.add(
                Classification(
                    TransactionId('g1'),
                    world.dining_txn.transaction_category_id,
                    ClassificationSource.MANUAL,
                    builders.T0,
                )
            )
            uow.commit()

        assert world.thresholds() == []

    def test_recategorized_into_a_budget_alerts(self, world):
        world.spend('d1', '500', world.dining)
        assert world.thresholds() == []
        with world.db.unit_of_work() as uow:
            uow.classifications.add(
                Classification(
                    TransactionId('d1'),
                    world.groceries_txn.transaction_category_id,
                    ClassificationSource.MANUAL,
                    builders.T0,
                )
            )
            uow.commit()

        [alert] = world.thresholds()

        assert alert.threshold == 0.8


def _was_sent(world: _World, alert) -> bool:
    with world.db.unit_of_work() as uow:
        return uow.sent_log.get(alert.key) is not None


class TestEvaluateAlertsCharges:
    def test_large_recent_charge_alerts_once_per_lineage(self, world):
        world.spend('t1', '300', world.dining)

        [alert] = world.charges()

        assert alert.key == SentLogKey(CHARGE_KIND, subject_id='t1')
        assert alert.category == world.dining
        assert alert.account_name == 'Plaid Checking'

    def test_unclassified_charge_alerts(self, world):
        world.spend('t1', '300', None)

        [alert] = world.charges()

        assert alert.category is None

    def test_transfer_does_not_alert(self, world):
        world.spend('t1', '3000', world.transfers)

        assert world.charges() == []

    def test_posted_version_shares_the_pending_key(self, world):
        world.spend('p1', '300', None, pending=True)
        [pending] = world.charges()
        world.remove('p1')
        world.spend(
            't1',
            '320',
            None,
            pending_transaction_id='p1',
            lineage_id=TransactionId('p1'),
        )

        [posted] = world.charges()

        assert posted.key == pending.key
        assert posted.transaction.transaction_id == 't1'

    def test_charge_older_than_the_window_is_ignored(self, world):
        world.spend('t1', '300', None, on=TODAY - timedelta(days=RECENT_DAYS + 1))

        assert world.charges() == []

    def test_charge_at_the_window_edge_alerts(self, world):
        world.spend('t1', '300', None, on=TODAY - timedelta(days=RECENT_DAYS))

        assert len(world.charges()) == 1


class TestLimitFor:
    def test_category_with_its_own_limit_uses_it(self):
        limits = {'dining': Money(5000)}

        assert limit_for(Category('dining'), LIMIT, limits) == Money(5000)

    def test_match_ignores_case(self):
        limits = {'eating out': Money(5000)}

        assert limit_for(Category('Eating OUT'), LIMIT, limits) == Money(5000)

    def test_category_without_a_limit_uses_the_default(self):
        assert limit_for(Category('Rent'), LIMIT, {'dining': Money(5000)}) == LIMIT

    def test_uncategorized_uses_the_default(self):
        assert limit_for(None, LIMIT, {'dining': Money(5000)}) == LIMIT


class TestEvaluateAlertsCategoryLimits:
    def test_lower_category_limit_alerts_a_smaller_charge(self, world):
        world.spend('t1', '60', world.dining)

        [alert] = world.charges(category_limits={'dining': Money(5000)})

        assert alert.limit == Money(5000)

    def test_higher_category_limit_suppresses_the_global_alert(self, world):
        world.spend('t1', '300', world.groceries)

        assert world.charges(category_limits={'groceries': Money(50000)}) == []

    def test_other_categories_keep_the_global_limit(self, world):
        world.spend('t1', '60', world.groceries)
        world.spend('t2', '300', None)

        [alert] = world.charges(category_limits={'dining': Money(5000)})

        assert alert.transaction.transaction_id == 't2'
        assert alert.limit == LIMIT

    def test_key_ignores_the_limit(self, world):
        world.spend('t1', '300', world.dining)
        [plain] = world.charges()

        [limited] = world.charges(category_limits={'dining': Money(1000)})

        assert limited.key == plain.key


class TestUnsent:
    def test_sent_alert_is_dropped(self, world):
        world.spend('t1', '300', None)
        alerts = world.evaluate()
        world.mark_sent(*alerts)

        assert unsent(world.db, alerts, builders.T0) == []

    def test_fresh_claim_is_dropped_but_a_stale_one_kept(self, world):
        world.spend('t1', '300', None)
        alerts = world.evaluate()
        with world.db.unit_of_work() as uow:
            uow.sent_log.claim(alerts[0].key, builders.T0)
            uow.commit()

        fresh = unsent(world.db, alerts, builders.T0)
        stale = unsent(world.db, alerts, builders.T0 + CLAIM_TTL + timedelta(seconds=1))

        assert (fresh, stale) == ([], alerts)


class TestSendAlerts:
    def test_sends_each_and_logs_every_key(self, world):
        world.spend('g1', '250', world.groceries)
        world.spend('g2', '250', world.groceries)
        world.spend('t1', '300', None)
        alerts = world.evaluate()
        notifier = FakeNotifier()

        run = send_alerts(world.db, notifier, alerts, _render, FixedClock(builders.T0))

        assert run.sent == alerts
        assert run.error is None
        assert len(notifier.sent) == 2
        assert unsent(world.db, world.evaluate(), builders.T0) == []

    def test_second_run_sends_nothing(self, world):
        world.spend('t1', '300', None)
        clock = FixedClock(builders.T0)
        send_alerts(world.db, FakeNotifier(), world.evaluate(), _render, clock)
        notifier = FakeNotifier()

        run = send_alerts(world.db, notifier, world.evaluate(), _render, clock)

        assert (run.sent, notifier.sent) == ([], [])

    def test_failure_stops_and_reports_the_error(self, world):
        world.spend('t1', '300', None)
        world.spend('t2', '400', None)
        error = NotifierError('bridge down')

        run = send_alerts(
            world.db,
            FakeNotifier(fail_with=error),
            world.evaluate(),
            _render,
            FixedClock(builders.T0),
        )

        assert run.sent == []
        assert run.error is error
        assert run.not_sent == 2


class TestThresholdAlertProperties:
    def test_remaining_is_cap_minus_spent(self):
        budget = Budget(1, PeriodKind.MONTH, _money('600'), date(2026, 1, 1))
        alert = ThresholdAlert(
            Category('groceries', category_id=1),
            budget,
            Period(PeriodKind.MONTH, NOV.start, NOV.end),
            _money('650'),
            (0.5, 0.8, 1.0),
        )

        assert alert.remaining == _money('-50')
        assert replace(alert, spent=_money('300')).fraction == 0.5
