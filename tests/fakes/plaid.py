"""Fake Plaid values and a recording `PlaidGateway`. Tokens here are obviously fake."""

from collections.abc import Sequence
from dataclasses import dataclass, field
from typing import Any

from goldman.core.errors import PlaidError
from goldman.core.ports import AccountInfo, ItemInfo, RecurringStream, SyncPage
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
    webhook: str | None = None


class FakePlaidGateway:
    """A `PlaidGateway` that records calls and serves Items from memory.

    `exchange_results` maps a public token to the Item it creates. `failures` maps a
    method name to the `PlaidError` it raises. Every call is appended to `calls` as
    `(method, kwargs)`, with `Secret`s revealed so tests can assert on them.

    `/transactions/sync` answers come from `script_sync`: for each (access token,
    cursor) a queue of pages or errors, served in order; the last one repeats.
    """

    def __init__(self) -> None:
        self.items: dict[str, FakeItem] = {}  # keyed by revealed access token
        self.exchange_results: dict[str, tuple[str, Secret]] = {}
        self.failures: dict[str, PlaidError] = {}
        self.calls: list[tuple[str, dict[str, Any]]] = []
        self.removed: list[str] = []
        self.refreshed: list[str] = []
        self.recurring: dict[str, list[RecurringStream]] = {}
        """Streams by revealed access token, for `recurring_transactions`."""
        self._sync: dict[tuple[str, str | None], list[SyncPage | PlaidError]] = {}
        self._link_tokens = 0

    def script_sync(
        self,
        access_token: str,
        cursor: str | None,
        *answers: SyncPage | PlaidError,
    ) -> None:
        """Answer `sync_transactions(access_token, cursor)` with `answers` in order."""
        self._sync[(access_token, cursor)] = list(answers)

    def script_pages(
        self, access_token: str, pages: Sequence[SyncPage], start: str | None = None
    ) -> None:
        """Chain `pages`: the first answers `start`, each next one the previous
        page's `next_cursor`."""
        cursor = start
        for page in pages:
            self.script_sync(access_token, cursor, page)
            cursor = page.next_cursor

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

    def update_webhook(self, access_token: Secret, url: str) -> None:
        self._record('update_webhook', access_token=access_token, url=url)
        self._item(access_token).webhook = url

    def sandbox_fire_webhook(self, access_token: Secret, webhook_code: str) -> None:
        self._record(
            'sandbox_fire_webhook', access_token=access_token, webhook_code=webhook_code
        )
        self._item(access_token)

    def sync_transactions(self, access_token: Secret, cursor: str | None) -> SyncPage:
        self._record('sync_transactions', access_token=access_token, cursor=cursor)
        answers = self._sync.get((access_token.reveal(), cursor))
        if not answers:
            raise PlaidError(
                f'Plaid transactions/sync failed: no fake page for cursor {cursor!r}',
                code='INVALID_FIELD',
            )
        answer = answers.pop(0) if len(answers) > 1 else answers[0]
        if isinstance(answer, PlaidError):
            raise answer
        return answer

    def refresh_transactions(self, access_token: Secret) -> None:
        self._record('refresh_transactions', access_token=access_token)
        self.refreshed.append(self._item(access_token).item_id)

    def recurring_transactions(
        self, access_token: Secret, account_ids: Sequence[str]
    ) -> list[RecurringStream]:
        self._record(
            'recurring_transactions',
            access_token=access_token,
            account_ids=list(account_ids),
        )
        self._item(access_token)
        return [
            s
            for s in self.recurring.get(access_token.reveal(), [])
            if s.account_id in account_ids
        ]
