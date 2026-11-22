"""Protocols for the external services goldman talks to, and the domain types they use.

Adapters implement these; tests use fakes from `tests/fakes/`. Nothing here imports
an SDK: values cross the boundary as goldman dataclasses and `Secret`s.
"""

from dataclasses import dataclass
from typing import Protocol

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
