"""goldman's exception hierarchy.

Messages must never contain secret values. Pass a `Secret` (whose `str` is
`Secret('***')`) or an identifier such as an `item_id`, never a revealed value.
"""


class GoldmanError(Exception):
    """Base class for every error goldman raises on purpose."""


class ConfigError(GoldmanError):
    """The configuration is missing, malformed, or lacks a required key."""


class SecretError(GoldmanError):
    """A secret is unset, unreadable, or placed somewhere it must not be."""


class CurrencyMismatchError(GoldmanError):
    """Two amounts in different currencies were combined or compared."""


class InvalidAmountError(GoldmanError, ValueError):
    """Text or a number could not be turned into an exact amount of money."""


class TokenStoreError(GoldmanError):
    """`token.json` could not be read or written."""


class PlaidError(GoldmanError):
    """A Plaid API call failed.

    `code` is Plaid's `error_code` when known. `transient` is true when retrying
    the same call later may succeed (rate limits, Plaid-side outages).
    """

    def __init__(self, message: str, *, code: str | None = None, transient: bool = False):
        super().__init__(message)
        self.code = code
        self.transient = transient


class ItemLoginRequiredError(PlaidError):
    """The Item needs the user to log in again through Link update mode."""

    def __init__(self, message: str):
        super().__init__(message, code='ITEM_LOGIN_REQUIRED', transient=False)


class ClassificationError(GoldmanError):
    """The classifier failed to return a usable category.

    `transient` is true when asking again later may succeed.
    """

    def __init__(self, message: str, *, transient: bool = False):
        super().__init__(message)
        self.transient = transient


class NotifierError(GoldmanError):
    """A notification (email) could not be sent."""


class MessageSourceError(GoldmanError):
    """Pulling, acking, or extending webhook messages failed.

    `transient` is true when trying again later may succeed (an outage, a network
    error); false for problems that need fixing (permission denied, no such
    subscription).
    """

    def __init__(self, message: str, *, transient: bool = False):
        super().__init__(message)
        self.transient = transient


class InvalidWebhookError(GoldmanError):
    """A webhook message lacks the fields goldman needs (its type and code)."""


class RepositoryError(GoldmanError):
    """The database refused or failed an operation."""


class NotFoundError(RepositoryError, LookupError):
    """A record, or a record it refers to, does not exist."""


class DuplicateError(RepositoryError):
    """A record with the same unique key (such as a category name) already exists."""


class BudgetError(GoldmanError):
    """A category or budget change was refused (unknown category, no budget to end)."""


class ExportFormatError(GoldmanError):
    """An order-history export can't be read: not a zip, a missing file, or a changed
    header. The message names what is missing."""


class RuleError(GoldmanError):
    """A classification rule is invalid (empty pattern, regex that doesn't compile)."""
