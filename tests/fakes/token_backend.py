"""A `TokenBackend` that keeps each entry as a plain file under a directory.

Writes replace the file atomically, so it works across processes (the token store's
locking is what keeps concurrent read-modify-writes from losing updates).
"""

import os
from pathlib import Path

from goldman.adapters.token_store import TokenStore
from goldman.core.errors import TokenStoreError

ENTRY = 'goldman/token.json'


class FakeTokenBackend:
    def __init__(self, directory: Path):
        self.directory = directory
        self.fail_reads = False
        self.fail_writes = False
        self.writes = 0

    def describe(self, entry: str) -> str:
        return f'fake entry {entry}'

    def path(self, entry: str) -> Path:
        return self.directory / entry

    def read(self, entry: str) -> str | None:
        if self.fail_reads:
            raise TokenStoreError(f'Cannot read the fake entry {entry}')
        path = self.path(entry)
        return path.read_text() if path.exists() else None

    def write(self, entry: str, text: str) -> None:
        if self.fail_writes:
            raise TokenStoreError(f'Cannot write the fake entry {entry}')
        path = self.path(entry)
        path.parent.mkdir(parents=True, exist_ok=True)
        tmp = path.with_name(f'{path.name}.{os.getpid()}.tmp')
        tmp.write_text(text)
        os.replace(tmp, path)
        self.writes += 1


def fake_token_store(directory: Path) -> TokenStore:
    """A `TokenStore` over a `FakeTokenBackend` in `directory`."""
    return TokenStore(
        ENTRY, FakeTokenBackend(directory / 'store'), lock_path=directory / 'token.lock'
    )
