import pytest

from goldman.core.errors import (
    ClassificationError,
    ConfigError,
    CurrencyMismatchError,
    DuplicateError,
    GoldmanError,
    InvalidAmountError,
    ItemLoginRequiredError,
    NotFoundError,
    NotifierError,
    PlaidError,
    RepositoryError,
    SecretError,
    TokenStoreError,
)


class TestGoldmanError:
    @pytest.mark.parametrize(
        'error_class',
        [
            ConfigError,
            SecretError,
            CurrencyMismatchError,
            InvalidAmountError,
            TokenStoreError,
            PlaidError,
            ItemLoginRequiredError,
            ClassificationError,
            NotifierError,
            RepositoryError,
            NotFoundError,
            DuplicateError,
        ],
        ids=lambda cls: cls.__name__,
    )
    def test_every_domain_error_is_a_goldman_error(self, error_class):
        assert issubclass(error_class, GoldmanError)

    def test_invalid_amount_is_also_a_value_error(self):
        assert issubclass(InvalidAmountError, ValueError)

    def test_not_found_is_a_repository_error_and_lookup_error(self):
        assert issubclass(NotFoundError, RepositoryError)
        assert issubclass(NotFoundError, LookupError)


class TestPlaidError:
    def test_keeps_code_and_transient_flag(self):
        error = PlaidError('rate limited', code='RATE_LIMIT_EXCEEDED', transient=True)

        assert error.code == 'RATE_LIMIT_EXCEEDED'
        assert error.transient is True
        assert str(error) == 'rate limited'

    def test_defaults_to_permanent_without_code(self):
        error = PlaidError('boom')

        assert error.code is None
        assert error.transient is False


class TestItemLoginRequiredError:
    def test_is_permanent_plaid_error_with_its_code(self):
        error = ItemLoginRequiredError('login needed for item-1')

        assert isinstance(error, PlaidError)
        assert error.code == 'ITEM_LOGIN_REQUIRED'
        assert error.transient is False
