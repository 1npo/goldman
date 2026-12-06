from dataclasses import replace
from datetime import timedelta

import pytest

from goldman.core.classification import (
    PfcSeed,
    add_rule,
    classify,
    classify_transactions,
    correct,
    init_rules,
    review_queue,
    rule_for_correction,
    rule_matches,
    validate_rule,
)
from goldman.core.errors import ClassificationError, NotFoundError, RuleError
from goldman.core.models import (
    Classification,
    ClassificationSource,
    LinkMethod,
    MatchKind,
    Rule,
    RuleField,
    RuleOrigin,
    TransactionCategory,
    TransactionId,
    TransactionLink,
)
from goldman.core.money import Money
from goldman.core.periods import PeriodKind, period_containing
from goldman.core.ports import ClassifierResult
from tests import builders
from tests.builders import T0
from tests.fakes.classifier import FakeClassifier
from tests.fakes.clock import FixedClock
from tests.fakes.repositories import InMemoryDatabase
from tests.helpers import add_category

ACCOUNT = builders.account()


def rule(**changes) -> Rule:
    base = dict(
        priority=100,
        field=RuleField.MERCHANT,
        pattern="trader joe's",
        match_kind=MatchKind.EXACT,
        transaction_category_id=1,
        created_from=RuleOrigin.USER,
    )
    return Rule(**(base | changes))


class TestRuleMatches:
    def test_exact_merchant_ignores_case(self):
        assert rule_matches(rule(), builders.transaction(), ACCOUNT.name)

    def test_exact_does_not_match_a_longer_merchant(self):
        txn = builders.transaction(merchant_name="Trader Joe's East")

        assert not rule_matches(rule(), txn, ACCOUNT.name)

    def test_contains_matches_inside_the_text(self):
        r = rule(pattern='joe', match_kind=MatchKind.CONTAINS)

        assert rule_matches(r, builders.transaction(), ACCOUNT.name)

    def test_regex_searches_the_text(self):
        r = rule(pattern=r'^trader joe.s$', match_kind=MatchKind.REGEX)

        assert rule_matches(r, builders.transaction(), ACCOUNT.name)

    def test_merchant_field_falls_back_to_the_name(self):
        txn = builders.transaction(merchant_name=None, name='TRADER JOES #123')
        r = rule(pattern='trader joes #123')

        assert rule_matches(r, txn, ACCOUNT.name)

    def test_merchant_rule_on_amazon_does_not_match_order_lines(self):
        line = builders.transaction(
            'amazon:1:B0:1',
            'amazon-orders',
            merchant_name='Amazon',
            name='Test Widget',
        )

        assert not rule_matches(rule(pattern='amazon'), line, 'Amazon orders')

    def test_merchant_rule_on_a_product_name_matches_an_order_line(self):
        line = builders.transaction(
            'amazon:1:B0:1',
            'amazon-orders',
            merchant_name='Amazon',
            name='Test Widget',
        )

        assert rule_matches(rule(pattern='test widget'), line, 'Amazon orders')

    def test_merchant_rule_on_amazon_still_matches_a_card_charge(self):
        charge = builders.transaction(merchant_name='Amazon', name='AMZN Mktp US')

        assert rule_matches(rule(pattern='amazon'), charge, ACCOUNT.name)

    def test_name_field_matches_the_raw_name(self):
        r = rule(field=RuleField.NAME, pattern='joes #', match_kind=MatchKind.CONTAINS)

        assert rule_matches(r, builders.transaction(), ACCOUNT.name)

    @pytest.mark.parametrize('pattern', ['food_and_drink', 'food_and_drink_groceries'])
    def test_pfc_matches_primary_or_detailed(self, pattern):
        r = rule(field=RuleField.PLAID_PFC, pattern=pattern)

        assert rule_matches(r, builders.transaction(), ACCOUNT.name)

    def test_pfc_without_a_category_does_not_match(self):
        txn = builders.transaction(pfc_primary=None, pfc_detailed=None)
        r = rule(field=RuleField.PLAID_PFC, pattern='food_and_drink')

        assert not rule_matches(r, txn, ACCOUNT.name)

    def test_account_field_matches_the_account_name(self):
        r = rule(field=RuleField.ACCOUNT, pattern='plaid checking')

        assert rule_matches(r, builders.transaction(), ACCOUNT.name)

    def test_disabled_rule_never_matches(self):
        assert not rule_matches(rule(enabled=False), builders.transaction(), 'x')

    @pytest.mark.parametrize(
        ('spend', 'matches'),
        [('9.99', False), ('10.00', True), ('50.00', True), ('50.01', False)],
    )
    def test_spend_bounds_are_inclusive(self, spend, matches):
        r = rule(min_spend=Money.parse('10'), max_spend=Money.parse('50'))
        txn = builders.transaction(spend=spend)

        assert rule_matches(r, txn, ACCOUNT.name) is matches

    def test_bounds_in_another_currency_do_not_match(self):
        r = rule(min_spend=Money(100, 'CAD'))

        assert not rule_matches(r, builders.transaction(), ACCOUNT.name)

    def test_bounds_can_be_skipped(self):
        r = rule(min_spend=Money.parse('500'))

        assert rule_matches(r, builders.transaction(), ACCOUNT.name, check_spend=False)


class TestValidateRule:
    def test_bad_regex_raises_rule_error(self):
        with pytest.raises(RuleError, match='regular expression'):
            validate_rule(rule(pattern='(', match_kind=MatchKind.REGEX))

    def test_blank_pattern_raises_rule_error(self):
        with pytest.raises(RuleError, match='pattern'):
            validate_rule(rule(pattern='  '))

    def test_inverted_bounds_raise_rule_error(self):
        with pytest.raises(RuleError, match='minimum'):
            validate_rule(rule(min_spend=Money(500), max_spend=Money(100)))

    def test_good_rule_passes(self):
        validate_rule(rule(pattern='a.*b', match_kind=MatchKind.REGEX))


class TestClassify:
    CATEGORIES = [
        TransactionCategory('groceries', 10, transaction_category_id=1),
        TransactionCategory('dining', 11, transaction_category_id=2),
    ]

    def run(self, txn=None, rules=(), classifier=None, min_confidence=0.7):
        return classify(
            txn or builders.transaction(),
            ACCOUNT,
            rules,
            classifier,
            self.CATEGORIES,
            min_confidence,
            T0,
        )

    def test_first_rule_by_order_wins(self):
        rules = [
            rule(rule_id=7, transaction_category_id=2),
            rule(rule_id=8, transaction_category_id=1),
        ]

        result = self.run(rules=rules)

        assert (
            result.transaction_category_id,
            result.source,
            result.confidence,
            result.rule_id,
        ) == (
            2,
            ClassificationSource.RULE,
            1.0,
            7,
        )

    def test_rule_match_does_not_ask_the_classifier(self):
        classifier = FakeClassifier()

        self.run(rules=[rule(rule_id=1)], classifier=classifier)

        assert classifier.asked == []

    def test_confident_answer_is_a_jev_classification(self):
        classifier = FakeClassifier(default=ClassifierResult(2, 0.9, model='jev-latest'))

        result = self.run(classifier=classifier)

        assert (
            result.transaction_category_id,
            result.source,
            result.confidence,
            result.model,
        ) == (
            2,
            ClassificationSource.JEV,
            0.9,
            'jev-latest',
        )

    def test_confidence_at_the_threshold_is_accepted(self):
        classifier = FakeClassifier(default=ClassifierResult(2, 0.7))

        result = self.run(classifier=classifier, min_confidence=0.7)

        assert result.transaction_category_id == 2

    def test_low_confidence_queues_with_a_suggestion(self):
        classifier = FakeClassifier(default=ClassifierResult(2, 0.4, model='m'))

        result = self.run(classifier=classifier)

        assert (
            result.transaction_category_id,
            result.suggested_transaction_category_id,
            result.confidence,
        ) == (
            None,
            2,
            0.4,
        )
        assert result.source is ClassificationSource.JEV

    def test_classifier_error_queues_without_a_suggestion(self):
        classifier = FakeClassifier(default=ClassificationError('down', transient=True))

        result = self.run(classifier=classifier)

        assert (
            result.transaction_category_id,
            result.suggested_transaction_category_id,
            result.confidence,
        ) == (
            None,
            None,
            None,
        )

    def test_no_rule_and_no_classifier_returns_none(self):
        assert self.run() is None


@pytest.fixture
def db():
    db = InMemoryDatabase()
    with db.unit_of_work() as uow:
        uow.items.upsert(builders.item())
        uow.accounts.upsert(builders.account())
        add_category(uow, 'groceries')
        add_category(uow, 'dining')
        for n, merchant in enumerate(["Trader Joe's", 'Blue Bottle', 'Mystery']):
            uow.transactions.upsert(
                builders.transaction(f'txn-{n}', merchant_name=merchant)
            )
        uow.commit()
    return db


def category_id(db, name: str) -> int:
    with db.unit_of_work() as uow:
        return uow.transaction_categories.by_name(name).transaction_category_id


def current(db, n: int) -> Classification | None:
    with db.unit_of_work() as uow:
        return uow.classifications.current(TransactionId(f'txn-{n}'))


IDS = [TransactionId(f'txn-{n}') for n in range(3)]
CLOCK = FixedClock(T0)


class TestClassifyTransactions:
    def test_runs_rules_then_classifier_then_queue(self, db):
        groceries, dining = category_id(db, 'groceries'), category_id(db, 'dining')
        with db.unit_of_work() as uow:
            add_rule(uow, rule(transaction_category_id=groceries))
            uow.commit()
        classifier = FakeClassifier(
            {'Blue Bottle': ClassifierResult(dining, 0.95, 'jev-latest')},
            default=ClassifierResult(groceries, 0.2),
        )

        summary = classify_transactions(db, IDS, classifier, CLOCK, 0.7)

        assert (summary.rule, summary.jev, summary.queued, summary.unclassified) == (
            1,
            1,
            1,
            0,
        )
        assert classifier.asked == ['Blue Bottle', 'Mystery']
        assert current(db, 0).source is ClassificationSource.RULE
        assert current(db, 1).transaction_category_id == dining
        assert current(db, 2).transaction_category_id is None
        assert current(db, 2).suggested_transaction_category_id == groceries

    def test_superseded_transaction_is_not_classified(self, db):
        with db.unit_of_work() as uow:
            uow.links.add(TransactionLink(IDS[0], IDS[1], LinkMethod.AUTO, T0))
            uow.commit()
        classifier = FakeClassifier(
            default=ClassifierResult(category_id(db, 'groceries'), 0.9)
        )

        classify_transactions(db, IDS, classifier, CLOCK, 0.7)

        assert current(db, 1) is None
        assert current(db, 0) is not None

    def test_without_a_classifier_only_rules_apply(self, db):
        groceries = category_id(db, 'groceries')
        with db.unit_of_work() as uow:
            add_rule(uow, rule(transaction_category_id=groceries))
            uow.commit()

        summary = classify_transactions(db, IDS, None, CLOCK, 0.7)

        assert (summary.rule, summary.unclassified) == (1, 2)
        assert current(db, 1) is None

    def test_already_classified_transactions_are_left_alone(self, db):
        classifier = FakeClassifier(
            default=ClassifierResult(category_id(db, 'groceries'), 0.9)
        )
        classify_transactions(db, IDS, classifier, CLOCK, 0.7)
        classifier.asked.clear()

        summary = classify_transactions(db, IDS, classifier, CLOCK, 0.7)

        assert classifier.asked == []
        assert summary.total == 0

    def test_manual_classification_sticks_even_when_redoing(self, db):
        groceries = category_id(db, 'groceries')
        with db.unit_of_work() as uow:
            correct(uow, IDS[1], uow.transaction_categories.get(groceries), T0)
            uow.commit()
        classifier = FakeClassifier(
            default=ClassifierResult(category_id(db, 'dining'), 0.9)
        )

        classify_transactions(
            db,
            IDS,
            classifier,
            CLOCK,
            0.7,
            redo=frozenset(ClassificationSource),
        )

        assert current(db, 1).source is ClassificationSource.MANUAL
        assert 'Blue Bottle' not in classifier.asked

    def test_redo_replaces_only_the_chosen_sources(self, db):
        groceries, dining = category_id(db, 'groceries'), category_id(db, 'dining')
        classifier = FakeClassifier(
            default=ClassifierResult(category_id(db, 'groceries'), 0.9)
        )
        classify_transactions(db, IDS, classifier, CLOCK, 0.7)
        with db.unit_of_work() as uow:
            uow.classifications.add(
                Classification(IDS[0], groceries, ClassificationSource.INHERITED, T0)
            )
            uow.commit()
        redo = FakeClassifier(default=ClassifierResult(dining, 0.9))

        classify_transactions(
            db, IDS, redo, CLOCK, 0.7, redo=frozenset({ClassificationSource.JEV})
        )

        assert current(db, 0).source is ClassificationSource.INHERITED
        assert current(db, 1).transaction_category_id == dining

    def test_classifier_runs_with_no_unit_of_work_open(self, db):
        class Probe(FakeClassifier):
            def classify(self, txn, categories, account):
                with db.unit_of_work():
                    pass
                return ClassifierResult(category_id(db, 'groceries'), 0.9)

        summary = classify_transactions(db, IDS[:1], Probe(), CLOCK, 0.7)

        assert summary.jev == 1

    def test_skips_removed_and_unknown_transactions(self, db):
        with db.unit_of_work() as uow:
            uow.transactions.mark_removed(IDS[0], T0)
            uow.commit()

        summary = classify_transactions(
            db, [*IDS[:1], TransactionId('nope')], None, CLOCK, 0.7
        )

        assert summary.total == 0


class TestCorrect:
    def test_records_a_manual_classification(self, db):
        with db.unit_of_work() as uow:
            groceries = uow.transaction_categories.by_name('groceries')

            result = correct(uow, IDS[0], groceries, T0 + timedelta(hours=1))

            assert (result.transaction_category_id, result.source, result.confidence) == (
                groceries.transaction_category_id,
                ClassificationSource.MANUAL,
                1.0,
            )
            assert uow.classifications.current(IDS[0]) == result

    def test_unknown_transaction_raises_not_found(self, db):
        with db.unit_of_work() as uow, pytest.raises(NotFoundError):
            correct(
                uow,
                TransactionId('nope'),
                uow.transaction_categories.by_name('dining'),
                T0,
            )


class TestRuleForCorrection:
    def test_uses_the_merchant_when_there_is_one(self):
        result = rule_for_correction(builders.transaction(), 3)

        assert (
            result.field,
            result.pattern,
            result.match_kind,
            result.transaction_category_id,
        ) == (
            RuleField.MERCHANT,
            "Trader Joe's",
            MatchKind.EXACT,
            3,
        )
        assert result.created_from is RuleOrigin.MANUAL_CORRECTION

    def test_falls_back_to_the_name(self):
        txn = builders.transaction(merchant_name=None)

        assert rule_for_correction(txn, 3).field is RuleField.NAME


class TestAddRule:
    def test_invalid_rule_is_refused_and_not_stored(self, db):
        with db.unit_of_work() as uow:
            with pytest.raises(RuleError):
                add_rule(uow, rule(pattern='(', match_kind=MatchKind.REGEX))

            assert uow.rules.list() == []


class TestInitRules:
    SEEDS = (
        PfcSeed('FOOD_AND_DRINK', 'dining', 1000),
        PfcSeed('FOOD_AND_DRINK_GROCERIES', 'groceries', 900),
        PfcSeed('TRAVEL', 'travel', 1000),
    )

    def test_creates_rules_for_existing_categories_only(self, db):
        with db.unit_of_work() as uow:
            created, skipped = init_rules(uow, self.SEEDS)

            assert [(r.pattern, r.priority) for r in created] == [
                ('FOOD_AND_DRINK', 1000),
                ('FOOD_AND_DRINK_GROCERIES', 900),
            ]
            assert skipped == ['travel']

    def test_second_run_creates_nothing(self, db):
        with db.unit_of_work() as uow:
            init_rules(uow, self.SEEDS)

            created, _ = init_rules(uow, self.SEEDS)

            assert created == []

    def test_a_grocery_purchase_beats_the_dining_primary(self, db):
        with db.unit_of_work() as uow:
            init_rules(uow, self.SEEDS)
            uow.commit()
        classify_transactions(db, IDS[:1], None, CLOCK, 0.7)

        assert current(db, 0).transaction_category_id == category_id(db, 'groceries')

    def test_paypal_balance_top_up_classifies_to_transfers(self):
        db = InMemoryDatabase()
        with db.unit_of_work() as uow:
            uow.items.upsert(builders.item())
            uow.accounts.upsert(builders.account('bank-1'))
            add_category(uow, 'transfers', counts_toward_spend=False)
            uow.transactions.upsert(
                builders.transaction(
                    'topup',
                    'bank-1',
                    spend='50.00',
                    name='TRANSFER PAYPAL ADD TO BALANCE',
                    merchant_name='PayPal',
                    pfc_primary='TRANSFER_OUT',
                    pfc_detailed='TRANSFER_OUT_ACCOUNT_TRANSFER',
                )
            )
            init_rules(uow)
            uow.commit()

        classify_transactions(db, [TransactionId('topup')], None, CLOCK, 0.7)

        with db.unit_of_work() as uow:
            (found,) = uow.classifications.history(TransactionId('topup'))
            transfers = uow.transaction_categories.by_name('transfers')
            budget = uow.categories.get(transfers.budget_category_id)
        assert found.transaction_category_id == transfers.transaction_category_id
        assert not budget.counts_toward_spend


class TestReviewQueue:
    def test_lists_unclassified_and_queued_oldest_first(self, db):
        first = category_id(db, 'groceries')
        with db.unit_of_work() as uow:
            uow.transactions.upsert(
                replace(
                    uow.transactions.get(IDS[2]),
                    date=builders.transaction().date.replace(day=1),
                )
            )
            uow.classifications.add(
                Classification(
                    IDS[1],
                    None,
                    ClassificationSource.JEV,
                    T0,
                    0.3,
                    suggested_transaction_category_id=first,
                )
            )
            uow.classifications.add(
                Classification(IDS[0], first, ClassificationSource.RULE, T0)
            )

            queue = review_queue(uow)

            assert [(q.transaction.transaction_id, q.suggestion) for q in queue] == [
                (IDS[2], None),
                (IDS[1], uow.transaction_categories.get(first)),
            ]


class TestTwoLevels:
    """Rules and the classifier choose transaction categories; budgets see only the
    budget category they roll up into."""

    @pytest.fixture
    def utilities_db(self):
        db = InMemoryDatabase()
        with db.unit_of_work() as uow:
            uow.items.upsert(builders.item())
            uow.accounts.upsert(builders.account())
            utilities, _ = add_category(uow, 'utilities')
            for name in ('utility-electric', 'utility-gas'):
                uow.transaction_categories.add(
                    TransactionCategory(
                        name, utilities.category_id, description=f'{name} bills'
                    )
                )
            for n, merchant in enumerate(['Edison', 'Gas Co']):
                uow.transactions.upsert(
                    builders.transaction(f'txn-{n}', merchant_name=merchant)
                )
            uow.commit()
        return db

    def test_rules_and_classifier_pick_fine_categories_in_one_budget_category(
        self, utilities_db
    ):
        electric = category_id(utilities_db, 'utility-electric')
        gas = category_id(utilities_db, 'utility-gas')
        with utilities_db.unit_of_work() as uow:
            add_rule(
                uow,
                rule(pattern='Edison', transaction_category_id=electric),
            )
            uow.commit()
        classifier = FakeClassifier(default=ClassifierResult(gas, 0.9))

        classify_transactions(utilities_db, IDS[:2], classifier, CLOCK, 0.7)

        assert current(utilities_db, 0).transaction_category_id == electric
        assert current(utilities_db, 1).transaction_category_id == gas
        with utilities_db.unit_of_work() as uow:
            utilities = uow.categories.by_name('utilities')
            assert {
                t.name
                for t in uow.transaction_categories.list_for_budget(utilities.category_id)
            } >= {'utility-electric', 'utility-gas'}
        spend = utilities_db.analytics().spend_by_category(
            period_containing(PeriodKind.MONTH, builders.transaction().period_date)
        )
        assert [(c.name, c.count) for c in spend] == [('utilities', 2)]

    def test_the_classifier_is_offered_transaction_categories_not_budget_ones(
        self, utilities_db
    ):
        offered = []

        class Spy(FakeClassifier):
            def classify(self, txn, categories, account):
                offered.extend(categories)
                return ClassifierResult(categories[0].transaction_category_id, 0.9)

        classify_transactions(utilities_db, IDS[:1], Spy(), CLOCK, 0.7)

        assert all(isinstance(c, TransactionCategory) for c in offered)
        assert {c.name for c in offered} == {
            'utilities',
            'utility-electric',
            'utility-gas',
        }
