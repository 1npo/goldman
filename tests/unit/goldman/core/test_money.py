from decimal import Decimal

import pytest

from goldman.core.errors import CurrencyMismatchError, InvalidAmountError
from goldman.core.money import Money


class TestMoney:
    def test_float_cents_raise_type_error(self):
        with pytest.raises(TypeError):
            Money(1.5)  # type: ignore[arg-type]

    def test_bool_cents_raise_type_error(self):
        with pytest.raises(TypeError):
            Money(True)

    @pytest.mark.parametrize('currency', ['usd', 'US', 'DOLLARS', ''], ids=repr)
    def test_bad_currency_code_raises_value_error(self, currency):
        with pytest.raises(ValueError):
            Money(100, currency)

    def test_same_cents_different_currency_are_not_equal(self):
        assert Money(100, 'USD') != Money(100, 'EUR')


class TestParse:
    @pytest.mark.parametrize(
        ('text', 'cents'),
        [
            ('12.34', 1234),
            ('-0.01', -1),
            ('1,234.56', 123456),
            ('$5', 500),
            ('-$3.00', -300),
            ('$-3.00', -300),
            ('0', 0),
            ('7.5', 750),
            ('.99', 99),
            ('  42.00 ', 4200),
            ('1,000,000', 100000000),
            ('+2.50', 250),
        ],
        ids=[
            'plain',
            'negative-cent',
            'thousands-separator',
            'dollar-sign-whole',
            'minus-before-sign',
            'minus-after-sign',
            'zero',
            'one-decimal-place',
            'no-leading-digit',
            'surrounding-space',
            'millions',
            'explicit-plus',
        ],
    )
    def test_valid_text_parses_to_exact_cents(self, text, cents):
        result = Money.parse(text)

        assert result == Money(cents)

    @pytest.mark.parametrize(
        'text',
        ['1.234', 'abc', '', '$', '1,23.00', '12,34', '1.2.3', '--1', '1e3', 'NaN', '5$'],
        ids=[
            'three-decimal-places',
            'letters',
            'empty',
            'sign-only',
            'misplaced-comma',
            'comma-as-decimal',
            'two-points',
            'double-minus',
            'exponent',
            'nan',
            'trailing-sign',
        ],
    )
    def test_invalid_text_raises_invalid_amount(self, text):
        with pytest.raises(InvalidAmountError):
            Money.parse(text)

    @pytest.mark.parametrize('value', [12.34, 12, Decimal('12.34')], ids=repr)
    def test_non_string_raises_type_error(self, value):
        with pytest.raises(TypeError):
            Money.parse(value)  # type: ignore[arg-type]

    def test_currency_is_kept(self):
        result = Money.parse('1.00', 'EUR')

        assert result == Money(100, 'EUR')


class TestFromPlaid:
    @pytest.mark.parametrize(
        ('amount', 'cents'),
        [
            (12.34, -1234),
            (-500.0, 50000),
            (0.1, -10),
            (1234567.89, -123456789),
            (Decimal('9.99'), -999),
            ('19.95', -1995),
            (0, 0),
            (25, -2500),
        ],
        ids=[
            'float-outflow',
            'float-inflow',
            'float-not-exact-in-binary',
            'large-float',
            'decimal',
            'string',
            'int-zero',
            'int',
        ],
    )
    def test_flips_sign_so_positive_means_money_in(self, amount, cents):
        result = Money.from_plaid(amount)

        assert result == Money(cents)

    def test_more_than_two_places_rounds_half_even(self):
        assert Money.from_plaid('0.125') == Money(-12)
        assert Money.from_plaid('0.135') == Money(-14)

    @pytest.mark.parametrize(
        'amount', [float('nan'), float('inf'), 'abc'], ids=['nan', 'inf', 'text']
    )
    def test_non_finite_or_garbage_raises_invalid_amount(self, amount):
        with pytest.raises(InvalidAmountError):
            Money.from_plaid(amount)

    def test_bool_raises_type_error(self):
        with pytest.raises(TypeError):
            Money.from_plaid(True)  # type: ignore[arg-type]

    def test_currency_is_kept(self):
        assert Money.from_plaid(1.0, 'CAD') == Money(-100, 'CAD')


class TestArithmetic:
    def test_add_sums_cents(self):
        assert Money(150) + Money(-25) == Money(125)

    def test_sub_subtracts_cents(self):
        assert Money(150) - Money(200) == Money(-50)

    def test_neg_flips_sign(self):
        assert -Money(300) == Money(-300)

    def test_abs_drops_sign(self):
        assert abs(Money(-300)) == Money(300)

    def test_add_mismatched_currency_raises(self):
        with pytest.raises(CurrencyMismatchError):
            Money(1, 'USD') + Money(1, 'EUR')

    def test_sub_mismatched_currency_raises(self):
        with pytest.raises(CurrencyMismatchError):
            Money(1, 'USD') - Money(1, 'EUR')

    def test_add_non_money_raises_type_error(self):
        with pytest.raises(TypeError):
            Money(1) + 1  # type: ignore[operator]


class TestComparison:
    def test_orders_by_cents(self):
        assert Money(-5) < Money(0) < Money(5)
        assert Money(5) <= Money(5)
        assert Money(6) > Money(5)
        assert Money(5) >= Money(5)

    def test_sorted_orders_amounts(self):
        assert sorted([Money(3), Money(-1), Money(2)]) == [Money(-1), Money(2), Money(3)]

    def test_compare_mismatched_currency_raises(self):
        with pytest.raises(CurrencyMismatchError):
            _ = Money(1, 'USD') < Money(2, 'EUR')

    def test_compare_with_int_raises_type_error(self):
        with pytest.raises(TypeError):
            _ = Money(1) < 2  # type: ignore[operator]


class TestZero:
    def test_zero_has_no_cents(self):
        assert Money.zero() == Money(0)
        assert Money.zero('EUR') == Money(0, 'EUR')


class TestSum:
    def test_sums_amounts(self):
        assert Money.sum([Money(100), Money(250), Money(-50)]) == Money(300)

    def test_empty_is_zero_in_given_currency(self):
        assert Money.sum([], 'EUR') == Money(0, 'EUR')

    def test_mismatched_currency_raises(self):
        with pytest.raises(CurrencyMismatchError):
            Money.sum([Money(1, 'EUR')])


class TestFormat:
    @pytest.mark.parametrize(
        ('money', 'text'),
        [
            (Money(123456), '$1,234.56'),
            (Money(-300), '-$3.00'),
            (Money(0), '$0.00'),
            (Money(5), '$0.05'),
            (Money(-1), '-$0.01'),
            (Money(123456789012), '$1,234,567,890.12'),
            (Money(150, 'EUR'), 'EUR 1.50'),
            (Money(-150, 'EUR'), '-EUR 1.50'),
        ],
        ids=[
            'positive',
            'negative',
            'zero',
            'cents-only',
            'negative-cent',
            'large',
            'eur',
            'eur-negative',
        ],
    )
    def test_formats_with_symbol_and_separators(self, money, text):
        assert money.format() == text

    def test_format_round_trips_through_parse(self):
        assert Money.parse(Money(-123456).format()) == Money(-123456)


class TestToDecimal:
    def test_returns_exact_decimal(self):
        assert Money(-1234).to_decimal() == Decimal('-12.34')
