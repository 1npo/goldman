"""Fake Plaid values and a recording `PlaidGateway`. Tokens here are obviously fake."""

from dataclasses import dataclass, field
from typing import Any

from goldman.core.errors import PlaidError
from goldman.core.ports import AccountInfo, ItemInfo
from goldman.core.secrets import Secret

FAKE_ACCESS_TOKEN = 'access-sandbox-00000000-test'


def fake_access_token(n: int) -> str:
    """A distinct fake access token per `n`, all derived from `FAKE_ACCESS_TOKEN`."""
    return FAKE_ACCESS_TOKEN.replace('00000000', f'{n:08d}')


@dataclass
class FakeItem:
    item_id: str
    institution_id: str | None = 'ins_109508'
    institution_name: str | None = 'First Platypus Bank'
    accounts: list[AccountInfo] = field(default_factory=list)
    error_code: str | None = None


class FakePlaidGateway:
    """A `PlaidGateway` that records calls and serves Items from memory.

    `exchange_results` maps a public token to the Item it creates. `failures` maps a
    method name to the `PlaidError` it raises. Every call is appended to `calls` as
    `(method, kwargs)`, with `Secret`s revealed so tests can assert on them.
    """

    def __init__(self) -> None:
        self.items: dict[str, FakeItem] = {}  # keyed by revealed access token
        self.exchange_results: dict[str, tuple[str, Secret]] = {}
        self.failures: dict[str, PlaidError] = {}
        self.calls: list[tuple[str, dict[str, Any]]] = []
        self.removed: list[str] = []
        self._link_tokens = 0

    def add_item(
        self, access_token: str, item: FakeItem, public_token: str | None = None
    ):
        self.items[access_token] = item
        if public_token is not None:
            self.exchange_results[public_token] = (item.item_id, Secret(access_token))

    def _record(self, method: str, **kwargs: Any) -> None:
        revealed = {
            k: v.reveal() if isinstance(v, Secret) else v for k, v in kwargs.items()
        }
        self.calls.append((method, revealed))
        if method in self.failures:
            raise self.failures[method]

    def called(self, method: str) -> list[dict[str, Any]]:
        return [kwargs for name, kwargs in self.calls if name == method]

    def _item(self, access_token: Secret) -> FakeItem:
        item = self.items.get(access_token.reveal())
        if item is None:
            raise PlaidError(
                'Plaid item/get failed (ITEM_NOT_FOUND)', code='ITEM_NOT_FOUND'
            )
        return item

    def create_link_token(
        self, *, user_id: str, access_token: Secret | None = None
    ) -> str:
        self._record('create_link_token', user_id=user_id, access_token=access_token)
        self._link_tokens += 1
        return f'link-sandbox-{self._link_tokens}'

    def exchange_public_token(self, public_token: str) -> tuple[str, Secret]:
        self._record('exchange_public_token', public_token=public_token)
        if public_token not in self.exchange_results:
            raise PlaidError('Plaid exchange failed', code='INVALID_PUBLIC_TOKEN')
        return self.exchange_results[public_token]

    def get_item(self, access_token: Secret) -> ItemInfo:
        self._record('get_item', access_token=access_token)
        item = self._item(access_token)
        return ItemInfo(item.item_id, item.institution_id, item.error_code)

    def get_accounts(self, access_token: Secret) -> list[AccountInfo]:
        self._record('get_accounts', access_token=access_token)
        return list(self._item(access_token).accounts)

    def get_institution_name(self, institution_id: str) -> str | None:
        self._record('get_institution_name', institution_id=institution_id)
        for item in self.items.values():
            if item.institution_id == institution_id:
                return item.institution_name
        return None

    def remove_item(self, access_token: Secret) -> None:
        self._record('remove_item', access_token=access_token)
        item = self._item(access_token)
        del self.items[access_token.reveal()]
        self.removed.append(item.item_id)

    def sandbox_reset_login(self, access_token: Secret) -> None:
        self._record('sandbox_reset_login', access_token=access_token)
        self._item(access_token).error_code = 'ITEM_LOGIN_REQUIRED'
