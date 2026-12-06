"""Rules, the classification pipeline, and the review queue.

Everything here chooses a transaction category (`utility-electric`); the budget
category it belongs to is looked up only when spend is counted.

The pipeline for a transaction: the first enabled rule that matches wins; otherwise the
classifier is asked; a confident answer is kept, and anything else is queued for review
(a classification with no category, plus the classifier's guess as a suggestion). A
transaction with a current `manual` classification is never touched.

`classify` decides for one transaction and touches nothing. `classify_transactions`
reads in one unit of work, calls the classifier with none open, and writes in another.
"""

import logging
import re
from collections.abc import Collection, Iterable, Mapping, Sequence
from dataclasses import dataclass
from datetime import datetime
from functools import lru_cache

from goldman.core.clock import Clock
from goldman.core.errors import ClassificationError, NotFoundError, RuleError
from goldman.core.models import (
    AMAZON_ACCOUNT_ID,
    Account,
    AccountId,
    Classification,
    ClassificationSource,
    MatchKind,
    Rule,
    RuleField,
    RuleOrigin,
    Transaction,
    TransactionCategory,
    TransactionId,
)
from goldman.core.pfc import DEFAULT_PFC_SEEDS, PfcSeed
from goldman.core.ports import Classifier
from goldman.core.reconcile import is_superseded
from goldman.core.repositories import Database, TransactionFilter, UnitOfWork

__all__ = [
    'DEFAULT_PFC_SEEDS',
    'DEFAULT_RULE_PRIORITY',
    'ClassifySummary',
    'PfcSeed',
    'ReviewItem',
    'add_rule',
    'classify',
    'classify_transactions',
    'correct',
    'init_rules',
    'review_queue',
    'rule_for_correction',
    'rule_matches',
    'validate_rule',
]

log = logging.getLogger(__name__)

DEFAULT_RULE_PRIORITY = 100
"""Priority of rules made by hand or from a correction (seeded PFC rules come later)."""


# --- Rules -------------------------------------------------------------------------


@lru_cache(maxsize=256)
def _regex(pattern: str) -> re.Pattern[str]:
    return re.compile(pattern, re.IGNORECASE)


def validate_rule(rule: Rule) -> None:
    """Raise `RuleError` for a blank pattern, a regex that doesn't compile, or a
    minimum spend above the maximum."""
    if not rule.pattern.strip():
        raise RuleError('A rule needs a pattern')
    if rule.match_kind is MatchKind.REGEX:
        try:
            _regex(rule.pattern)
        except re.error as e:
            raise RuleError(
                f'{rule.pattern!r} is not a valid regular expression: {e}'
            ) from None
    low, high = rule.min_spend, rule.max_spend
    if low is not None and high is not None:
        if low.currency != high.currency:
            raise RuleError("A rule's minimum and maximum must use one currency")
        if low > high:
            raise RuleError("A rule's minimum spend is above its maximum")


def _texts(rule: Rule, txn: Transaction, account_name: str) -> list[str]:
    match rule.field:
        case RuleField.MERCHANT:
            if txn.account_id == AMAZON_ACCOUNT_ID:
                # Every order line has the merchant "Amazon"; the product name is what
                # tells them apart, so a merchant rule must not swallow them all.
                return [txn.name]
            return [txn.merchant_name or txn.name]
        case RuleField.NAME:
            return [txn.name]
        case RuleField.PLAID_PFC:
            return [p for p in (txn.pfc_primary, txn.pfc_detailed) if p]
        case RuleField.ACCOUNT:
            return [account_name]


def _text_matches(rule: Rule, text: str) -> bool:
    match rule.match_kind:
        case MatchKind.EXACT:
            return text.casefold() == rule.pattern.casefold()
        case MatchKind.CONTAINS:
            return rule.pattern.casefold() in text.casefold()
        case MatchKind.REGEX:
            return _regex(rule.pattern).search(text) is not None


def _spend_in_bounds(rule: Rule, txn: Transaction) -> bool:
    spend = txn.spend
    for bound in (rule.min_spend, rule.max_spend):
        if bound is not None and bound.currency != spend.currency:
            return False
    if rule.min_spend is not None and spend < rule.min_spend:
        return False
    return rule.max_spend is None or spend <= rule.max_spend


def rule_matches(
    rule: Rule, txn: Transaction, account_name: str, *, check_spend: bool = True
) -> bool:
    """Whether an enabled `rule` applies to `txn`. Text matching ignores case; spend
    bounds are inclusive and need the transaction's currency. `check_spend=False`
    ignores the bounds (for `rules test`, which has only a name)."""
    if not rule.enabled:
        return False
    if not any(_text_matches(rule, t) for t in _texts(rule, txn, account_name)):
        return False
    return not check_spend or _spend_in_bounds(rule, txn)


def add_rule(uow: UnitOfWork, rule: Rule) -> Rule:
    """Validate and store `rule`. `RuleError` if invalid, `NotFoundError` if the
    transaction category doesn't exist."""
    validate_rule(rule)
    return uow.rules.add(rule)


def rule_for_correction(txn: Transaction, transaction_category_id: int) -> Rule:
    """The rule a manual correction suggests: this merchant (or name) belongs to
    `transaction_category_id`."""
    if txn.merchant_name:
        field, pattern = RuleField.MERCHANT, txn.merchant_name
    else:
        field, pattern = RuleField.NAME, txn.name
    return Rule(
        priority=DEFAULT_RULE_PRIORITY,
        field=field,
        pattern=pattern,
        match_kind=MatchKind.EXACT,
        transaction_category_id=transaction_category_id,
        created_from=RuleOrigin.MANUAL_CORRECTION,
    )


def init_rules(
    uow: UnitOfWork, seeds: Sequence[PfcSeed] = DEFAULT_PFC_SEEDS
) -> tuple[list[Rule], list[str]]:
    """Create a rule per seed whose transaction category exists and that has no rule
    yet.

    Returns the new rules and the names of transaction categories that don't exist
    (skipped).
    """
    existing = {
        (r.field, r.pattern.casefold(), r.match_kind)
        for r in uow.rules.list(include_disabled=True)
    }
    created: list[Rule] = []
    missing: list[str] = []
    for seed in seeds:
        category = uow.transaction_categories.by_name(seed.category)
        if category is None:
            if seed.category not in missing:
                missing.append(seed.category)
            continue
        key = (RuleField.PLAID_PFC, seed.pfc.casefold(), MatchKind.EXACT)
        if key in existing:
            continue
        existing.add(key)
        created.append(
            uow.rules.add(
                Rule(
                    priority=seed.priority,
                    field=RuleField.PLAID_PFC,
                    pattern=seed.pfc,
                    match_kind=MatchKind.EXACT,
                    transaction_category_id=category.transaction_category_id,
                    created_from=RuleOrigin.USER,
                )
            )
        )
    return created, missing


# --- Classifying -------------------------------------------------------------------


def classify(
    txn: Transaction,
    account: Account,
    rules: Iterable[Rule],
    classifier: Classifier | None,
    categories: Sequence[TransactionCategory],
    min_confidence: float,
    now: datetime,
) -> Classification | None:
    """Decide `txn`'s classification, or None if no rule matched and there is no
    classifier. `rules` must be in the order they are tried.

    A classifier error or a low-confidence answer gives a queued classification
    (`transaction_category_id=None`) so the transaction isn't asked about again on
    every sync.
    """
    for rule in rules:
        if rule_matches(rule, txn, account.name):
            return Classification(
                txn.transaction_id,
                rule.transaction_category_id,
                ClassificationSource.RULE,
                now,
                1.0,
                rule_id=rule.rule_id,
            )
    if classifier is None:
        return None
    try:
        answer = classifier.classify(txn, categories, account)
    except ClassificationError as e:
        log.warning('Could not classify %s: %s', txn.transaction_id, e)
        return Classification(txn.transaction_id, None, ClassificationSource.JEV, now)
    confident = answer.confidence >= min_confidence
    return Classification(
        txn.transaction_id,
        answer.transaction_category_id if confident else None,
        ClassificationSource.JEV,
        now,
        answer.confidence,
        model=answer.model,
        suggested_transaction_category_id=(
            None if confident else answer.transaction_category_id
        ),
    )


@dataclass(frozen=True, slots=True)
class ClassifySummary:
    """How many transactions each stage classified."""

    rule: int = 0
    jev: int = 0
    queued: int = 0
    unclassified: int = 0
    """Left alone: no rule matched and no classifier is configured."""

    @property
    def total(self) -> int:
        """Transactions that received a classification (`unclassified` excluded)."""
        return self.rule + self.jev + self.queued

    def describe(self) -> str:
        text = f'Classified {self.total}: {self.rule} rule, {self.jev} jev, '
        text += f'{self.queued} queued for review'
        if self.unclassified:
            text += f', {self.unclassified} left for lack of a classifier'
        return text


def _eligible(
    current: Classification | None, redo: Collection[ClassificationSource]
) -> bool:
    if current is None:
        return True
    if current.source is ClassificationSource.MANUAL:
        return False
    return current.source in redo


def _describe_txn(txn: Transaction) -> str:
    return f'{txn.period_date} {txn.merchant_name or txn.name} {txn.amount.format()}'


def _describe_outcome(c: Classification, names: Mapping[int | None, str]) -> str:
    source = c.source.value
    if c.transaction_category_id is not None:
        detail = f'rule {c.rule_id}' if c.rule_id is not None else f'{c.confidence:.2f}'
        name = names.get(c.transaction_category_id, c.transaction_category_id)
        return f'{name} ({source}, {detail})'
    hint = names.get(c.suggested_transaction_category_id)
    maybe = f'; maybe {hint}' if hint else ''
    return f'needs review ({source}{maybe})'


def classify_transactions(
    db: Database,
    transaction_ids: Iterable[TransactionId],
    classifier: Classifier | None,
    clock: Clock,
    min_confidence: float,
    *,
    redo: Collection[ClassificationSource] = (),
) -> ClassifySummary:
    """Classify the given transactions that are still current and unclassified.

    `redo` names sources whose classifications may be replaced (never `manual`).
    Reads in one unit of work, asks the classifier with none open, then writes in a
    second one that re-checks for a manual classification made meanwhile.
    """
    with db.unit_of_work() as uow:
        rules = uow.rules.list()
        categories = uow.transaction_categories.list()
        accounts: dict[AccountId, Account] = {}
        todo: list[tuple[Transaction, Account]] = []
        for tid in dict.fromkeys(transaction_ids):
            txn = uow.transactions.get(tid)
            if txn is None or txn.removed_at is not None:
                continue
            if is_superseded(uow, tid):
                continue  # its details carry the spend; no need to ask the classifier
            if not _eligible(uow.classifications.current(tid), redo):
                continue
            if txn.account_id not in accounts:
                found = uow.accounts.get(txn.account_id)
                if found is None:
                    continue
                accounts[txn.account_id] = found
            todo.append((txn, accounts[txn.account_id]))
    log.debug(
        'Classifying %d transactions with %d rules (redo: %s)',
        len(todo),
        len(rules),
        sorted(src.value for src in redo),
    )
    names = {c.transaction_category_id: c.name for c in categories}
    decided: list[Classification] = []
    for txn, account in todo:
        c = classify(
            txn, account, rules, classifier, categories, min_confidence, clock.now()
        )
        if c is None:
            log.info('%s (no rule matched, no classifier)', _describe_txn(txn))
        else:
            log.info('%s -> %s', _describe_txn(txn), _describe_outcome(c, names))
            decided.append(c)
    counts = {'rule': 0, 'jev': 0, 'queued': 0}
    with db.unit_of_work() as uow:
        for c in decided:
            current = uow.classifications.current(c.transaction_id)
            if current is not None and current.source is ClassificationSource.MANUAL:
                log.debug('%s: manual classification made meanwhile', c.transaction_id)
                continue
            uow.classifications.add(c)
            if c.transaction_category_id is None:
                counts['queued'] += 1
            else:
                counts[c.source.value] += 1
        uow.commit()
    return ClassifySummary(
        counts['rule'], counts['jev'], counts['queued'], len(todo) - len(decided)
    )


def correct(
    uow: UnitOfWork,
    transaction_id: TransactionId,
    category: TransactionCategory,
    now: datetime,
) -> Classification:
    """Record the user's choice. It sticks: the pipeline never replaces it.

    `NotFoundError` if the transaction doesn't exist.
    """
    if uow.transactions.get(transaction_id) is None:
        raise NotFoundError(f'No transaction {transaction_id}')
    return uow.classifications.add(
        Classification(
            transaction_id,
            category.transaction_category_id,
            ClassificationSource.MANUAL,
            now,
            1.0,
        )
    )


# --- Review ------------------------------------------------------------------------


@dataclass(frozen=True, slots=True)
class ReviewItem:
    """A transaction waiting for a transaction category, with the classifier's guess
    if any."""

    transaction: Transaction
    account_name: str
    classification: Classification | None
    suggestion: TransactionCategory | None


def review_queue(uow: UnitOfWork) -> list[ReviewItem]:
    """Current transactions with no transaction category, oldest first."""
    accounts = {a.account_id: a.name for a in uow.accounts.list(include_retired=True)}
    queue = []
    for txn in uow.transactions.list(TransactionFilter()):
        current = uow.classifications.current(txn.transaction_id)
        if current is not None and current.transaction_category_id is not None:
            continue
        suggestion = None
        if current is not None and current.suggested_transaction_category_id is not None:
            suggestion = uow.transaction_categories.get(
                current.suggested_transaction_category_id
            )
        queue.append(
            ReviewItem(
                txn, accounts.get(txn.account_id, txn.account_id), current, suggestion
            )
        )
    queue.sort(key=lambda q: (q.transaction.period_date, q.transaction.transaction_id))
    return queue
