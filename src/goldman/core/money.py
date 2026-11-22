"""Exact amounts of money as signed integer cents.

Sign convention: positive means money in (a deposit, a refund), negative means
money out (a purchase). Plaid uses the opposite sign; `Money.from_plaid` is the
only place that flips it.
"""

import re
from collections.abc import Iterable
from dataclasses import dataclass
from decimal import ROUND_HALF_EVEN, Decimal, InvalidOperation
from typing import Self

from goldman.core.errors import CurrencyMismatchError, InvalidAmountError

_CURRENCY = re.compile(r'^[A-Z]{3}$')
_AMOUNT = re.compile(
    r'^(?P<sign>[-+])?\$?(?P<inner_sign>-)?'
    r'(?P<whole>\d{1,3}(?:,\d{3})+|\d*)'
    r'(?:\.(?P<fraction>\d{1,2}))?$'
)
_CENT = Decimal('0.01')
_SYMBOLS = {'USD': '$'}


@dataclass(frozen=True, slots=True)
class Money:
    """An amount in one currency, held as an `int` number of minor units (cents)."""

    cents: int
    currency: str = 'USD'

    def __post_init__(self) -> None:
        if not isinstance(self.cents, int) or isinstance(self.cents, bool):
            raise TypeError(
                f'Money cents must be an int, not {type(self.cents).__name__}'
            )
        if not isinstance(self.currency, str) or not _CURRENCY.match(self.currency):
            raise ValueError(
                f'Currency must be a 3-letter ISO code, got {self.currency!r}'
            )

    @classmethod
    def zero(cls, currency: str = 'USD') -> Self:
        return cls(0, currency)

    @classmethod
    def parse(cls, text: str, currency: str = 'USD') -> Self:
        """Parse user-typed text such as `'1,234.56'`, `'$5'`, or `'-0.01'`.

        Accepts an optional sign, an optional `$`, comma thousands separators, and
        at most two decimal places. Anything else raises `InvalidAmountError`.
        """
        if not isinstance(text, str):
            raise TypeError(f'Money.parse needs a str, not {type(text).__name__}')
        match = _AMOUNT.match(text.strip())
        if match is None:
            raise InvalidAmountError(f'Not an amount of money: {text!r}')
        sign, inner_sign = match['sign'], match['inner_sign']
        whole, fraction = match['whole'], match['fraction']
        if (sign and inner_sign) or (not whole and fraction is None):
            raise InvalidAmountError(f'Not an amount of money: {text!r}')
        cents = int(whole.replace(',', '') or '0') * 100 + int(
            (fraction or '0').ljust(2, '0')
        )
        negative = sign == '-' or inner_sign == '-'
        return cls(-cents if negative else cents, currency)

    @classmethod
    def from_plaid(
        cls, amount: float | Decimal | str | int, currency: str = 'USD'
    ) -> Self:
        """Convert a Plaid `amount` (positive = money out) to goldman's sign.

        Floats go through `str()` first: the SDK deserializes 2-decimal JSON numbers
        as floats, and `str()` of such a float round-trips exactly. Values with more
        than two places are rounded half-to-even.
        """
        if isinstance(amount, bool):
            raise TypeError('Money.from_plaid does not accept bool')
        try:
            value = amount if isinstance(amount, Decimal) else Decimal(str(amount))
        except InvalidOperation:
            raise InvalidAmountError(f'Not a Plaid amount: {amount!r}') from None
        if not value.is_finite():
            raise InvalidAmountError(f'Not a finite Plaid amount: {amount!r}')
        cents = int(value.quantize(_CENT, rounding=ROUND_HALF_EVEN) * 100)
        return cls(-cents, currency)

    @classmethod
    def sum(cls, amounts: Iterable['Money'], currency: str = 'USD') -> 'Money':
        """Add up `amounts`; an empty iterable gives zero in `currency`."""
        total = cls.zero(currency)
        for amount in amounts:
            total = total + amount
        return total

    def to_decimal(self) -> Decimal:
        return Decimal(self.cents).scaleb(-2)

    def format(self) -> str:
        """Render for people: `'$1,234.56'`, `'-$3.00'`, `'EUR 1.50'`."""
        sign = '-' if self.cents < 0 else ''
        symbol = _SYMBOLS.get(self.currency, f'{self.currency} ')
        whole, fraction = divmod(abs(self.cents), 100)
        return f'{sign}{symbol}{whole:,}.{fraction:02d}'

    def _check(self, other: object) -> 'Money':
        if not isinstance(other, Money):
            raise TypeError(f'Cannot combine Money with {type(other).__name__}')
        if other.currency != self.currency:
            raise CurrencyMismatchError(
                f'Cannot combine {self.currency} with {other.currency}'
            )
        return other

    def __add__(self, other: 'Money') -> 'Money':
        return Money(self.cents + self._check(other).cents, self.currency)

    def __sub__(self, other: 'Money') -> 'Money':
        return Money(self.cents - self._check(other).cents, self.currency)

    def __neg__(self) -> 'Money':
        return Money(-self.cents, self.currency)

    def __abs__(self) -> 'Money':
        return Money(abs(self.cents), self.currency)

    def __lt__(self, other: 'Money') -> bool:
        return self.cents < self._check(other).cents

    def __le__(self, other: 'Money') -> bool:
        return self.cents <= self._check(other).cents

    def __gt__(self, other: 'Money') -> bool:
        return self.cents > self._check(other).cents

    def __ge__(self, other: 'Money') -> bool:
        return self.cents >= self._check(other).cents
