import logging

import pytest


@pytest.fixture(autouse=True)
def restore_root_logger():
    """Undo any `configure_logging` call a test (or a CLI run) makes."""
    root = logging.getLogger()
    handlers, level = list(root.handlers), root.level
    yield
    root.handlers[:] = handlers
    root.setLevel(level)
