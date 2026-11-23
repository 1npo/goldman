from datetime import date

from textual.widgets import DataTable, Input, OptionList, TabbedContent

from goldman.app.tui.app import GoldmanApp, bar, parse_date_range, sparkline
from goldman.app.tui.screens import PickScreen, PromptScreen
from goldman.core.models import ClassificationSource
from tests.fakes.tui import seeded_service

SIZE = (120, 40)


def column(table: DataTable, index: int) -> list[str]:
    return [str(table.get_row_at(n)[index]) for n in range(table.row_count)]


class TestBudgetsTab:
    async def test_opens_on_budgets_with_spend_and_percent(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.pause()

            table = app.query_one('#budgets-table', DataTable)
            assert app.query_one('#tabs', TabbedContent).active == 'budgets'
            assert column(table, 0) == ['Dining', 'Groceries']
            assert column(table, 4) == ['108%', '30%']

    async def test_previous_period_key_shows_the_prior_month(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('left_square_bracket')
            await pilot.pause()

            assert app.period.label == '2026-10'
            assert column(app.query_one('#budgets-table', DataTable), 2) == [
                '$0.00',
                '$0.00',
            ]

    async def test_status_bar_shows_environment_review_count_and_attention(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.pause()

            text = str(app.query_one('#status').render())
            assert 'sandbox' in text
            assert 'review queue: 2' in text
            assert 'Second Bank (login_required)' in text


class TestNavigation:
    async def test_tab_key_and_numbers_switch_tabs(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            tabs = app.query_one('#tabs', TabbedContent)
            await pilot.press('tab')
            assert tabs.active == 'transactions'
            await pilot.press('3')
            assert tabs.active == 'analytics'
            await pilot.press('shift+tab')
            assert tabs.active == 'transactions'

    async def test_help_opens_and_closes(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('question_mark')
            assert app.screen.__class__.__name__ == 'HelpScreen'
            await pilot.press('escape')
            assert app.screen.__class__.__name__ != 'HelpScreen'


class TestTransactionsTab:
    async def test_lists_all_transactions_newest_first(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('2')
            await pilot.pause()

            table = app.query_one('#txn-table', DataTable)
            assert column(table, 2) == [
                'Corner Deli',
                'Mystery Shop',
                'Blue Bottle',
                'Whole Foods',
                "Trader Joe's",
            ]

    async def test_slash_filters_by_text_as_you_type(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('2')
            await pilot.press('slash')
            await pilot.press(*'whole')
            await pilot.press('enter')
            await pilot.pause()

            assert column(app.query_one('#txn-table', DataTable), 2) == ['Whole Foods']

    async def test_r_toggles_review_queue_only(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('2')
            await pilot.press('r')
            await pilot.pause()

            assert column(app.query_one('#txn-table', DataTable), 2) == [
                'Corner Deli',
                'Mystery Shop',
            ]
            await pilot.press('r')
            assert app.query_one('#txn-table', DataTable).row_count == 5

    async def test_c_filters_by_category(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('2')
            await pilot.press('c')
            await pilot.pause()
            assert isinstance(app.screen, PickScreen)
            options = app.screen.query_one(OptionList)
            options.highlighted = 1  # Dining, after "All categories"
            await pilot.press('enter')
            await pilot.pause()

            assert column(app.query_one('#txn-table', DataTable), 2) == ['Blue Bottle']

    async def test_d_filters_by_date_range(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('2')
            await pilot.press('d')
            await pilot.pause()
            assert isinstance(app.screen, PromptScreen)
            await pilot.press(*'2026-11-15..2026-11-30')
            await pilot.press('enter')
            await pilot.pause()

            assert column(app.query_one('#txn-table', DataTable), 2) == [
                'Corner Deli',
                'Mystery Shop',
            ]

    async def test_x_clears_filters(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('2')
            await pilot.press('r')
            await pilot.press('x')
            await pilot.pause()

            assert app.query_one('#txn-table', DataTable).row_count == 5

    async def test_filter_keys_do_nothing_on_other_tabs(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('r')
            await pilot.pause()

            assert app.filters.review_only is False


class TestRecategorize:
    async def pick_travel(self, app, pilot):
        await pilot.press('2')
        await pilot.press('enter')  # first row: Corner Deli
        await pilot.pause()
        assert isinstance(app.screen, PickScreen)
        app.screen.query_one(OptionList).highlighted = 2  # Dining, Groceries, Travel
        await pilot.press('enter')
        await pilot.pause()

    async def test_enter_picks_a_category_and_records_a_manual_classification(self):
        service, db = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await self.pick_travel(app, pilot)
            assert isinstance(app.screen, PromptScreen)
            await pilot.press('enter')  # default answer: no rule
            await pilot.pause()

        with db.unit_of_work() as uow:
            current = uow.classifications.current('t5')
            rules = uow.rules.list()
        assert current.source is ClassificationSource.MANUAL
        assert current.category_id is not None
        assert rules == []

    async def test_answering_y_also_creates_a_rule(self):
        service, db = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await self.pick_travel(app, pilot)
            prompt = app.screen.query_one(Input)
            prompt.value = 'y'
            await pilot.press('enter')
            await pilot.pause()

        with db.unit_of_work() as uow:
            rules = uow.rules.list()
            current = uow.classifications.current('t5')
        assert [r.pattern for r in rules] == ['Corner Deli']
        assert current.source is ClassificationSource.MANUAL

    async def test_escape_in_the_picker_changes_nothing(self):
        service, db = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('2')
            await pilot.press('enter')
            await pilot.press('escape')
            await pilot.pause()

        with db.unit_of_work() as uow:
            assert uow.classifications.current('t5') is None

    async def test_refreshes_the_row_and_review_count(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await self.pick_travel(app, pilot)
            await pilot.press('enter')
            await pilot.pause()

            table = app.query_one('#txn-table', DataTable)
            assert column(table, 4)[0] == 'Travel'
            assert 'review queue: 1' in str(app.query_one('#status').render())


class TestParseDateRange:
    def test_range(self):
        assert parse_date_range('2026-11-01..2026-11-30') == (
            date(2026, 11, 1),
            date(2026, 11, 30),
        )

    def test_open_ended_and_single_day(self):
        assert parse_date_range('2026-11-01..') == (date(2026, 11, 1), None)
        assert parse_date_range('..2026-11-30') == (None, date(2026, 11, 30))
        assert parse_date_range('2026-11-05') == (date(2026, 11, 5), date(2026, 11, 5))

    def test_blank_clears(self):
        assert parse_date_range('  ') == (None, None)

    def test_garbage_and_reversed_ranges_raise(self):
        for text in ('soon', '2026-11-30..2026-11-01'):
            try:
                parse_date_range(text)
            except ValueError:
                continue
            raise AssertionError(text)


class TestRendering:
    def test_bar_fills_proportionally_and_caps(self):
        assert bar(0.5, 10) == '█████░░░░░'
        assert bar(2.0, 10) == '█' * 10
        assert bar(-1, 4) == '░' * 4

    def test_sparkline_scales_to_the_tallest(self):
        assert sparkline([0, 50, 100]) == '▁▅█'
        assert sparkline([0, 0]) == '▁▁'


class TestSnapshots:
    def test_budgets_tab(self, snap_compare):
        service, _ = seeded_service()

        assert snap_compare(GoldmanApp(service), terminal_size=SIZE)

    def test_transactions_tab(self, snap_compare):
        service, _ = seeded_service()

        assert snap_compare(GoldmanApp(service), terminal_size=SIZE, press=['2'])

    def test_analytics_tab(self, snap_compare):
        service, _ = seeded_service()

        assert snap_compare(GoldmanApp(service), terminal_size=SIZE, press=['3'])
