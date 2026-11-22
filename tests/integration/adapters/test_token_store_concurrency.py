import multiprocessing
from pathlib import Path

from goldman.adapters.token_store import TokenEntry, TokenStore
from goldman.core.secrets import Secret
from tests.fakes.plaid import fake_access_token

WRITERS = 4
PER_WRITER = 15


def write_entries(path: str, writer: int) -> None:
    store = TokenStore(Path(path))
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
        path = tmp_path / 'token.json'
        context = multiprocessing.get_context('fork')
        workers = [
            context.Process(target=write_entries, args=(str(path), w))
            for w in range(WRITERS)
        ]

        for p in workers:
            p.start()
        for p in workers:
            p.join(timeout=30)

        assert [p.exitcode for p in workers] == [0] * WRITERS
        assert len(TokenStore(path).load().items) == WRITERS * PER_WRITER
