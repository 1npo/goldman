"""Pulls from the real Pub/Sub subscription. Opt-in: `uv run pytest -m sandbox`.

Credentials come from `GCP_HOME_KEY` (the goldman-home key). Nothing is acked: a
message pulled here is handed straight back for redelivery.
"""

import os

import pytest

from goldman.app import container
from goldman.app.config import load_config, secret_is_set

pytestmark = [pytest.mark.sandbox, pytest.mark.enable_socket]


class TestPubSubSandbox:
    def test_pull_reaches_the_subscription(self):
        if not secret_is_set('gcp-home-key', os.environ):
            pytest.skip('GCP_HOME_KEY is not set')
        source = container.build_message_source(load_config(None, os.environ))

        messages = source.pull(1, 5.0)
        source.extend([m.ack_id for m in messages], 0)

        assert source.describe().endswith('/subscriptions/goldman-plaid')
