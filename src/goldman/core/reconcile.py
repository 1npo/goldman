"""Link detail transactions to the card or bank charge that paid for them.

A purchase can be on record twice: an Amazon order line (a *detail*) and the card
charge that paid it (the *settlement*). Only one may count toward spend. The detail
carries the description, so the settlement is *superseded*: a link from the detail to
the settlement hides the settlement from listings and totals (see `TransactionLink`).

The rule is deliberately conservative. A **claim** is a set of details that one charge
should cover. A settlement matches a claim only when its amount equals the claim's
total to the cent (same currency), it is on the claim's card when the claim names
one, and its date is inside the claim's window. Several candidates are ranked: same
card, then nearest date, then a merchant that looks like the source's. A tie that
survives is reported as ambiguous and nothing is linked. Anything inexact stays
counted on both sides and appears in the report.

Sources describe their claims (`ClaimSource`); the matcher knows nothing about
Amazon or PayPal. `reconcile` writes `auto` links through the unit of work it is
given and never touches a `manual` one; the caller commits (or doesn't, for a dry
run). Re-running changes nothing.
"""

import json
import re
from collections import defaultdict
from collections.abc import Sequence
from dataclasses import dataclass, field
from datetime import date, timedelta
from typing import Protocol

from goldman.core.clock import Clock
from goldman.core.models import (
    AMAZON_ACCOUNT_ID,
    Account,
    LinkMethod,
    Transaction,
    TransactionId,
    TransactionLink,
)
from goldman.core.money import Money
from goldman.core.repositories import Database, TransactionFilter, UnitOfWork

PAYPAL_SUBTYPE = 'paypal'
"""Plaid account subtype of a PayPal balance account. Its transactions are details."""

Window = tuple[int, int]
"""Days a settlement's date may fall before and after the claim's date, as
`(earliest offset, latest offset)`: `(-5, 3)` allows five days before to three after."""

AMAZON_WINDOW: Window = (-5, 3)
"""Real data: the charge posts 0 to 2 days before the ship date."""
AMAZON_REFUND_WINDOW: Window = (-3, 10)
"""A refund shows as a card credit some days after Amazon's refund date."""

PAYPAL_WINDOW: Window = (-2, 5)
"""Real data: the funding charge is 2 days before to 5 days after the PayPal date
(most within a day; -2 is rare, and nothing real needed more than +5)."""

_AMAZON_MERCHANT = re.compile(r'amazon|amzn', re.IGNORECASE)
_PAYPAL_MARKER = re.compile(r'paypal', re.IGNORECASE)


@dataclass(frozen=True, slots=True)
class Claim:
    """Details that one settlement should cover.

    `total` is signed like a transaction amount (a purchase is negative), so a
    matching settlement has exactly the same amount.
    """

    source: str
    key: str
    detail_ids: tuple[TransactionId, ...]
    total: Money
    on: date
    window: Window
    card_last4: str | None = None
    """The card that paid, when the source knows it."""
    group: str | None = None
    """Claims sharing a group (an order) may be charged together as one lump."""
    unique_only: bool = False
    """Link only when exactly one candidate exists (no tie-breaking)."""


class ClaimSource(Protocol):
    """A source of details: turns its unlinked detail transactions into claims."""

    name: str

    def handles(self, account: Account) -> bool:
        """Whether transactions on `account` are this source's details."""
        ...

    def claims_from(self, details: Sequence[Transaction]) -> list[Claim]: ...

    def looks_like(self, txn: Transaction) -> bool:
        """Whether a settlement looks like this source's merchant (for the report of
        charges that found no details)."""
        ...


# --- Amazon ------------------------------------------------------------------------


def _raw(txn: Transaction) -> dict[str, str]:
    try:
        loaded = json.loads(txn.raw_json)
    except ValueError:
        return {}
    return loaded if isinstance(loaded, dict) else {}


class AmazonClaims:
    """Order lines grouped by (order, ship day); each refund is its own claim."""

    name = 'amazon'

    def handles(self, account: Account) -> bool:
        return account.account_id == AMAZON_ACCOUNT_ID

    def looks_like(self, txn: Transaction) -> bool:
        return bool(_AMAZON_MERCHANT.search(f'{txn.merchant_name or ""} {txn.name}'))

    def claims_from(self, details: Sequence[Transaction]) -> list[Claim]:
        shipments: dict[tuple[str, date], list[Transaction]] = defaultdict(list)
        claims: list[Claim] = []
        for txn in details:
            if txn.pending or txn.removed_at is not None:
                continue
            raw = _raw(txn)
            order = raw.get('Order ID', '')
            if txn.transaction_id.startswith('amazon:refund:'):
                claims.append(
                    Claim(
                        self.name,
                        str(txn.transaction_id),
                        (txn.transaction_id,),
                        txn.amount,
                        txn.date,
                        AMAZON_REFUND_WINDOW,
                        None,
                        unique_only=True,
                    )
                )
            elif order:
                shipments[(order, txn.date)].append(txn)
        for (order, day), lines in sorted(shipments.items()):
            claims.append(self._shipment(order, day, lines))
        return [c for c in claims if c.total.cents != 0]  # nothing was charged

    def _shipment(self, order: str, day: date, lines: list[Transaction]) -> Claim:
        cards = {_raw(t).get('card_last4') or None for t in lines}
        card = cards.pop() if len(cards) == 1 else None
        currency = lines[0].amount.currency
        total = Money(sum(t.amount.cents for t in lines), currency)
        return Claim(
            self.name,
            f'amazon:{order}:{day.isoformat()}',
            tuple(sorted(t.transaction_id for t in lines)),
            total,
            day,
            AMAZON_WINDOW,
            card,
            group=order,
            unique_only=card is None,
        )


# --- PayPal ------------------------------------------------------------------------


def _paypal_processor(txn: Transaction) -> bool:
    meta = _raw(txn).get('payment_meta')
    processor = meta.get('payment_processor') if isinstance(meta, dict) else None
    return isinstance(processor, str) and bool(_PAYPAL_MARKER.search(processor))


class PayPalClaims:
    """Each transaction on a PayPal account is its own claim: the card or bank charge
    that funded it has the same amount. PayPal does not say which card paid, so a claim
    matches any account, and a tie is broken by date, then by a PayPal marker on the
    charge."""

    name = 'paypal'

    def handles(self, account: Account) -> bool:
        return account.subtype == PAYPAL_SUBTYPE

    def looks_like(self, txn: Transaction) -> bool:
        return bool(
            _PAYPAL_MARKER.search(f'{txn.merchant_name or ""} {txn.name}')
        ) or _paypal_processor(txn)

    def claims_from(self, details: Sequence[Transaction]) -> list[Claim]:
        return [
            Claim(
                self.name,
                str(t.transaction_id),
                (t.transaction_id,),
                t.amount,
                t.date,
                PAYPAL_WINDOW,
            )
            for t in details
            if not t.pending and t.removed_at is None and t.amount.cents != 0
        ]


DEFAULT_SOURCES: tuple[ClaimSource, ...] = (AmazonClaims(), PayPalClaims())


# --- Results -----------------------------------------------------------------------


@dataclass(frozen=True, slots=True)
class LinkedClaim:
    claim: Claim
    settlement_id: TransactionId
    confidence: float


@dataclass(frozen=True, slots=True)
class AmbiguousClaim:
    claim: Claim
    candidate_ids: tuple[TransactionId, ...]


@dataclass(frozen=True, slots=True)
class UnmatchedCharge:
    """A charge that looks like a source's merchant but no details explain."""

    transaction_id: TransactionId
    amount: Money
    on: date
    source: str = 'amazon'


@dataclass(slots=True)
class ReconcileResult:
    """What a run did. Amounts and dates only, no names."""

    linked: list[LinkedClaim] = field(default_factory=list)
    ambiguous: list[AmbiguousClaim] = field(default_factory=list)
    unmatched_claims: list[Claim] = field(default_factory=list)
    unmatched_charges: list[UnmatchedCharge] = field(default_factory=list)
    dropped_stale: int = 0
    """Auto links removed because the charge or a detail changed or went away."""
    stale_manual: list[TransactionId] = field(default_factory=list)
    """Settlements whose manual links no longer add up to the charge (kept)."""

    @property
    def linked_dollars(self) -> Money:
        total = sum(abs(x.claim.total.cents) for x in self.linked)
        return Money(total)


# --- Matching (pure) ---------------------------------------------------------------


def in_window(claim: Claim, settlement: Transaction) -> bool:
    offset = (settlement.period_date - claim.on).days
    return claim.window[0] <= offset <= claim.window[1]


def _rank(claim: Claim, settlement: Transaction, source: ClaimSource):
    """Smaller is better: nearest date, then a merchant that looks right. (The
    card is already a hard filter in `eligible`.)"""
    distance = abs((settlement.period_date - claim.on).days)
    return (distance, not source.looks_like(settlement))


def eligible(
    claim: Claim, pool: Sequence[tuple[Transaction, str | None]]
) -> list[tuple[Transaction, str | None]]:
    """The settlements that could pay for `claim`: exact amount, in the window, on
    the claim's card when it names one."""
    return [
        (t, mask)
        for t, mask in pool
        if t.amount == claim.total
        and in_window(claim, t)
        and (claim.card_last4 is None or claim.card_last4 == mask)
    ]


def choose(
    claim: Claim, found: Sequence[tuple[Transaction, str | None]], source: ClaimSource
) -> tuple[Transaction | None, list[Transaction]]:
    """The settlement to link, or `(None, tied)`: `tied` is empty when there is no
    candidate, and lists the candidates when the choice is ambiguous."""
    if not found:
        return None, []
    if len(found) == 1:
        return found[0][0], []
    if claim.unique_only:
        return None, [t for t, _ in found]
    ranked = sorted(
        ((_rank(claim, t, source), t) for t, _ in found),
        key=lambda r: (r[0], r[1].transaction_id),
    )
    best = ranked[0][0]
    tied = [t for rank, t in ranked if rank == best]
    if len(tied) == 1:
        return tied[0], []
    return None, tied


def _lump(claims: Sequence[Claim]) -> Claim:
    """One claim for several of an order's claims charged together, dated at the
    earliest, with a window wide enough for every member's."""
    first = min(claims, key=lambda c: c.on)
    cards = {c.card_last4 for c in claims}
    low = min((c.on - first.on).days + c.window[0] for c in claims)
    high = max((c.on - first.on).days + c.window[1] for c in claims)
    return Claim(
        first.source,
        '+'.join(sorted(c.key for c in claims)),
        tuple(sorted(i for c in claims for i in c.detail_ids)),
        Money(sum(c.total.cents for c in claims), first.total.currency),
        first.on,
        (low, high),
        cards.pop() if len(cards) == 1 else None,
        group=first.group,
        unique_only=any(c.unique_only for c in claims),
    )


# --- Superseded --------------------------------------------------------------------


def is_superseded(uow: UnitOfWork, transaction_id: TransactionId) -> bool:
    """Whether a live (not removed) detail is linked to the transaction."""
    for link in uow.links.for_settlement(transaction_id):
        detail = uow.transactions.get(link.detail_id)
        if detail is not None and detail.removed_at is None:
            return True
    return False


# --- Running -----------------------------------------------------------------------


def _live_details(
    uow: UnitOfWork, link_ids: Sequence[TransactionId]
) -> list[Transaction]:
    found = (uow.transactions.get(i) for i in link_ids)
    return [t for t in found if t is not None and t.removed_at is None]


def _drop_stale(uow: UnitOfWork, result: ReconcileResult) -> None:
    """Free the details of auto links whose charge is gone or no longer equals the
    sum of its live details; flag manual links that no longer add up (kept)."""
    for settlement_id in uow.links.settlements_with_links():
        settlement = uow.transactions.get(settlement_id)
        links = uow.links.for_settlement(settlement_id)
        details = _live_details(uow, [x.detail_id for x in links])
        gone = settlement is None or settlement.removed_at is not None
        if not gone and not details:
            continue
        if not gone:
            assert settlement is not None
            total = Money(
                sum(t.amount.cents for t in details), settlement.amount.currency
            )
            if settlement.amount == total and all(
                t.amount.currency == total.currency for t in details
            ):
                continue
        for link in links:
            if link.method is LinkMethod.AUTO:
                uow.links.remove(link.detail_id)
                result.dropped_stale += 1
        if not gone and any(x.method is LinkMethod.MANUAL for x in links):
            result.stale_manual.append(settlement_id)


def _candidates(
    uow: UnitOfWork,
    sources: Sequence[ClaimSource],
    since: date,
    accounts: dict,
) -> list[tuple[Transaction, str | None]]:
    linked = set(uow.links.settlements_with_links())
    pool = []
    for txn in uow.transactions.list(TransactionFilter(since=since)):
        account = accounts.get(txn.account_id)
        if account is None or txn.pending or txn.transaction_id in linked:
            continue
        if _is_detail_account(account, sources) or account.retired_at is not None:
            continue
        if uow.links.for_detail(txn.transaction_id) is not None:
            continue
        pool.append((txn, account.mask))
    return pool


def _is_detail_account(account: Account, sources: Sequence[ClaimSource]) -> bool:
    return account.subtype == PAYPAL_SUBTYPE or any(s.handles(account) for s in sources)


def is_detail_account(account: Account) -> bool:
    """Whether transactions on `account` are details (Amazon, PayPal), never charges."""
    return _is_detail_account(account, DEFAULT_SOURCES)


def reconcile(
    uow: UnitOfWork,
    clock: Clock,
    sources: Sequence[ClaimSource] = DEFAULT_SOURCES,
    *,
    since: date | None = None,
) -> ReconcileResult:
    """Link every unlinked claim that has exactly one best settlement. Claims dated
    before `since` are left alone. The caller commits."""
    result = ReconcileResult()
    _drop_stale(uow, result)
    accounts = {a.account_id: a for a in uow.accounts.list(include_retired=True)}
    claims: list[tuple[Claim, ClaimSource]] = []
    for source in sources:
        details = [
            t
            for a in accounts.values()
            if source.handles(a)
            for t in uow.transactions.list(TransactionFilter(account_id=a.account_id))
            if uow.links.for_detail(t.transaction_id) is None
        ]
        claims.extend(
            (c, source)
            for c in source.claims_from(details)
            if since is None or c.on >= since
        )
    claims.sort(key=lambda cs: (cs[0].on, cs[0].key))
    if not claims:
        return result
    start = min(c.on + timedelta(days=c.window[0]) for c, _ in claims)
    pool = _candidates(uow, sources, start, accounts)
    taken: set[TransactionId] = set()
    left: list[tuple[Claim, ClaimSource]] = []

    def link(claim: Claim, settlement: Transaction, confidence: float) -> None:
        now = clock.now()
        for detail_id in claim.detail_ids:
            uow.links.add(
                TransactionLink(
                    detail_id, settlement.transaction_id, LinkMethod.AUTO, now, confidence
                )
            )
        taken.add(settlement.transaction_id)

    def attempt(claim: Claim, source: ClaimSource) -> bool:
        """Link, or record ambiguity. False when there is no candidate."""
        rejected = uow.links.rejected_for(claim.detail_ids)
        free = [
            (t, m)
            for t, m in pool
            if t.transaction_id not in taken and t.transaction_id not in rejected
        ]
        found = eligible(claim, free)
        chosen, tied = choose(claim, found, source)
        if chosen is not None:
            confidence = 1.0 if len(found) == 1 else 0.9
            link(claim, chosen, confidence)
            result.linked.append(LinkedClaim(claim, chosen.transaction_id, confidence))
            return True
        if tied:
            taken.update(t.transaction_id for t in tied)
            result.ambiguous.append(
                AmbiguousClaim(claim, tuple(t.transaction_id for t in tied))
            )
            return True
        claimed = [
            t
            for t, _ in eligible(claim, pool)
            if t.transaction_id in taken and t.transaction_id not in rejected
        ]
        if claimed:  # every candidate is spoken for: reported, never guessed
            result.ambiguous.append(
                AmbiguousClaim(claim, tuple(t.transaction_id for t in claimed))
            )
            return True
        return False

    for claim, source in claims:
        if not attempt(claim, source):
            left.append((claim, source))

    by_group: dict[str, list[tuple[Claim, ClaimSource]]] = defaultdict(list)
    for claim, source in left:
        if claim.group is not None:
            by_group[claim.group].append((claim, source))
    lumped: set[str] = set()
    for _group, members in sorted(by_group.items()):
        if len(members) < 2:
            continue
        lump = _lump([c for c, _ in members])
        if attempt(lump, members[0][1]):
            lumped.update(c.key for c, _ in members)
    for claim, _ in left:
        if claim.key not in lumped:
            result.unmatched_claims.append(claim)

    for txn, _ in pool:
        if txn.transaction_id in taken:
            continue
        for source in sources:
            if source.looks_like(txn):
                result.unmatched_charges.append(
                    UnmatchedCharge(
                        txn.transaction_id, txn.amount, txn.period_date, source.name
                    )
                )
    return result


def reconcile_database(
    db: Database,
    clock: Clock,
    sources: Sequence[ClaimSource] = DEFAULT_SOURCES,
    *,
    since: date | None = None,
    dry_run: bool = False,
) -> ReconcileResult:
    """`reconcile` in its own unit of work, committed unless `dry_run`."""
    with db.unit_of_work() as uow:
        result = reconcile(uow, clock, sources, since=since)
        if not dry_run:
            uow.commit()
    return result
