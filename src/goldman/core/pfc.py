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
    _detailed('FOOD_AND_DRINK_GROCERIES', 'Groceries'),
    _detailed('LOAN_PAYMENTS_CREDIT_CARD_PAYMENT', 'Credit card payments'),
    _detailed('RENT_AND_UTILITIES_RENT', 'Housing'),
    PfcSeed('INCOME', 'Income'),
    PfcSeed('TRANSFER_IN', 'Transfers'),
    PfcSeed('TRANSFER_OUT', 'Transfers'),
    PfcSeed('FOOD_AND_DRINK', 'Dining'),
    PfcSeed('ENTERTAINMENT', 'Entertainment'),
    PfcSeed('GENERAL_MERCHANDISE', 'Shopping'),
    PfcSeed('HOME_IMPROVEMENT', 'Housing'),
    PfcSeed('MEDICAL', 'Health'),
    PfcSeed('RENT_AND_UTILITIES', 'Utilities'),
    PfcSeed('TRANSPORTATION', 'Transport'),
    PfcSeed('TRAVEL', 'Travel'),
)
"""Primaries not listed here (bank fees, general services, personal care, loan
payments other than cards, government) are left to the classifier."""
