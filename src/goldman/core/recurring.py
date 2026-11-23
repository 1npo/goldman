"""Subscriptions and other repeating charges, from the streams Plaid detects.

Pure functions over `RecurringStream`; the Plaid call and the output are elsewhere.
"""

from collections.abc import Iterable
from decimal import ROUND_HALF_EVEN, Decimal

from goldman.core.money import Money
from goldman.core.ports import RecurringStream

PER_YEAR = {
    'WEEKLY': 52,
    'BIWEEKLY': 26,
    'SEMI_MONTHLY': 24,
    'MONTHLY': 12,
    'ANNUALLY': 1,
}
"""How many times a year each Plaid frequency repeats. UNKNOWN has no entry."""


def monthly_amount(stream: RecurringStream) -> Money | None:
    """What the stream costs (or pays) per month on average, rounded to the cent.
    None when the frequency is unknown."""
    per_year = PER_YEAR.get(stream.frequency)
    if per_year is None:
        return None
    cents = (Decimal(stream.average_amount.cents) * per_year / 12).quantize(
        Decimal(1), rounding=ROUND_HALF_EVEN
    )
    return Money(int(cents), stream.average_amount.currency)


def is_current(stream: RecurringStream) -> bool:
    """Active and not ended (Plaid marks a stream it believes stopped TOMBSTONED)."""
    return stream.is_active and stream.status != 'TOMBSTONED'


def select(
    streams: Iterable[RecurringStream],
    *,
    inflows: bool = False,
    include_ended: bool = False,
) -> list[RecurringStream]:
    """The outflows (or, with `inflows`, the inflows), largest monthly amount first.
    Unknown frequencies sort last; ties sort by name."""
    chosen = [
        s for s in streams if s.inflow == inflows and (include_ended or is_current(s))
    ]

    def order(s: RecurringStream) -> tuple[int, int, str]:
        monthly = monthly_amount(s)
        return (monthly is None, -abs(monthly.cents) if monthly else 0, s.name.casefold())

    return sorted(chosen, key=order)


def monthly_total(streams: Iterable[RecurringStream], currency: str = 'USD') -> Money:
    """The sum of `monthly_amount` over streams in `currency`; unknown frequencies and
    other currencies are left out."""
    amounts = [
        m
        for s in streams
        if (m := monthly_amount(s)) is not None and m.currency == currency
    ]
    return Money.sum(amounts, currency)
