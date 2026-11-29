import time

import pytest


@pytest.fixture(autouse=True)
def utc_timezone(monkeypatch):
    """The TUI shows times in the machine's local zone. Pin it, so a snapshot made on a
    laptop matches the one CI draws on a UTC runner."""
    monkeypatch.setenv('TZ', 'UTC')
    time.tzset()
    yield
    monkeypatch.undo()
    time.tzset()
