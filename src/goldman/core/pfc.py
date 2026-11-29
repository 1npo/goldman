"""Plaid's personal-finance categories (PFC) mapped to goldman's default categories.

Names come from Plaid's published taxonomy
(<https://plaid.com/documents/transactions-personal-finance-category-taxonomy.csv>).
`goldman rules init` turns each seed into a rule. Detailed names get a lower priority
number than primaries, so they are tried first.
"""

from dataclasses import dataclass

DETAILED_PRIORITY = 900
PRIMARY_PRIORITY = 1000


@dataclass(frozen=True, slots=True)
class PfcSeed:
    """Map one PFC name (primary or detailed) to a category by name."""

    pfc: str
    category: str
    priority: int = PRIMARY_PRIORITY


def _detailed(pfc: str, category: str) -> PfcSeed:
    return PfcSeed(pfc, category, DETAILED_PRIORITY)


DEFAULT_PFC_SEEDS: tuple[PfcSeed, ...] = (
    _detailed('FOOD_AND_DRINK_GROCERIES', 'groceries'),
    _detailed('LOAN_PAYMENTS_CREDIT_CARD_PAYMENT', 'credit-card-payments'),
    _detailed('RENT_AND_UTILITIES_RENT', 'housing'),
    PfcSeed('INCOME', 'income'),
    PfcSeed('TRANSFER_IN', 'transfers'),
    PfcSeed('TRANSFER_OUT', 'transfers'),
    PfcSeed('FOOD_AND_DRINK', 'dining'),
    PfcSeed('ENTERTAINMENT', 'entertainment'),
    PfcSeed('GENERAL_MERCHANDISE', 'shopping'),
    PfcSeed('HOME_IMPROVEMENT', 'housing'),
    PfcSeed('MEDICAL', 'health'),
    PfcSeed('RENT_AND_UTILITIES', 'utilities'),
    PfcSeed('TRANSPORTATION', 'transport'),
    PfcSeed('TRAVEL', 'travel'),
)
"""Primaries not listed here (bank fees, general services, personal care, loan
payments other than cards, government) are left to the classifier."""
