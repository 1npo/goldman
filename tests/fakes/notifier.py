"""A `Notifier` that records what it was asked to send."""

from goldman.core.errors import NotifierError
from goldman.core.ports import Notification


class FakeNotifier:
    """Records each notification. `fail_with` makes `send` raise instead."""

    def __init__(self, fail_with: NotifierError | None = None):
        self.sent: list[Notification] = []
        self.fail_with = fail_with

    def send(self, notification: Notification) -> None:
        if self.fail_with is not None:
            raise self.fail_with
        self.sent.append(notification)
