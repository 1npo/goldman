import pytest

from goldman.adapters.sqlite.connection import load_migrations, parse_migration_names


class TestParseMigrationNames:
    def test_sorts_by_number(self):
        names = ['002_views.sql', '001_initial.sql']

        assert parse_migration_names(names) == [
            (1, '001_initial.sql'),
            (2, '002_views.sql'),
        ]

    @pytest.mark.parametrize(
        'names',
        [
            ['001_initial.sql', '003_more.sql'],
            ['002_views.sql'],
            ['001_a.sql', '001_b.sql'],
            ['1_initial.sql'],
            ['001-initial.sql'],
            ['001_Initial.sql'],
        ],
        ids=['gap', 'no-first', 'duplicate', 'short-number', 'hyphen', 'capitals'],
    )
    def test_bad_names_or_numbering_raise_value_error(self, names):
        with pytest.raises(ValueError):
            parse_migration_names(names)

    def test_no_files_is_empty(self):
        assert parse_migration_names([]) == []


class TestLoadMigrations:
    def test_ships_contiguous_migrations_starting_with_the_schema(self):
        migrations = load_migrations()

        assert [x.version for x in migrations] == list(range(1, len(migrations) + 1))
        assert migrations[0].name == '001_initial.sql'
        assert 'CREATE TABLE transactions' in migrations[0].sql
