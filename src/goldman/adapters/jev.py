"""Jev, TypeSafe's classifier, behind goldman's `Classifier` port.

One `Choice` question per transaction: the options are the transaction category
names (with their descriptions, when set). Only transaction fields are sent
(merchant, name, amount in whole dollars, Plaid's category, account type), never ids,
account numbers, or dates.
"""

import logging
from collections.abc import Sequence

from typesafe_sdk import (
    Choice,
    RetryPolicy,
    TypeSafeAPIConnectionError,
    TypeSafeAPIResponseValidationError,
    TypeSafeAuthenticationError,
    TypeSafeClient,
    TypeSafeError,
    TypeSafeInternalServerError,
    TypeSafePermissionDeniedError,
    TypeSafeRateLimitError,
)

from goldman.core.errors import ClassificationError
from goldman.core.models import Account, Transaction, TransactionCategory
from goldman.core.ports import ClassifierResult
from goldman.core.secrets import Secret

log = logging.getLogger(__name__)

QUESTION_ID = 'category'
INSTRUCTIONS = (
    'Pick the transaction category that best fits this bank transaction. '
    'Money going out is spending; money coming in is income or a refund.'
)

_AUTH_ERRORS = (TypeSafeAuthenticationError, TypeSafePermissionDeniedError)
_TRANSIENT_ERRORS = (
    TypeSafeRateLimitError,
    TypeSafeInternalServerError,
    TypeSafeAPIConnectionError,
    TypeSafeAPIResponseValidationError,
)


def build_state(txn: Transaction, account: Account) -> dict[str, str]:
    """What Jev sees about `txn`. Fields Plaid left empty are omitted."""
    state: dict[str, str] = {}
    if txn.merchant_name:
        state['merchant'] = txn.merchant_name
    state['name'] = txn.name
    state['direction'] = 'spend' if txn.amount.cents < 0 else 'income or refund'
    cents = abs(txn.amount.cents)
    state['amount_usd'] = str((cents + 50) // 100)
    pfc = [p for p in (txn.pfc_primary, txn.pfc_detailed) if p]
    if pfc:
        state['plaid_category'] = ' / '.join(pfc)
    state['account_type'] = ' / '.join(p for p in (account.type, account.subtype) if p)
    return state


def _map_error(e: TypeSafeError) -> ClassificationError:
    if isinstance(e, _AUTH_ERRORS):
        return ClassificationError('The TypeSafe API key was rejected', transient=False)
    return ClassificationError(
        f'{type(e).__name__}: {e}', transient=isinstance(e, _TRANSIENT_ERRORS)
    )


class JevClassifier:
    """Ask Jev which transaction category a transaction belongs to."""

    def __init__(
        self,
        api_key: Secret | None = None,
        *,
        model: str = 'jev-latest',
        timeout: float = 10.0,
        client: TypeSafeClient | None = None,
    ) -> None:
        if client is None:
            if api_key is None:
                raise ValueError('JevClassifier needs an API key or a client')
            client = TypeSafeClient(
                api_key=api_key.reveal(),
                model=model,
                timeout=timeout,
                retry=RetryPolicy(max_retries=2, timeout=30.0),
            )
        self._client = client

    def classify(
        self,
        txn: Transaction,
        categories: Sequence[TransactionCategory],
        account: Account,
    ) -> ClassifierResult:
        if not categories:
            raise ClassificationError('There are no categories to choose from')
        by_name = {c.name: c for c in categories}
        question = Choice(
            instructions=INSTRUCTIONS,
            criteria={c.name: c.description for c in categories},
        )
        try:
            response = self._client.system_one(
                state=build_state(txn, account), questions={QUESTION_ID: question}
            )
        except TypeSafeError as e:
            raise _map_error(e) from e
        answer = response.choices[QUESTION_ID]
        category = by_name.get(answer.choice)
        if category is None or category.transaction_category_id is None:
            raise ClassificationError(
                f'Jev returned an unknown category {answer.choice!r}', transient=False
            )
        return ClassifierResult(
            category.transaction_category_id, answer.confidence, response.model
        )

    def close(self) -> None:
        self._client.close()
