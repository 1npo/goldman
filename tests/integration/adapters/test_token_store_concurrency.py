import multiprocessing
from pathlib import Path

from goldman.adapters.token_store import TokenEntry
from goldman.core.secrets import Secret
from tests.fakes.plaid import fake_access_token
from tests.fakes.token_backend import fake_token_store

WRITERS = 4
PER_WRITER = 15


def write_entries(directory: str, writer: int) -> None:
    store = fake_token_store(Path(directory))
    for i in range(PER_WRITER):
        n = writer * 100 + i
        store.upsert(
            TokenEntry(
                item_id=f'item-{n}',
                access_token=Secret(fake_access_token(n)),
                environment='sandbox',
            )
        )


class TestConcurrentUpserts:
    def test_upserts_from_several_processes_all_land(self, tmp_path):
        context = multiprocessing.get_context('fork')
        workers = [
            context.Process(target=write_entries, args=(str(tmp_path), w))
            for w in range(WRITERS)
        ]

        for p in workers:
            p.start()
        for p in workers:
            p.join(timeout=30)

        assert [p.exitcode for p in workers] == [0] * WRITERS
        assert len(fake_token_store(tmp_path).load().items) == WRITERS * PER_WRITER
