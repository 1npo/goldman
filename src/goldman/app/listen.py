"""The `goldman listen` loop: pull webhooks, debounce per Item, sync, then ack.

One thread does everything, in this order, on every step:

1. Pull up to `PULL_MAX_MESSAGES`, waiting at most until the next thing is due.
2. Handle each message. A `TRANSACTIONS` webhook is *held*: its ack id joins its
   Item's group. Item-status webhooks are handled at once. Anything else is logged
   and acked.
3. Extend held messages whose ack deadline is near.
4. Sync each Item that is due: quiet for `debounce_seconds`, or held for
   `max_wait_seconds`. Only after the sync has committed are its messages acked.
   A failed sync acks nothing; the Item is retried with backoff while its messages
   stay held, so a locked password store or a Plaid outage loses nothing.
5. With no message for `idle_sync_after`, sync every Item anyway.

`stop()` (from a signal handler) lets the current sync finish, starts no other,
and hands held messages back to the queue unacked.
"""

import logging
import time
from collections.abc import Callable, Sequence
from dataclasses import dataclass
from datetime import datetime, timedelta
from enum import Enum
from typing import Protocol

from goldman.core.clock import Clock
from goldman.core.errors import InvalidWebhookError, MessageSourceError
from goldman.core.models import ItemId
from goldman.core.ports import InboundMessage, MessageSource
from goldman.core.sync import SyncResult
from goldman.core.webhooks import (
    Ignore,
    SetItemStatus,
    SyncItem,
    Webhook,
    action_for,
    parse_webhook,
)

log = logging.getLogger(__name__)

PULL_MAX_MESSAGES = 50
PULL_TIMEOUT_SECONDS = 10.0
"""Longest a pull waits for messages; also how often a quiet loop wakes."""
MIN_PULL_TIMEOUT_SECONDS = 0.5
ACK_DEADLINE_SECONDS = 60
"""The subscription's ack deadline, and how far each extension reaches."""
EXTEND_WITHIN = timedelta(seconds=20)
"""Extend a held message once its deadline is this close."""
SYNC_LEASE_SECONDS = 300
"""Before a sync, held messages are extended this far, so a slow sync (a first
download, or many transactions to classify) doesn't let them redeliver."""
RETRY_FIRST = timedelta(seconds=60)
RETRY_MAX = timedelta(minutes=30)
PULL_BACKOFF_FIRST = 5.0
PULL_BACKOFF_MAX = 60.0
IDLE_SYNC_AFTER = timedelta(hours=6)

Sleep = Callable[[float], None]


class SyncOutcome(Enum):
    SYNCED = 'synced'
    """Committed; ack the Item's messages."""
    SKIPPED = 'skipped'
    """Nothing a retry would fix (Item not linked here, needs a new login); ack."""
    FAILED = 'failed'
    """Not committed; keep the messages and retry later."""


@dataclass(frozen=True, slots=True)
class SyncAttempt:
    outcome: SyncOutcome
    result: SyncResult | None = None


class ListenHandler(Protocol):
    """The work behind the loop: syncing, and recording Item status."""

    def sync(self, item_id: ItemId) -> SyncAttempt:
        """Sync one Item and commit. Returns only after the commit (or failure)."""
        ...

    def after_sync(self, results: Sequence[SyncResult]) -> None:
        """Classify and alert on what the syncs stored. Must not raise."""
        ...

    def set_item_status(self, webhook: Webhook, action: SetItemStatus) -> bool:
        """Record (and email) a status change. False: not done, don't ack."""
        ...

    def linked_items(self) -> list[ItemId] | None:
        """Every Item to sync when idle, or None if they can't be read now."""
        ...


@dataclass(slots=True)
class _Held:
    ack_ids: list[str]
    first_seen: datetime
    last_seen: datetime
    deadline: datetime
    failures: int = 0
    retry_at: datetime | None = None


def _plural(n: int, word: str) -> str:
    return f'{n} {word}' if n == 1 else f'{n} {word}s'


class Listener:
    def __init__(
        self,
        source: MessageSource,
        handler: ListenHandler,
        clock: Clock,
        *,
        environment: str,
        debounce_seconds: int = 15,
        max_wait_seconds: int = 60,
        idle_sync_after: timedelta = IDLE_SYNC_AFTER,
        sleep: Sleep = time.sleep,
    ):
        self._source = source
        self._handler = handler
        self._clock = clock
        self._environment = environment
        self._debounce = timedelta(seconds=debounce_seconds)
        self._max_wait = timedelta(seconds=max_wait_seconds)
        self._idle_sync_after = idle_sync_after
        self._sleep = sleep
        self._held: dict[ItemId, _Held] = {}
        self._last_activity = clock.now()
        self._pull_backoff = 0.0
        self._stopping = False

    # --- Running ------------------------------------------------------------------

    def stop(self) -> None:
        """Finish the current sync, then return from `run()`. Safe in a signal handler."""
        self._stopping = True

    def run(self) -> None:
        """Step until `stop()`, then release held messages for redelivery."""
        try:
            while not self._stopping:
                self.step()
        finally:
            self._release_all()

    def step(self) -> None:
        for message in self._pull():
            self._receive(message)
        self._extend_expiring()
        self._sync_due()
        self._idle_sync()

    # --- Pulling and receiving ----------------------------------------------------

    def _pull_timeout(self) -> float:
        now = self._clock.now()
        wakes = [self._due_at(h) for h in self._held.values()]
        wakes += [h.deadline - EXTEND_WITHIN for h in self._held.values()]
        timeout = PULL_TIMEOUT_SECONDS
        for at in wakes:
            timeout = min(timeout, (at - now).total_seconds())
        return max(timeout, MIN_PULL_TIMEOUT_SECONDS)

    def _pull(self) -> list[InboundMessage]:
        try:
            messages = self._source.pull(PULL_MAX_MESSAGES, self._pull_timeout())
        except MessageSourceError as e:
            if not e.transient:
                raise
            delay = min(PULL_BACKOFF_MAX, self._pull_backoff * 2 or PULL_BACKOFF_FIRST)
            self._pull_backoff = delay
            log.warning('%s; pulling again in %.0f s', e, delay)
            self._sleep(delay)
            return []
        self._pull_backoff = 0.0
        if messages:
            self._last_activity = self._clock.now()
        return messages

    def _ack(self, ack_ids: Sequence[str]) -> bool:
        try:
            self._source.ack(ack_ids)
        except MessageSourceError as e:
            log.error('Acking %s failed: %s', _plural(len(ack_ids), 'message'), e)
            return False
        return True

    def _receive(self, message: InboundMessage) -> None:
        try:
            webhook = parse_webhook(message.attributes, message.data)
        except InvalidWebhookError as e:
            log.warning('Ignoring message %s: %s', message.message_id or '?', e)
            self._ack([message.ack_id])
            return
        log.info('received %s item=%s', webhook.name, webhook.item_id or '-')
        if webhook.environment not in (None, self._environment):
            log.warning(
                'Ignoring a %s webhook: goldman listen uses %s',
                webhook.environment,
                self._environment,
            )
            self._ack([message.ack_id])
            return
        action = action_for(webhook)
        if isinstance(action, Ignore):
            log.log(logging.WARNING if action.warn else logging.INFO, '%s', action.reason)
            self._ack([message.ack_id])
        elif webhook.item_id is None:
            log.warning('Ignoring %s: it names no Item', webhook.name)
            self._ack([message.ack_id])
        elif isinstance(action, SyncItem):
            self._hold(webhook.item_id, message.ack_id)
        else:
            if self._handler.set_item_status(webhook, action):
                self._ack([message.ack_id])

    def _hold(self, item_id: ItemId, ack_id: str) -> None:
        now = self._clock.now()
        deadline = now + timedelta(seconds=ACK_DEADLINE_SECONDS)
        held = self._held.get(item_id)
        if held is None:
            self._held[item_id] = _Held([ack_id], now, now, deadline)
            return
        held.ack_ids.append(ack_id)
        held.last_seen = now
        held.deadline = min(held.deadline, deadline)

    # --- Deadlines ----------------------------------------------------------------

    def _extend(self, groups: Sequence[_Held], seconds: int) -> None:
        if not groups:
            return
        ack_ids = [a for h in groups for a in h.ack_ids]
        try:
            self._source.extend(ack_ids, seconds)
        except MessageSourceError as e:
            log.warning('Extending %s failed: %s', _plural(len(ack_ids), 'message'), e)
            return
        deadline = self._clock.now() + timedelta(seconds=seconds)
        for held in groups:
            held.deadline = deadline

    def _extend_expiring(self) -> None:
        limit = self._clock.now() + EXTEND_WITHIN
        self._extend(
            [h for h in self._held.values() if h.deadline <= limit],
            ACK_DEADLINE_SECONDS,
        )

    def _lease_for_sync(self) -> None:
        limit = self._clock.now() + timedelta(seconds=SYNC_LEASE_SECONDS) - EXTEND_WITHIN
        self._extend(
            [h for h in self._held.values() if h.deadline < limit], SYNC_LEASE_SECONDS
        )

    def _release_all(self) -> None:
        groups = list(self._held.values())
        self._held.clear()
        self._extend(groups, 0)

    # --- Syncing ------------------------------------------------------------------

    def _due_at(self, held: _Held) -> datetime:
        at = min(held.last_seen + self._debounce, held.first_seen + self._max_wait)
        return at if held.retry_at is None else max(at, held.retry_at)

    def _sync_due(self) -> None:
        now = self._clock.now()
        due = [i for i, h in self._held.items() if self._due_at(h) <= now]
        results: list[SyncResult] = []
        for item_id in due:
            if self._stopping:
                break
            self._lease_for_sync()
            attempt = self._handler.sync(item_id)
            held = self._held[item_id]
            if attempt.outcome is SyncOutcome.FAILED:
                held.failures += 1
                delay = min(RETRY_MAX, RETRY_FIRST * 2 ** (held.failures - 1))
                held.retry_at = self._clock.now() + delay
                log.warning(
                    'Holding %s for %s; next try in %d s',
                    _plural(len(held.ack_ids), 'message'),
                    item_id,
                    delay.total_seconds(),
                )
                continue
            del self._held[item_id]
            if self._ack(held.ack_ids):
                log.info('acked %d', len(held.ack_ids))
            if attempt.result is not None:
                results.append(attempt.result)
        if results:
            self._handler.after_sync(results)

    def _idle_sync(self) -> None:
        now = self._clock.now()
        if (
            self._stopping
            or self._held
            or now - self._last_activity < self._idle_sync_after
        ):
            return
        self._last_activity = now
        items = self._handler.linked_items()
        if items is None:
            return
        log.info('No webhooks for %s; syncing every Item', self._idle_sync_after)
        results = []
        for item_id in items:
            if self._stopping:
                break
            attempt = self._handler.sync(item_id)
            if attempt.result is not None:
                results.append(attempt.result)
        if results:
            self._handler.after_sync(results)
