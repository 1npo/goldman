"""Small helpers shared by test modules."""

import re

ANSI = re.compile(r'\x1b\[[0-9;]*m')

CLEARED_ENV = (
    'XDG_CONFIG_HOME',
    'XDG_DATA_HOME',
    'GOLDMAN_CONFIG',
    'GOLDMAN_DATABASE',
    'GOLDMAN_TOKEN_FILE',
    'GOLDMAN_LOG_LEVEL',
    'PLAID_ENV',
    'PLAID_CLIENT_ID',
    'PLAID_SECRET',
    'SMTP_PASSWORD',
    'TYPESAFE_API_KEY',
    'GCP_HOME_KEY',
    'PLAID_CLIENT_ID_COMMAND',
    'PLAID_SECRET_COMMAND',
    'SMTP_PASSWORD_COMMAND',
    'TYPESAFE_API_KEY_COMMAND',
    'GCP_HOME_KEY_COMMAND',
    'CREDENTIALS_DIRECTORY',
)
"""Variables a CLI test sets to None, so the real environment cannot leak in."""


def plain(text: str) -> str:
    """`text` without ANSI colour codes (typer adds them when GITHUB_ACTIONS is set)."""
    return ANSI.sub('', text)
