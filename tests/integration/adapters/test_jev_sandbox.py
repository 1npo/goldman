"""Calls the real Jev (TypeSafe) API. Opt-in: `uv run pytest -m sandbox`.

The API key comes from the environment variable `TYPESAFE_API_KEY`. Sends one
made-up transaction.
"""

import os

import pytest

from goldman.adapters.jev import JevClassifier
from goldman.app.config import resolve_secret, secret_is_set
from goldman.core.models import Category
from tests import builders

pytestmark = [pytest.mark.sandbox, pytest.mark.enable_socket]


class TestJevClassifierSandbox:
    def test_classifies_a_grocery_purchase(self):
        if not secret_is_set('typesafe-api-key', os.environ):
            pytest.skip('TYPESAFE_API_KEY is not set')
        categories = [
            Category(
                'groceries', description='Supermarkets and food stores', category_id=1
            ),
            Category(
                'dining', description='Restaurants, bars, and coffee shops', category_id=2
            ),
            Category(
                'transport', description='Fuel, transit, and rideshare', category_id=3
            ),
        ]
        classifier = JevClassifier(resolve_secret('typesafe-api-key', os.environ))

        result = classifier.classify(
            builders.transaction(), categories, builders.account()
        )

        assert result.category_id in {1, 2, 3}
        assert 0.0 <= result.confidence <= 1.0
