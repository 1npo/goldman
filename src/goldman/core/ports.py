"""Protocols for the external services goldman talks to, and the domain types they use.

Adapters implement these; tests use fakes from `tests/fakes/`. Nothing here imports
an SDK: values cross the boundary as goldman dataclasses and `Secret`s.
"""

from collections.abc import Mapping, Sequence
from dataclasses import dataclass, field
from datetime import date
from typing import Protocol

from goldman.core.models import Account, SentLogKey, Transaction, TransactionCategory
from goldman.core.money import Money
from goldman.core.secrets import Secret


@dataclass(frozen=True, slots=True)
class ItemInfo:
    """Non-secret state of one Plaid Item, from `/item/get`."""

    item_id: str
    institution_id: str | None
    error_code: str | None = None


@dataclass(frozen=True, slots=True)
class AccountInfo:
    """One account on an Item, from `/accounts/get`."""

    account_id: str
    name: str
    official_name: str | None
    mask: str | None
    type: str
    subtype: str | None
    current_balance: Money | None = None
    available_balance: Money | None = None
    credit_limit: Money | None = None
    """Balances as Plaid reports them (not in goldman's money-in sign): on a credit
    or loan account the current balance is what is owed."""


@dataclass(frozen=True, slots=True)
class PlaidTransaction:
    """One transaction as `/transactions/sync` reports it, in goldman's sign
    (`amount` positive = money in). `raw_json` is Plaid's whole record as JSON."""

    transaction_id: str
    account_id: str
    pending_transaction_id: str | None
    amount: Money
    date: date
    authorized_date: date | None
    name: str
    merchant_name: str | None
    pfc_primary: str | None
    pfc_detailed: str | None
    pending: bool
    raw_json: str


@dataclass(frozen=True, slots=True)
class RecurringStream:
    """A repeating charge or deposit Plaid found, from `/transactions/recurring/get`.

    Amounts are in goldman's sign (an outflow is negative). `frequency` is Plaid's
    name: WEEKLY, BIWEEKLY, SEMI_MONTHLY, MONTHLY, ANNUALLY, or UNKNOWN. `status` is
    MATURE, EARLY_DETECTION, TOMBSTONED, or UNKNOWN.
    """

    stream_id: str
    account_id: str
    description: str
    merchant_name: str | None
    frequency: str
    average_amount: Money
    last_amount: Money
    first_date: date
    last_date: date
    predicted_next_date: date | None
    is_active: bool
    status: str
    inflow: bool

    @property
    def name(self) -> str:
        return self.merchant_name or self.description


@dataclass(frozen=True, slots=True)
class SyncPage:
    """One page of `/transactions/sync`. `removed` holds transaction ids.

    `next_cursor` is empty when Plaid has no data for the Item yet.
    """

    added: tuple[PlaidTransaction, ...]
    modified: tuple[PlaidTransaction, ...]
    removed: tuple[str, ...]
    accounts: tuple[AccountInfo, ...]
    next_cursor: str
    has_more: bool


class PlaidGateway(Protocol):
    """The Plaid calls goldman makes. Errors raise `PlaidError` (or a subclass)."""

    def create_link_token(
        self, *, user_id: str, access_token: Secret | None = None
    ) -> str:
        """A Link token for linking a new Item, or update mode for `access_token`."""
        ...

    def exchange_public_token(self, public_token: str) -> tuple[str, Secret]:
        """Exchange Link's public token; returns `(item_id, access_token)`."""
        ...

    def get_item(self, access_token: Secret) -> ItemInfo: ...

    def get_accounts(self, access_token: Secret) -> list[AccountInfo]: ...

    def get_institution_name(self, institution_id: str) -> str | None: ...

    def remove_item(self, access_token: Secret) -> None:
        """Call `/item/remove`; the access token stops working."""
        ...

    def sandbox_reset_login(self, access_token: Secret) -> None:
        """Sandbox only: force the Item into `ITEM_LOGIN_REQUIRED` to try update mode."""
        ...

    def update_webhook(self, access_token: Secret, url: str) -> None:
        """Send the Item's webhooks to `url` (`/item/webhook/update`). Plaid confirms
        with an `ITEM/WEBHOOK_UPDATE_ACKNOWLEDGED` webhook to the new URL."""
        ...

    def sandbox_fire_webhook(self, access_token: Secret, webhook_code: str) -> None:
        """Sandbox only: make Plaid send the Item a `TRANSACTIONS` webhook with
        `webhook_code` (`/sandbox/item/fire_webhook`)."""
        ...

    def sync_transactions(self, access_token: Secret, cursor: str | None) -> SyncPage:
        """One page of `/transactions/sync` after `cursor` (None: from the start).

        Fails with code `TRANSACTIONS_SYNC_MUTATION_DURING_PAGINATION` when the data
        changed between pages; the caller restarts from its first cursor.
        """
        ...

    def refresh_transactions(self, access_token: Secret) -> None:
        """Ask Plaid to fetch new transactions now (`/transactions/refresh`, a paid
        add-on). New data arrives on a later sync."""
        ...

    def recurring_transactions(
        self, access_token: Secret, account_ids: Sequence[str]
    ) -> list[RecurringStream]:
        """Repeating deposits and charges on `account_ids`
        (`/transactions/recurring/get`; needs about 180 days of history)."""
        ...


@dataclass(frozen=True, slots=True)
class ClassifierResult:
    """The classifier's pick: a transaction category id, how sure it is (0 to 1), and
    the model."""

    transaction_category_id: int
    confidence: float
    model: str | None = None


class Classifier(Protocol):
    """Picks a transaction category for a transaction (Jev, or a fake)."""

    def classify(
        self,
        txn: Transaction,
        categories: Sequence[TransactionCategory],
        account: Account,
    ) -> ClassifierResult:
        """Raises `ClassificationError` when no usable answer comes back. The answer's
        `transaction_category_id` is one of `categories`."""
        ...


@dataclass(frozen=True, slots=True)
class Notification:
    """One message to the user. `key` is what the sent log dedupes on.

    `covers` are further keys the message stands for: once it is sent they are
    logged as sent too (an alert naming 100% also covers 50% and 80%)."""

    subject: str
    text: str
    html: str
    key: SentLogKey
    covers: tuple[SentLogKey, ...] = ()

    @property
    def kind(self) -> str:
        return self.key.kind


class Notifier(Protocol):  # implemented by adapters/email.py and tests/fakes
    def send(self, notification: Notification) -> None:
        """Deliver `notification`. Raises `NotifierError` when it can't be sent."""
        ...


@dataclass(frozen=True, slots=True)
class InboundMessage:
    """One message pulled from the webhook queue. `ack_id` acknowledges it;
    `data` is the webhook's JSON body as the relay received it."""

    ack_id: str
    data: bytes
    attributes: Mapping[str, str] = field(default_factory=dict)
    message_id: str | None = None
    delivery_attempt: int | None = None
    """How many times the queue has delivered it, when the queue tracks that."""


class MessageSource(Protocol):  # implemented by adapters/pubsub.py and tests/fakes
    """A queue of webhook messages with explicit acknowledgement.

    Every method raises `MessageSourceError` when the queue can't be reached.
    """

    def pull(self, max_messages: int, timeout_s: float) -> list[InboundMessage]:
        """Up to `max_messages`, waiting at most about `timeout_s` for the first.
        An empty list means nothing arrived."""
        ...

    def ack(self, ack_ids: Sequence[str]) -> None:
        """Acknowledge: the queue won't deliver these messages again."""
        ...

    def extend(self, ack_ids: Sequence[str], seconds: int) -> None:
        """Hold these messages `seconds` more before the queue redelivers them;
        0 releases them for redelivery now."""
        ...


# --- Order-history exports ---------------------------------------------------------


@dataclass(frozen=True, slots=True)
class ExportOrderLine:
    """One line of an Amazon order, as read from the export. `total` is what the line
    cost including tax, as a positive amount; `ship_date` is None until it ships."""

    order_id: str
    asin: str
    product_name: str
    order_date: date
    ship_date: date | None
    total: Money
    card_last4: str | None
    """The last four digits of the card that paid, when the export names one."""
    raw: Mapping[str, str]
    """The columns goldman keeps (no addresses), as the export had them."""


@dataclass(frozen=True, slots=True)
class ExportRefund:
    order_id: str
    amount: Money
    """Positive: money back."""
    refund_date: date


@dataclass(frozen=True, slots=True)
class OrderExport:
    """What a parser read from an export: the lines and refunds kept, how many rows
    it read, and how many it skipped for each reason."""

    lines: tuple[ExportOrderLine, ...]
    refunds: tuple[ExportRefund, ...]
    rows_read: int
    skipped: Mapping[str, int] = field(default_factory=dict)
