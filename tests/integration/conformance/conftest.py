"""Every test in this suite runs once per backend. New backends add a param here."""

import pytest

from goldman.adapters.sqlite import open_database
from goldman.core.repositories import Database
from tests.fakes.repositories import InMemoryDatabase


@pytest.fixture(params=['memory', 'sqlite'])
def db(request, tmp_path) -> Database:
    if request.param == 'memory':
        return InMemoryDatabase()
    return open_database(tmp_path / 'goldman.db')
