from datetime import timedelta

import pytest

from goldman.core.errors import NotFoundError
from goldman.core.models import (
    Classification,
    ClassificationSource,
    MatchKind,
    Rule,
    RuleField,
    RuleOrigin,
    TransactionId,
)
from goldman.core.money import Money
from tests import builders
from tests.builders import T0
from tests.helpers import add_category

TXN = TransactionId('txn-1')


@pytest.fixture
def uow(db):
    with db.unit_of_work() as uow:
        uow.items.upsert(builders.item())
        uow.accounts.upsert(builders.account())
        uow.transactions.upsert(builders.transaction('txn-1'))
        yield uow


@pytest.fixture
def groceries(uow) -> int:
    return add_category(uow, 'groceries')[1].transaction_category_id


def rule(category_id: int, priority: int = 10, **changes) -> Rule:
    base = dict(
        priority=priority,
        field=RuleField.MERCHANT,
        pattern="Trader Joe's",
        match_kind=MatchKind.EXACT,
        transaction_category_id=category_id,
        created_from=RuleOrigin.USER,
    )
    return Rule(**(base | changes))


class TestClassificationRepositoryAdd:
    def test_first_classification_becomes_current(self, uow, groceries):
        added = uow.classifications.add(
            Classification(
                TXN, groceries, ClassificationSource.JEV, T0, 0.93, model='jev-latest'
            )
        )

        assert added.classification_id is not None
        assert added.is_current is True
        assert uow.classifications.current(TXN) == added

    def test_new_one_replaces_current_and_keeps_history(self, uow, groceries):
        first = uow.classifications.add(
            Classification(TXN, None, ClassificationSource.JEV, T0, 0.4)
        )
        second = uow.classifications.add(
            Classification(
                TXN, groceries, ClassificationSource.MANUAL, T0 + timedelta(hours=1)
            )
        )

        assert uow.classifications.current(TXN) == second
        assert uow.classifications.history(TXN) == [
            Classification(
                TXN,
                None,
                ClassificationSource.JEV,
                T0,
                0.4,
                is_current=False,
                classification_id=first.classification_id,
            ),
            second,
        ]

    def test_is_current_false_on_input_is_ignored(self, uow, groceries):
        added = uow.classifications.add(
            Classification(
                TXN, groceries, ClassificationSource.RULE, T0, is_current=False
            )
        )

        assert uow.classifications.current(TXN) == added

    def test_records_the_rule_that_matched(self, uow, groceries):
        r = uow.rules.add(rule(groceries))

        added = uow.classifications.add(
            Classification(
                TXN, groceries, ClassificationSource.RULE, T0, 1.0, rule_id=r.rule_id
            )
        )

        assert uow.classifications.current(TXN).rule_id == r.rule_id
        assert added.rule_id == r.rule_id

    @pytest.mark.parametrize(
        'changes',
        [
            {'transaction_id': TransactionId('missing')},
            {'transaction_category_id': 999},
            {'rule_id': 999},
        ],
        ids=['transaction', 'category', 'rule'],
    )
    def test_missing_reference_raises_not_found(self, uow, groceries, changes):
        base = dict(
            transaction_id=TXN,
            transaction_category_id=groceries,
            source=ClassificationSource.RULE,
            created_at=T0,
        )

        with pytest.raises(NotFoundError):
            uow.classifications.add(Classification(**(base | changes)))

    def test_failed_add_keeps_the_previous_current(self, uow, groceries):
        first = uow.classifications.add(
            Classification(TXN, groceries, ClassificationSource.RULE, T0)
        )

        with pytest.raises(NotFoundError):
            uow.classifications.add(
                Classification(TXN, 999, ClassificationSource.MANUAL, T0)
            )

        assert uow.classifications.current(TXN) == first
        assert uow.classifications.history(TXN) == [first]

    def test_queued_classification_round_trips_the_suggestion(self, uow, groceries):
        added = uow.classifications.add(
            Classification(
                TXN,
                None,
                ClassificationSource.JEV,
                T0,
                0.4,
                model='jev-latest',
                suggested_transaction_category_id=groceries,
            )
        )

        assert uow.classifications.current(TXN) == added
        assert added.suggested_transaction_category_id == groceries

    def test_missing_suggested_category_raises_not_found(self, uow):
        with pytest.raises(NotFoundError):
            uow.classifications.add(
                Classification(
                    TXN,
                    None,
                    ClassificationSource.JEV,
                    T0,
                    suggested_transaction_category_id=999,
                )
            )

    def test_unclassified_transaction_has_no_current(self, uow):
        assert uow.classifications.current(TXN) is None
        assert uow.classifications.history(TXN) == []


class TestRuleRepository:
    def test_add_round_trips_every_field(self, uow, groceries):
        added = uow.rules.add(
            rule(
                groceries,
                field=RuleField.PLAID_PFC,
                pattern='^FOOD',
                match_kind=MatchKind.REGEX,
                created_from=RuleOrigin.MANUAL_CORRECTION,
                min_spend=Money(100),
                max_spend=Money(20000),
                enabled=False,
            )
        )

        assert added.rule_id is not None
        assert uow.rules.get(added.rule_id) == added

    def test_list_orders_by_priority_then_id_and_hides_disabled(self, uow, groceries):
        late = uow.rules.add(rule(groceries, priority=20))
        early = uow.rules.add(rule(groceries, priority=5))
        tie = uow.rules.add(rule(groceries, priority=20))
        off = uow.rules.add(rule(groceries, priority=1, enabled=False))

        assert uow.rules.list() == [early, late, tie]
        assert uow.rules.list(include_disabled=True) == [off, early, late, tie]

    def test_set_enabled_toggles(self, uow, groceries):
        added = uow.rules.add(rule(groceries))

        uow.rules.set_enabled(added.rule_id, False)

        assert uow.rules.get(added.rule_id).enabled is False

    def test_set_enabled_on_missing_rule_raises_not_found(self, uow):
        with pytest.raises(NotFoundError):
            uow.rules.set_enabled(999, True)

    def test_add_with_unknown_category_raises_not_found(self, uow):
        with pytest.raises(NotFoundError):
            uow.rules.add(rule(999))
