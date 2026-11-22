"""Linking, repairing, and removing Items, independent of the web page and CLI.

Errors that the caller should show to the user are raised as `LinkError`, with an
HTTP-style `status` and a stable `code`. Access tokens never appear in a message.
"""

import logging
from collections.abc import Callable, Sequence
from dataclasses import dataclass, replace
from typing import Any, TextIO

from goldman.adapters.token_store import TokenAccount, TokenEntry, TokenStore
from goldman.core.clock import Clock
from goldman.core.errors import PlaidError, TokenStoreError
from goldman.core.ports import AccountInfo, PlaidGateway
from goldman.core.secrets import Secret

log = logging.getLogger(__name__)

USER_ID = 'goldman-local'


class LinkError(Exception):
    def __init__(self, status: int, code: str, message: str):
        super().__init__(message)
        self.status, self.code, self.message = status, code, message


def _plaid_link_error(e: PlaidError) -> LinkError:
    return LinkError(502, e.code or 'PLAID_ERROR', str(e))


@dataclass(slots=True)
class PendingLink:
    """The last Link token handed out, for re-opening Link after an OAuth redirect."""

    link_token: str
    item_id: str | None


def _token_accounts(accounts: Sequence[AccountInfo]) -> tuple[TokenAccount, ...]:
    return tuple(
        TokenAccount(
            account_id=a.account_id,
            name=a.name,
            mask=a.mask,
            type=a.type,
            subtype=a.subtype,
            official_name=a.official_name,
        )
        for a in accounts
    )


def _str_or_none(value: Any) -> str | None:
    return value if isinstance(value, str) and value else None


def _metadata_accounts(metadata: dict[str, Any]) -> tuple[TokenAccount, ...]:
    accounts = metadata.get('accounts')
    if not isinstance(accounts, list):
        return ()
    return tuple(
        TokenAccount(
            account_id=a['id'],
            name=_str_or_none(a.get('name')),
            mask=_str_or_none(a.get('mask')),
            type=_str_or_none(a.get('type')),
            subtype=_str_or_none(a.get('subtype')),
        )
        for a in accounts
        if isinstance(a, dict) and isinstance(a.get('id'), str)
    )


def _metadata_institution(metadata: dict[str, Any]) -> tuple[str | None, str | None]:
    institution = metadata.get('institution')
    if not isinstance(institution, dict):
        return None, None
    return (
        _str_or_none(institution.get('institution_id')),
        _str_or_none(institution.get('name')),
    )


class LinkService:
    """What the API endpoints do, without Flask."""

    def __init__(
        self,
        gateway: PlaidGateway,
        store: TokenStore,
        environment: str,
        clock: Clock,
        terminal: TextIO,
    ):
        self.gateway, self.store, self.environment = gateway, store, environment
        self.clock, self.terminal = clock, terminal
        self.pending: PendingLink | None = None

    def entries(self) -> list[TokenEntry]:
        return self.store.items(self.environment)

    def entry(self, item_id: Any) -> TokenEntry:
        if not isinstance(item_id, str):
            raise LinkError(400, 'BAD_REQUEST', 'item_id must be a string')
        for e in self.entries():
            if e.item_id == item_id:
                return e
        raise LinkError(404, 'ITEM_NOT_FOUND', f'No {self.environment} Item {item_id}')

    def link_token(self, item_id: str | None) -> str:
        access_token = self.entry(item_id).access_token if item_id is not None else None
        try:
            token = self.gateway.create_link_token(
                user_id=USER_ID, access_token=access_token
            )
        except PlaidError as e:
            raise _plaid_link_error(e) from None
        self.pending = PendingLink(token, item_id)
        return token

    def duplicates(self, metadata: dict[str, Any]) -> list[TokenEntry]:
        """Entries at the same institution sharing an account mask (or with no masks)."""
        institution_id, _ = _metadata_institution(metadata)
        if institution_id is None:
            return []
        masks = {a.mask for a in _metadata_accounts(metadata) if a.mask}
        found = []
        for e in self.entries():
            if e.institution_id != institution_id:
                continue
            known = {a.mask for a in e.accounts if a.mask}
            if not known or not masks or known & masks:
                found.append(e)
        return found

    def exchange(
        self, public_token: str, metadata: dict[str, Any], replaces: Sequence[str]
    ) -> dict[str, Any]:
        old_entries = [self.entry(item_id) for item_id in replaces]
        try:
            item_id, access_token = self.gateway.exchange_public_token(public_token)
        except PlaidError as e:
            raise _plaid_link_error(e) from None

        institution_id, institution_name = _metadata_institution(metadata)
        now = self.clock.now()
        entry = TokenEntry(
            item_id=item_id,
            access_token=access_token,
            environment=self.environment,
            institution_id=institution_id,
            institution_name=institution_name,
            accounts=_metadata_accounts(metadata),
            linked_at=now,
            updated_at=now,
            replaces=tuple(e.item_id for e in old_entries),
        )
        try:
            self.store.upsert(entry)
        except TokenStoreError as e:
            self._emergency_print(item_id, access_token, e)
            raise LinkError(
                500,
                'TOKEN_STORE_FAILED',
                'The account was linked, but token.json could not be written. The '
                'access token was printed in the terminal running goldman link: save '
                'it before closing that terminal.',
            ) from None
        log.info('Linked Item %s (%s)', item_id, institution_name or 'unknown')

        warnings: list[str] = []
        entry = self.enrich(entry, warnings)
        for old in old_entries:
            self._remove_replaced(old, warnings)
        return {
            'item_id': item_id,
            'institution_name': entry.institution_name,
            'accounts': [a.name for a in entry.accounts],
            'warnings': warnings,
        }

    def _emergency_print(self, item_id: str, access_token: Secret, error: Exception):
        log.error('Could not save Item %s to token.json: %s', item_id, error)
        print(
            '\n!! token.json could not be written. Save this access token now; it is'
            ' shown only once:\n'
            f'!! item_id={item_id} access_token={access_token.reveal()}\n',
            file=self.terminal,
            flush=True,
        )

    def enrich(self, entry: TokenEntry, warnings: list[str]) -> TokenEntry:
        """Best effort: fill institution and account details from Plaid, save again."""
        changes: dict[str, Any] = {}
        try:
            item = self.gateway.get_item(entry.access_token)
            institution_id = item.institution_id or entry.institution_id
            changes['institution_id'] = institution_id
            if institution_id:
                name = self.gateway.get_institution_name(institution_id)
                changes['institution_name'] = name or entry.institution_name
            changes['accounts'] = (
                _token_accounts(self.gateway.get_accounts(entry.access_token))
                or entry.accounts
            )
        except PlaidError as e:
            log.warning('Item %s details lookup failed: %s', entry.item_id, e)
            warnings.append(f'Could not look up account details (the link is saved): {e}')
        if not changes:
            return entry
        enriched = replace(entry, **changes)
        try:
            self.store.upsert(enriched)
        except TokenStoreError as e:
            log.warning('Could not save details for Item %s: %s', entry.item_id, e)
            warnings.append(f'Could not save account details: {e}')
            return entry
        return enriched

    def _remove_replaced(self, old: TokenEntry, warnings: list[str]) -> None:
        try:
            self.remove(old.item_id)
        except LinkError as e:
            log.warning('Could not remove replaced Item %s: %s', old.item_id, e.message)
            warnings.append(
                f'The old link ({old.item_id}) could not be removed and is still listed: '
                f'{e.message}'
            )

    def remove(self, item_id: str) -> None:
        entry = self.entry(item_id)
        try:
            self.gateway.remove_item(entry.access_token)
        except PlaidError as e:
            if e.code != 'ITEM_NOT_FOUND':
                raise _plaid_link_error(e) from None
            log.info('Item %s was already removed at Plaid', item_id)
        self._store_call(lambda: self.store.remove(item_id))
        log.info('Removed Item %s', item_id)

    def update_done(self, item_id: str) -> list[str]:
        entry = self.entry(item_id)
        warnings: list[str] = []
        changes: dict[str, Any] = {'updated_at': self.clock.now()}
        try:
            accounts = _token_accounts(self.gateway.get_accounts(entry.access_token))
            if accounts:
                changes['accounts'] = accounts
        except PlaidError as e:
            log.warning('Item %s account refresh failed: %s', item_id, e)
            warnings.append(f'Could not refresh the account list: {e}')
        self._store_call(lambda: self.store.upsert(replace(entry, **changes)))
        return warnings

    def status(self) -> dict[str, str]:
        result = {}
        for e in self.entries():
            try:
                result[e.item_id] = (
                    self.gateway.get_item(e.access_token).error_code or 'ok'
                )
            except PlaidError as error:
                result[e.item_id] = error.code or 'UNKNOWN'
        return result

    def sandbox_reset_login(self, item_id: str) -> None:
        """Sandbox only: put the Item into `ITEM_LOGIN_REQUIRED` to try update mode."""
        entry = self.entry(item_id)
        try:
            self.gateway.sandbox_reset_login(entry.access_token)
        except PlaidError as e:
            raise _plaid_link_error(e) from None

    def _store_call(self, call: Callable[[], object]) -> None:
        try:
            call()
        except TokenStoreError as e:
            raise LinkError(500, 'TOKEN_STORE_FAILED', str(e)) from None
