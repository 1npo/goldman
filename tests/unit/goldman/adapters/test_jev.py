from types import SimpleNamespace
from unittest.mock import MagicMock

import httpx2
import pytest
from typesafe_sdk import (
    TypeSafeAuthenticationError,
    TypeSafeBadRequestError,
    TypeSafeRateLimitError,
)

from goldman.adapters.jev import QUESTION_ID, JevClassifier, build_state
from goldman.core.errors import ClassificationError
from goldman.core.models import TransactionCategory
from goldman.core.money import Money
from tests import builders

CATEGORIES = [
    TransactionCategory(
        'utility-electric', 9, description='Power bills', transaction_category_id=1
    ),
    TransactionCategory('dining', 9, transaction_category_id=2),
]
ACCOUNT = builders.account()


def response(choice: str, confidence: float = 0.9, model: str = 'jev-test'):
    answer = SimpleNamespace(choice=choice, confidence=confidence)
    return SimpleNamespace(choices={QUESTION_ID: answer}, model=model)


def api_error(cls, status: int):
    return cls(status, {}, httpx2.Headers(), 'boom')


@pytest.fixture
def client() -> MagicMock:
    return MagicMock(name='typesafe_client')


class TestBuildState:
    def test_describes_the_transaction_with_whole_dollars(self):
        txn = builders.transaction(spend='12.60')

        state = build_state(txn, ACCOUNT)

        assert state == {
            'merchant': "Trader Joe's",
            'name': 'TRADER JOES #123',
            'direction': 'spend',
            'amount_usd': '13',
            'plaid_category': 'FOOD_AND_DRINK / FOOD_AND_DRINK_GROCERIES',
            'account_type': 'depository / checking',
        }

    def test_refund_is_marked_as_money_in(self):
        txn = builders.transaction(amount=Money(2500))

        assert build_state(txn, ACCOUNT)['direction'] == 'income or refund'

    def test_missing_fields_are_left_out(self):
        txn = builders.transaction(
            merchant_name=None, pfc_primary=None, pfc_detailed=None
        )
        account = builders.account(subtype=None)

        state = build_state(txn, account)

        assert 'merchant' not in state
        assert 'plaid_category' not in state
        assert state['account_type'] == 'depository'

    def test_sends_no_ids_or_account_numbers(self):
        state = build_state(builders.transaction(), ACCOUNT)

        assert not any(k in state for k in ('transaction_id', 'account_id', 'mask'))


class TestJevClassifier:
    def test_returns_the_category_the_model_picked(self, client):
        client.system_one.return_value = response('utility-electric', 0.93)

        result = JevClassifier(client=client).classify(
            builders.transaction(), CATEGORIES, ACCOUNT
        )

        assert (result.transaction_category_id, result.confidence, result.model) == (
            1,
            0.93,
            'jev-test',
        )

    def test_sends_category_names_with_their_descriptions_as_choices(self, client):
        client.system_one.return_value = response('dining')

        JevClassifier(client=client).classify(builders.transaction(), CATEGORIES, ACCOUNT)

        questions = client.system_one.call_args.kwargs['questions']
        assert questions[QUESTION_ID].criteria == {
            'utility-electric': 'Power bills',
            'dining': None,
        }

    def test_unknown_choice_is_a_permanent_error(self, client):
        client.system_one.return_value = response('Gambling')

        with pytest.raises(ClassificationError, match='unknown') as caught:
            JevClassifier(client=client).classify(
                builders.transaction(), CATEGORIES, ACCOUNT
            )

        assert caught.value.transient is False

    @pytest.mark.parametrize(
        ('error', 'transient'),
        [
            (api_error(TypeSafeRateLimitError, 429), True),
            (api_error(TypeSafeBadRequestError, 400), False),
            (api_error(TypeSafeAuthenticationError, 401), False),
        ],
        ids=['rate-limit', 'bad-request', 'auth'],
    )
    def test_sdk_errors_map_to_classification_errors(self, client, error, transient):
        client.system_one.side_effect = error

        with pytest.raises(ClassificationError) as caught:
            JevClassifier(client=client).classify(
                builders.transaction(), CATEGORIES, ACCOUNT
            )

        assert caught.value.transient is transient

    def test_auth_error_message_blames_the_key_without_echoing_it(self, client):
        client.system_one.side_effect = api_error(TypeSafeAuthenticationError, 401)

        with pytest.raises(ClassificationError, match='API key'):
            JevClassifier(client=client).classify(
                builders.transaction(), CATEGORIES, ACCOUNT
            )

    def test_no_categories_raises_without_calling_jev(self, client):
        with pytest.raises(ClassificationError, match='categories'):
            JevClassifier(client=client).classify(builders.transaction(), [], ACCOUNT)

        client.system_one.assert_not_called()
