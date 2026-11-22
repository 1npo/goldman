"""`goldman listen`, and `GoldmanListenHandler`, the work behind the listen loop."""

import logging
import os
import signal
from collections.abc import Mapping, Sequence
from dataclasses import dataclass
from types import FrameType

import typer

from goldman.adapters.token_store import TokenEntry, TokenStore
from goldman.app import container
from goldman.app.alerts_cli import check_alerts
from goldman.app.config import Config
from goldman.app.listen import Listener, SyncAttempt, SyncOutcome
from goldman.app.sync_cli import classify_synced, linked_item
from goldman.core.clock import Clock
from goldman.core.errors import (
    GoldmanError,
    ItemLoginRequiredError,
    NotifierError,
    TokenStoreError,
)
from goldman.core.models import Item, ItemId, ItemStatus
from goldman.core.notifications import send_once
from goldman.core.ports import PlaidGateway
from goldman.core.repositories import Database
from goldman.core.sync import SyncResult, sync_item
from goldman.core.webhooks import SetItemStatus, Webhook

log = logging.getLogger(__name__)


@dataclass(frozen=True, slots=True)
class _ItemRef:
    item_id: ItemId
    institution_id: str | None
    institution_name: str | None

    @property
    def label(self) -> str:
        return self.institution_name or self.item_id


def _ref(entry: TokenEntry) -> _ItemRef:
    return _ItemRef(ItemId(entry.item_id), entry.institution_id, entry.institution_name)


class GoldmanListenHandler:
    """Syncs, classifies, alerts, and records Item status for `Listener`.

    The token store is read on every sync, so Items linked while `listen` runs are
    picked up without a restart. While it can't be read (a locked password store),
    the error is logged once, and every sync fails until it can.
    """

    def __init__(
        self,
        config: Config,
        db: Database,
        gateway: PlaidGateway,
        tokens: TokenStore,
        clock: Clock,
        environ: Mapping[str, str] = os.environ,
    ):
        self._config = config
        self._db = db
        self._gateway = gateway
        self._tokens = tokens
        self._clock = clock
        self._environ = environ
        self._unreadable: str | None = None

    @property
    def _environment(self) -> str:
        return self._config.plaid.environment

    def _entries(self) -> dict[ItemId, TokenEntry] | None:
        try:
            entries = self._tokens.items(self._environment)
        except TokenStoreError as e:
            text = str(e)
            if text != self._unreadable:
                log.error('Cannot read the linked Items: %s', text)
                self._unreadable = text
            else:
                log.debug('Still cannot read the linked Items')
            return None
        if self._unreadable is not None:
            log.info('The linked Items are readable again')
            self._unreadable = None
        return {ItemId(e.item_id): e for e in entries}

    def _not_linked(self, item_id: ItemId) -> None:
        log.warning(
            'Item %s is not linked in the %s environment; ignoring its webhook',
            item_id,
            self._environment,
        )

    # --- ListenHandler -------------------------------------------------------------

    def linked_items(self) -> list[ItemId] | None:
        entries = self._entries()
        return None if entries is None else list(entries)

    def sync(self, item_id: ItemId) -> SyncAttempt:
        entries = self._entries()
        if entries is None:
            return SyncAttempt(SyncOutcome.FAILED)
        entry = entries.get(item_id)
        if entry is None:
            self._not_linked(item_id)
            return SyncAttempt(SyncOutcome.SKIPPED)
        item = linked_item(entry)
        try:
            result = sync_item(self._db.unit_of_work, self._gateway, item, self._clock)
        except ItemLoginRequiredError as e:
            log.warning('%s needs a new login: %s', item.label, e)
            self._record_status(_ref(entry), ItemStatus.LOGIN_REQUIRED, e.code)
            return SyncAttempt(SyncOutcome.SKIPPED)
        except GoldmanError as e:
            log.error('Sync of %s failed: %s', item.label, e)
            return SyncAttempt(SyncOutcome.FAILED)
        log.info(
            'synced %s +%d ~%d -%d',
            item.label,
            result.added,
            result.modified,
            result.removed,
        )
        return SyncAttempt(SyncOutcome.SYNCED, result)

    def after_sync(self, results: Sequence[SyncResult]) -> None:
        try:
            summary = classify_synced(self._config, self._db, results)
        except GoldmanError as e:
            log.error('Classifying failed: %s', e)
        else:
            if summary is not None and summary.total:
                log.info('%s', summary.describe())
        try:
            check_alerts(self._config, self._db, self._clock, quiet=True)
        except GoldmanError as e:
            log.error('Checking alerts failed: %s', e)

    def set_item_status(self, webhook: Webhook, action: SetItemStatus) -> bool:
        assert webhook.item_id is not None
        with self._db.unit_of_work() as uow:
            stored = uow.items.get(webhook.item_id)
        if stored is not None:
            ref = _ItemRef(stored.item_id, stored.institution_id, stored.institution_name)
        else:
            entries = self._entries()
            if entries is None:
                return False
            entry = entries.get(webhook.item_id)
            if entry is None:
                self._not_linked(webhook.item_id)
                return True
            ref = _ref(entry)
        return self._record_status(ref, action.status, action.error_code)

    # --- Status --------------------------------------------------------------------

    def _record_status(
        self, ref: _ItemRef, status: ItemStatus, error_code: str | None
    ) -> bool:
        """Email (for a problem status) and then store `status`. False when the email
        failed, so the webhook is delivered again and the email retried."""
        with self._db.unit_of_work() as uow:
            stored = uow.items.get(ref.item_id)
        if stored is not None and stored.status is ItemStatus.REMOVED:
            log.info('%s was replaced by a newer link; ignoring', ref.label)
            return True
        if stored is not None and (stored.status, stored.error_code) == (
            status,
            error_code,
        ):
            log.info('%s is already %s', ref.label, status.value)
            return True
        if status is not ItemStatus.OK and not self._email_status(
            ref, status, error_code
        ):
            return False
        now = self._clock.now()
        with self._db.unit_of_work() as uow:
            if uow.items.get(ref.item_id) is None:
                uow.items.upsert(
                    Item(
                        ref.item_id,
                        ref.institution_id,
                        ref.institution_name,
                        status,
                        error_code,
                        now,
                    )
                )
            else:
                uow.items.set_status(ref.item_id, status, error_code, now)
            uow.commit()
        level = logging.INFO if status is ItemStatus.OK else logging.WARNING
        log.log(level, '%s is now %s', ref.label, status.value)
        return True

    def _email_status(
        self, ref: _ItemRef, status: ItemStatus, error_code: str | None
    ) -> bool:
        from goldman.adapters.email import render_item_status

        notification = render_item_status(
            ref.label, ref.item_id, status, error_code, self._clock.today()
        )
        try:
            notifier = container.build_notifier(self._config, self._environ)
        except GoldmanError as e:
            log.warning('Not emailing that %s is %s: %s', ref.label, status.value, e)
            return True
        try:
            send_once(self._db.unit_of_work, notifier, notification, self._clock)
        except NotifierError as e:
            log.error('Emailing that %s is %s failed: %s', ref.label, status.value, e)
            return False
        return True


# --- Command -----------------------------------------------------------------------


def _fail(error: GoldmanError | str) -> typer.Exit:
    typer.echo(f'error: {error}', err=True)
    return typer.Exit(1)


def listen(ctx: typer.Context) -> None:
    """Pull Plaid webhooks from Pub/Sub and sync each Item as its updates arrive.

    Runs until stopped (SIGTERM or Ctrl-C). Logs at INFO unless --log-level says
    otherwise.
    """
    from goldman.app.cli import load_or_exit, log_level_is_default
    from goldman.app.logging import configure_logging

    if log_level_is_default(ctx):
        configure_logging('INFO')
    config = load_or_exit(ctx)
    try:
        tokens = container.build_token_store(config, os.environ)
        gateway = container.build_plaid_gateway(config, os.environ)
        db = container.build_database(config)
        source = container.build_message_source(config, os.environ)
    except GoldmanError as e:
        raise _fail(e) from None
    clock = container.build_clock(config)
    listener = Listener(
        source,
        GoldmanListenHandler(config, db, gateway, tokens, clock),
        clock,
        environment=config.plaid.environment,
        debounce_seconds=config.pubsub.debounce_seconds,
        max_wait_seconds=config.pubsub.max_wait_seconds,
    )

    def stop(signum: int, frame: FrameType | None) -> None:
        log.info('%s: stopping after the current sync', signal.Signals(signum).name)
        listener.stop()

    previous = {s: signal.signal(s, stop) for s in (signal.SIGTERM, signal.SIGINT)}
    log.info(
        'listening on %s for %s webhooks', source.describe(), config.plaid.environment
    )
    try:
        listener.run()
    except GoldmanError as e:
        raise _fail(e) from None
    finally:
        for s, handler in previous.items():
            signal.signal(s, handler)
    log.info('stopped')
