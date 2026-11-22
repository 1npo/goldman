"""Send a notification at most once per sent-log key.

The protocol is claim, send, mark sent, each step in its own committed unit of work
(never hold one across the network call). A crash after the claim leaves it
`claimed`; once it is older than `CLAIM_TTL` another run takes it over and sends
again. That is at-least-once: a rare duplicate beats a lost alert.
"""

import logging
from datetime import datetime, timedelta
from enum import StrEnum

from goldman.core.clock import Clock
from goldman.core.models import SentStatus
from goldman.core.ports import Notification, Notifier
from goldman.core.repositories import UnitOfWork, UnitOfWorkFactory

log = logging.getLogger(__name__)

CLAIM_TTL = timedelta(minutes=30)


class SendOutcome(StrEnum):
    SENT = 'sent'
    ALREADY_SENT = 'already sent'
    IN_PROGRESS = 'in progress'
    """Another run holds a claim younger than `CLAIM_TTL`."""


def send_once(
    uow_factory: UnitOfWorkFactory,
    notifier: Notifier,
    notification: Notification,
    clock: Clock,
) -> SendOutcome:
    """Send `notification` unless its key was already sent or is being sent.

    A `NotifierError` from the notifier propagates and leaves the key claimed, so
    the next run retries after `CLAIM_TTL`.
    """
    key = notification.key
    now = clock.now()
    with uow_factory() as uow:
        if not uow.sent_log.claim(key, now):
            entry = uow.sent_log.get(key)
            if entry is not None and entry.status is SentStatus.SENT:
                return SendOutcome.ALREADY_SENT
            if not uow.sent_log.reclaim(key, now, now - CLAIM_TTL):
                return SendOutcome.IN_PROGRESS
            log.warning('Retrying %s: an earlier claim was never marked sent', key)
        uow.commit()

    notifier.send(notification)

    with uow_factory() as uow:
        _mark_sent(uow, notification, clock.now())
        uow.commit()
    return SendOutcome.SENT


def _mark_sent(uow: UnitOfWork, notification: Notification, at: datetime) -> None:
    """Mark the key sent (claiming it first if needed) and every covered key not
    already sent."""
    for key in (notification.key, *notification.covers):
        entry = uow.sent_log.get(key)
        if entry is not None and entry.status is SentStatus.SENT:
            continue
        if entry is None:
            uow.sent_log.claim(key, at)
        uow.sent_log.mark_sent(key, at)


def force_send(
    uow_factory: UnitOfWorkFactory,
    notifier: Notifier,
    notification: Notification,
    clock: Clock,
) -> None:
    """Send `notification` whether or not its key was sent, then record it as sent."""
    notifier.send(notification)
    with uow_factory() as uow:
        _mark_sent(uow, notification, clock.now())
        uow.commit()
