"""A scripted `MessageSource` and helpers that build webhook messages."""

import itertools
import json
from collections import deque
from collections.abc import Callable, Sequence
from datetime import timedelta

from goldman.core.errors import MessageSourceError
from goldman.core.ports import InboundMessage
from tests.fakes.clock import FixedClock

_ack_ids = itertools.count(1)


def webhook_message(
    item_id: str | None = 'item-1',
    code: str = 'SYNC_UPDATES_AVAILABLE',
    kind: str = 'TRANSACTIONS',
    *,
    environment: str | None = 'sandbox',
    error_code: str | None = None,
    ack_id: str | None = None,
) -> InboundMessage:
    """A message as the relay publishes it: Plaid's body plus the four attributes."""
    body: dict[str, object] = {'webhook_type': kind, 'webhook_code': code}
    attributes = {'webhook_type': kind, 'webhook_code': code}
    if item_id is not None:
        body['item_id'] = attributes['item_id'] = item_id
    if environment is not None:
        body['environment'] = attributes['environment'] = environment
    if error_code is not None:
        body['error'] = {'error_code': error_code}
    return InboundMessage(
        ack_id=ack_id or f'ack-{next(_ack_ids)}',
        data=json.dumps(body).encode(),
        attributes=attributes,
    )


Batch = Sequence[InboundMessage] | MessageSourceError


class FakeMessageSource:
    """Serves scripted batches, one per `pull`, and records acks and extensions.

    A pull that returns nothing advances `clock` by its timeout, as a real pull
    blocks that long. Once the script runs out, `when_empty` (if set) is called
    before each empty pull, for example to stop the listener. `fail_ack` and
    `fail_extend` make those calls raise.
    """

    def __init__(self, clock: FixedClock):
        self.clock = clock
        self.batches: deque[Batch] = deque()
        self.pulls: list[tuple[int, float]] = []
        self.acked: list[str] = []
        self.extended: list[tuple[tuple[str, ...], int]] = []
        self.when_empty: Callable[[], None] | None = None
        self.fail_ack: MessageSourceError | None = None
        self.fail_extend: MessageSourceError | None = None

    def describe(self) -> str:
        return 'projects/fake/subscriptions/goldman-plaid'

    def script(self, *batches: Batch) -> None:
        self.batches.extend(batches)

    def pull(self, max_messages: int, timeout_s: float) -> list[InboundMessage]:
        self.pulls.append((max_messages, timeout_s))
        if not self.batches and self.when_empty is not None:
            self.when_empty()
        batch = self.batches.popleft() if self.batches else []
        if isinstance(batch, MessageSourceError):
            raise batch
        if not batch:
            self.clock.advance(timedelta(seconds=timeout_s))
        return list(batch)

    def ack(self, ack_ids: Sequence[str]) -> None:
        if self.fail_ack is not None:
            raise self.fail_ack
        self.acked.extend(ack_ids)

    def extend(self, ack_ids: Sequence[str], seconds: int) -> None:
        if self.fail_extend is not None:
            raise self.fail_extend
        self.extended.append((tuple(ack_ids), seconds))

    def released(self) -> list[str]:
        """Ack ids handed back for redelivery (extended by 0 seconds)."""
        return [a for ids, seconds in self.extended if seconds == 0 for a in ids]
