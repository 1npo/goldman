"""A `ListenHandler` that records what the listen loop asked it to do."""

from collections.abc import Callable, Sequence

from goldman.app.listen import SyncAttempt, SyncOutcome
from goldman.core.models import ItemId
from goldman.core.sync import SyncResult
from goldman.core.webhooks import SetItemStatus, Webhook
from tests.fakes.messages import FakeMessageSource


class FakeListenHandler:
    """Syncs succeed unless `outcomes[item_id]` says otherwise (a list is served in
    order, its last entry repeating). `acked_at_sync` records what the source had
    acked when each sync started, to prove acks come after it. `on_sync` runs
    inside each sync (for example to stop the listener)."""

    def __init__(self, source: FakeMessageSource, items: Sequence[str] = ('item-1',)):
        self.source = source
        self.items: list[ItemId] | None = [ItemId(i) for i in items]
        self.outcomes: dict[str, list[SyncOutcome]] = {}
        self.synced: list[ItemId] = []
        self.acked_at_sync: list[list[str]] = []
        self.after: list[list[SyncResult]] = []
        self.statuses: list[tuple[Webhook, SetItemStatus]] = []
        self.status_result = True
        self.on_sync: Callable[[ItemId], None] | None = None

    def sync(self, item_id: ItemId) -> SyncAttempt:
        self.synced.append(item_id)
        self.acked_at_sync.append(list(self.source.acked))
        if self.on_sync is not None:
            self.on_sync(item_id)
        queue = self.outcomes.get(item_id, [SyncOutcome.SYNCED])
        outcome = queue.pop(0) if len(queue) > 1 else queue[0]
        if outcome is SyncOutcome.SYNCED:
            return SyncAttempt(outcome, SyncResult(item_id, 1, 0, 0))
        return SyncAttempt(outcome)

    def after_sync(self, results: Sequence[SyncResult]) -> None:
        self.after.append(list(results))

    def set_item_status(self, webhook: Webhook, action: SetItemStatus) -> bool:
        self.statuses.append((webhook, action))
        return self.status_result

    def linked_items(self) -> list[ItemId] | None:
        return self.items
