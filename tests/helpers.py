"""Small helpers shared by test modules."""

import json
import re
from pathlib import Path
from typing import Any

from goldman.core.models import Category, TransactionCategory
from goldman.core.repositories import UnitOfWork

ANSI = re.compile(r'\x1b\[[0-9;]*m')

CLEARED_ENV = (
    'XDG_CONFIG_HOME',
    'XDG_DATA_HOME',
    'GOLDMAN_CONFIG',
    'GOLDMAN_DATABASE',
    'GOLDMAN_TOKEN_ENTRY',
    'GOLDMAN_LOG_LEVEL',
    'PLAID_ENV',
    'PLAID_CLIENT_ID',
    'PLAID_SECRET',
    'SMTP_PASSWORD',
    'TYPESAFE_API_KEY',
    'GCP_HOME_KEY',
    'PASSWORD_STORE_DIR',
    'PASSWORD_STORE_KEY',
    'PASSWORD_STORE_GPG_OPTS',
    'XDG_RUNTIME_DIR',
)
"""Variables a CLI test sets to None, so the real environment cannot leak in."""


def plain(text: str) -> str:
    """`text` without ANSI colour codes (typer adds them when GITHUB_ACTIONS is set)."""
    return ANSI.sub('', text)


FIXTURES = Path(__file__).parent / 'fixtures'


def plaid_fixture(name: str) -> dict[str, Any]:
    """A Plaid response from `tests/fixtures/plaid/<name>.json`."""
    return json.loads((FIXTURES / 'plaid' / f'{name}.json').read_text())


def add_category(
    uow: UnitOfWork, name: str, *, counts_toward_spend: bool = True
) -> tuple[Category, TransactionCategory]:
    """A budget category and a transaction category of the same name under it: the
    shape `goldman budget init` gives, and what most tests want."""
    budget = uow.categories.add(Category(name, counts_toward_spend=counts_toward_spend))
    assert budget.category_id is not None
    return budget, uow.transaction_categories.add(
        TransactionCategory(name, budget.category_id)
    )
