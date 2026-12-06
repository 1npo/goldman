from datetime import date, timedelta

from textual.widgets import DataTable, Input, OptionList, TabbedContent

from goldman.app.tui import render
from goldman.app.tui.app import (
    BUDGET_COLUMNS,
    GoldmanApp,
    bar,
    parse_date_range,
    sort_items,
    sparkline,
)
from goldman.app.tui.screens import PickScreen, PromptScreen
from goldman.core.models import (
    ClassificationSource,
    LinkMethod,
    MatchKind,
    TransactionLink,
)
from goldman.core.periods import PeriodKind
from tests import builders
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
            assert column(table, 0) == ['dining', 'groceries']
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


class TestBudgetEditing:
    async def test_e_edits_the_selected_budgets_cap(self):
        service, db = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('e')  # first row: dining, $100.00
            await pilot.pause()
            assert isinstance(app.screen, PromptScreen)
            assert app.screen.query_one(Input).value == '100.00'
            app.screen.query_one(Input).value = '150.50'
            await pilot.press('enter')
            await pilot.pause()

            table = app.query_one('#budgets-table', DataTable)
            assert column(table, 1)[0] == '$150.50'

    async def test_a_adds_a_budget_for_a_category_without_one(self):
        service, db = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('a')
            await pilot.pause()
            assert isinstance(app.screen, PickScreen)
            await pilot.press('enter')  # only travel lacks a budget
            await pilot.pause()
            app.screen.query_one(Input).value = '300'
            await pilot.press('enter')
            await pilot.pause()

            table = app.query_one('#budgets-table', DataTable)
            assert column(table, 0) == ['dining', 'groceries', 'travel']
            assert column(table, 1)[2] == '$300.00'

    async def test_invalid_cap_changes_nothing(self):
        service, db = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('e')
            await pilot.pause()
            app.screen.query_one(Input).value = 'lots'
            await pilot.press('enter')
            await pilot.pause()

            table = app.query_one('#budgets-table', DataTable)
            assert column(table, 1)[0] == '$100.00'

    async def test_a_on_the_transactions_tab_still_filters_by_account(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('2')
            await pilot.press('a')
            await pilot.pause()

            assert isinstance(app.screen, PickScreen)


class TestPeriodKind:
    async def test_k_cycles_week_month_quarter_year(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('k')
            assert app.kind is PeriodKind.QUARTER
            await pilot.press('k')
            assert app.kind is PeriodKind.YEAR
            await pilot.press('k')
            assert app.kind is PeriodKind.WEEK
            await pilot.press('k')
            assert app.kind is PeriodKind.MONTH

    async def test_budgets_show_only_budgets_of_the_chosen_kind(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('k')
            await pilot.pause()

            assert app.query_one('#budgets-table', DataTable).row_count == 0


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
            await pilot.press('4')
            assert tabs.active == 'balances'
            await pilot.press('tab')
            assert tabs.active == 'budgets'
            await pilot.press('shift+tab')
            assert tabs.active == 'balances'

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

    async def test_transactions_show_the_bank_description_next_to_the_merchant(self):
        service, db = seeded_service()
        with db.unit_of_work() as uow:
            uow.transactions.upsert(
                builders.transaction(
                    'pp', spend='27.00', merchant_name='PayPal', name='PAYPAL PURCHASE'
                )
            )
            uow.commit()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('2')
            await pilot.pause()

            table = app.query_one('#txn-table', DataTable)
            rows = dict(zip(column(table, 2), column(table, 3), strict=True))
            assert rows['PayPal'] == 'PAYPAL PURCHASE'
            assert rows['Blue Bottle'] == ''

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
            options.highlighted = 1  # dining, after "All categories"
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
        app.screen.query_one(OptionList).highlighted = 2  # dining, groceries, travel
        await pilot.press('enter')
        await pilot.pause()

    async def test_enter_picks_a_category_and_records_a_manual_classification(self):
        service, db = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await self.pick_travel(app, pilot)
            assert isinstance(app.screen, PickScreen)
            await pilot.press('enter')  # first option: no rule
            await pilot.pause()

        with db.unit_of_work() as uow:
            current = uow.classifications.current('t5')
            rules = uow.rules.list()
        assert current.source is ClassificationSource.MANUAL
        assert current.transaction_category_id is not None
        assert rules == []

    async def test_picking_an_exact_rule_also_creates_it(self):
        service, db = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await self.pick_travel(app, pilot)
            app.screen.query_one(OptionList).highlighted = 1
            await pilot.press('enter')
            await pilot.pause()

        with db.unit_of_work() as uow:
            rules = uow.rules.list()
            current = uow.classifications.current('t5')
        assert [(r.pattern, r.match_kind) for r in rules] == [
            ('Corner Deli', MatchKind.EXACT)
        ]
        assert current.source is ClassificationSource.MANUAL

    async def test_picking_contains_creates_a_contains_rule(self):
        service, db = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await self.pick_travel(app, pilot)
            app.screen.query_one(OptionList).highlighted = 2
            await pilot.press('enter')
            await pilot.pause()

        with db.unit_of_work() as uow:
            rules = uow.rules.list()
        assert [(r.pattern, r.match_kind) for r in rules] == [
            ('Corner Deli', MatchKind.CONTAINS)
        ]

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
            assert column(table, 5)[0] == 'travel'
            assert 'review queue: 1' in str(app.query_one('#status').render())


ETSY_DAY = date(2026, 11, 17)


def with_paypal_purchase(db, *, linked: bool):
    """A $23.35 Etsy payment on a PayPal account and the card charge that funded it."""
    with db.unit_of_work() as uow:
        uow.accounts.upsert(
            builders.account(
                'paypal-1',
                name='PayPal',
                mask=None,
                subtype='paypal',
            )
        )
        uow.transactions.upsert(
            builders.transaction(
                'pp1',
                'paypal-1',
                spend='23.35',
                on=ETSY_DAY,
                merchant_name='Etsy',
                name='Payment to ETSY INC',
            )
        )
        uow.transactions.upsert(
            builders.transaction(
                'card1',
                'acct-2',
                spend='23.35',
                on=ETSY_DAY + timedelta(days=1),
                merchant_name='Etsy',
                name='ETSY INC',
            )
        )
        if linked:
            uow.links.add(
                TransactionLink('pp1', 'card1', LinkMethod.AUTO, builders.T0, 1.0)
            )
        uow.commit()


def row_of(table: DataTable, merchant: str, account: str) -> int:
    for n in range(table.row_count):
        cells = table.get_row_at(n)
        if str(cells[2]) == merchant and str(cells[1]) == account:
            return n
    raise AssertionError(f'no {merchant} row on {account}')


class TestLinks:
    async def test_linked_rows_are_marked_and_the_replaced_charge_stays_visible(self):
        service, db = seeded_service()
        with_paypal_purchase(db, linked=True)
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('2')
            await pilot.pause()

            table = app.query_one('#txn-table', DataTable)
            marks = {
                column(table, 1)[n]: column(table, 8)[n]
                for n in range(table.row_count)
                if column(table, 2)[n] == 'Etsy'
            }
            assert marks == {'PayPal': 'linked', 'Card': 'matched (1)'}

    async def test_review_queue_leaves_out_the_replaced_charge(self):
        service, db = seeded_service()
        with_paypal_purchase(db, linked=True)
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('2', 'r')
            await pilot.pause()

            table = app.query_one('#txn-table', DataTable)
            etsy = [
                a
                for m, a in zip(column(table, 2), column(table, 1), strict=True)
                if m == 'Etsy'
            ]
            assert etsy == ['PayPal']

    async def test_u_unlinks_a_purchase_and_remembers_the_rejection(self):
        service, db = seeded_service()
        with_paypal_purchase(db, linked=True)
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('2')
            await pilot.pause()
            table = app.query_one('#txn-table', DataTable)
            table.move_cursor(row=row_of(table, 'Etsy', 'PayPal'))
            await pilot.press('u')
            await pilot.pause()

            marks = [
                column(table, 8)[n]
                for n in range(table.row_count)
                if column(table, 2)[n] == 'Etsy'
            ]
            assert marks == ['', '']
        with db.unit_of_work() as uow:
            assert uow.links.for_detail('pp1') is None
            assert uow.links.rejected_for(['pp1']) == {'card1'}

    async def test_u_on_a_replaced_charge_unlinks_its_purchases(self):
        service, db = seeded_service()
        with_paypal_purchase(db, linked=True)
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('2')
            await pilot.pause()
            table = app.query_one('#txn-table', DataTable)
            table.move_cursor(row=row_of(table, 'Etsy', 'Card'))
            await pilot.press('u')
            await pilot.pause()

        with db.unit_of_work() as uow:
            assert uow.links.for_settlement('card1') == []

    async def test_u_on_an_unlinked_row_changes_nothing(self):
        service, db = seeded_service()
        with_paypal_purchase(db, linked=True)
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('2')
            await pilot.pause()
            table = app.query_one('#txn-table', DataTable)
            table.move_cursor(row=row_of(table, 'Corner Deli', 'Checking'))
            await pilot.press('u')
            await pilot.pause()

        with db.unit_of_work() as uow:
            assert uow.links.for_detail('pp1') is not None

    async def test_l_links_a_purchase_to_the_chosen_charge_by_hand(self):
        service, db = seeded_service()
        with_paypal_purchase(db, linked=False)
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('2')
            await pilot.pause()
            table = app.query_one('#txn-table', DataTable)
            table.move_cursor(row=row_of(table, 'Etsy', 'PayPal'))
            await pilot.press('l')
            await pilot.pause()
            assert isinstance(app.screen, PickScreen)
            await pilot.press('enter')  # the exact-amount charge comes first
            await pilot.pause()

        with db.unit_of_work() as uow:
            link = uow.links.for_detail('pp1')
        assert (link.settlement_id, link.method) == ('card1', LinkMethod.MANUAL)

    async def test_l_on_an_ordinary_transaction_does_nothing(self):
        service, db = seeded_service()
        with_paypal_purchase(db, linked=False)
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('2')
            await pilot.pause()
            table = app.query_one('#txn-table', DataTable)
            table.move_cursor(row=row_of(table, 'Etsy', 'Card'))
            await pilot.press('l')
            await pilot.pause()

            assert not isinstance(app.screen, PickScreen)

    async def test_g_shows_a_row_with_what_it_is_linked_to(self):
        service, db = seeded_service()
        with_paypal_purchase(db, linked=True)
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('2')
            await pilot.pause()
            table = app.query_one('#txn-table', DataTable)
            table.move_cursor(row=row_of(table, 'Etsy', 'Card'))
            await pilot.press('g')
            await pilot.pause()

            assert sorted(column(table, 1)) == ['Card', 'PayPal']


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


class TestSorting:
    def header(self, table: DataTable, index: int) -> str:
        return str(list(table.columns.values())[index].label)

    async def test_s_sorts_budgets_by_the_chosen_column_and_again_flips_it(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            table = app.query_one('#budgets-table', DataTable)
            await pilot.press('s')
            await pilot.pause()
            assert isinstance(app.screen, PickScreen)
            options = app.screen.query_one(OptionList)
            options.highlighted = 4  # %
            await pilot.press('enter')
            await pilot.pause()

            assert column(table, 0) == ['groceries', 'dining']
            assert self.header(table, 4) == '% ▲'

            await pilot.press('s')
            await pilot.pause()
            app.screen.query_one(OptionList).highlighted = 4
            await pilot.press('enter')
            await pilot.pause()

            assert column(table, 0) == ['dining', 'groceries']
            assert self.header(table, 4) == '% ▼'

    async def test_capital_s_reverses_and_default_order_restores(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            table = app.query_one('#budgets-table', DataTable)
            await pilot.press('S')
            await pilot.pause()
            assert column(table, 0) == ['dining', 'groceries']  # name, first press
            await pilot.press('S')
            await pilot.pause()
            assert column(table, 0) == ['groceries', 'dining']
            assert self.header(table, 0) == 'Category ▼'

            await pilot.press('s')
            await pilot.pause()
            options = app.screen.query_one(OptionList)
            options.highlighted = options.option_count - 1  # Default order
            await pilot.press('enter')
            await pilot.pause()

            assert column(table, 0) == ['dining', 'groceries']
            assert self.header(table, 0) == 'Category'

    async def test_edit_cap_acts_on_the_sorted_row(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            app.sort_by('budgets', 4)  # groceries (30%) first
            await pilot.pause()
            await pilot.press('e')
            await pilot.pause()

            assert app.screen.query_one(Input).value == '400.00'

    async def test_transactions_sort_by_any_column_with_blanks_last(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('2')
            table = app.query_one('#txn-table', DataTable)
            app.sort_by('transactions', 4)  # Amount, most negative first
            await pilot.pause()
            assert column(table, 2)[0] == 'Blue Bottle'

            app.sort_by('transactions', 4)
            await pilot.pause()
            assert column(table, 2)[0] == 'Corner Deli'

            app.sort_by('transactions', 5)  # Category: uncategorized rows last
            await pilot.pause()
            assert column(table, 5)[:3] == ['dining', 'groceries', 'groceries']
            app.sort_by('transactions', 5)
            await pilot.pause()
            assert column(table, 5)[:3] == ['groceries', 'groceries', 'dining']
            assert column(table, 5)[3:] == ['—', '—']

    async def test_recategorize_acts_on_the_sorted_row(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('2')
            app.sort_by('transactions', 2)  # merchant A-Z: Blue Bottle first
            await pilot.pause()
            await pilot.press('enter')
            await pilot.pause()

            assert isinstance(app.screen, PickScreen)
            assert 'Blue Bottle' in str(app.screen.query_one('Label').render())

    async def test_clicking_a_header_sorts_and_clicking_again_flips(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            table = app.query_one('#budgets-table', DataTable)
            await pilot.click('#budgets-table', offset=(2, 0))
            await pilot.pause()
            assert self.header(table, 0) == 'Category ▲'
            await pilot.click('#budgets-table', offset=(2, 0))
            await pilot.pause()
            assert column(table, 0) == ['groceries', 'dining']

    async def test_sort_keys_are_hidden_on_analytics(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('3')
            await pilot.press('s')
            await pilot.pause()

            assert not isinstance(app.screen, PickScreen)

    def test_sort_items_puts_missing_values_last_either_way(self):
        service, _ = seeded_service()
        statuses = service.budgets(service.current_period())

        ascending = sort_items(statuses, BUDGET_COLUMNS, (4, False))
        descending = sort_items(statuses, BUDGET_COLUMNS, (4, True))

        assert [s.category.name for s in ascending] == ['groceries', 'dining']
        assert [s.category.name for s in descending] == ['dining', 'groceries']
        assert sort_items(statuses, BUDGET_COLUMNS, None) == statuses


class TestAnalyticsViews:
    async def test_v_cycles_through_the_five_views_and_back(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('3')
            views = app.query_one('#views', TabbedContent)
            seen = [views.active]
            for _ in range(5):
                await pilot.press('v')
                seen.append(views.active)
            await pilot.press('V')

            assert seen == [
                'overview',
                'trends',
                'spending',
                'recurring',
                'anomalies',
                'overview',
            ]
            assert views.active == 'anomalies'

    async def test_overview_shows_budget_pace_and_the_summary_strip(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('3')
            await pilot.pause()

            pace = app.query_one('#pace-table', DataTable)
            assert column(pace, 0) == ['dining', 'groceries']
            assert column(pace, 5)[0] == 'over the cap'
            summary = str(app.query_one('#analytics-summary').render())
            assert 'Spent' in summary and '$253.74' in summary
            assert 'Savings rate' in summary and 'no income' in summary
            projection = str(app.query_one('#projection').render())
            assert 'Projected end of period' in projection

    async def test_trends_show_twelve_months_and_category_deltas(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('3')
            await pilot.press('v')
            await pilot.pause()

            cashflow = app.query_one('#cashflow-table', DataTable)
            assert cashflow.row_count == 12
            assert column(cashflow, 0)[-1] == '2026-11'
            assert column(cashflow, 2)[-1] == '$253.74'
            deltas = app.query_one('#delta-table', DataTable)
            assert set(column(deltas, 0)) >= {'groceries', 'dining'}
            assert 'Fixed' in str(app.query_one('#split').render())
            assert 'Year over year' in str(app.query_one('#yoy').render())

    async def test_spending_shows_merchants_with_visit_counts_and_the_calendar(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('3')
            await pilot.press('v', 'v')
            await pilot.pause()

            merchants = app.query_one('#merchant-table', DataTable)
            assert column(merchants, 0)[0] == 'Blue Bottle'
            assert column(merchants, 3)[0] == '$108.50'
            assert 'Mon' in str(app.query_one('#weekday').render())
            assert 'Busiest' in str(app.query_one('#month-day').render())

    async def test_anomalies_list_the_largest_purchases(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('3')
            await pilot.press('V')
            await pilot.pause()

            table = app.query_one('#anomaly-table', DataTable)
            assert column(table, 1)[0] == 'Blue Bottle'
            assert column(table, 3)[0] == '$108.50'

    async def test_recurring_view_is_empty_without_history(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('3')
            await pilot.press('v', 'v', 'v')
            await pilot.pause()

            assert app.query_one('#recurring-table', DataTable).row_count == 0
            assert '0 recurring charges' in str(
                app.query_one('#recurring-total').render()
            )

    async def test_period_keys_move_every_view(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('3')
            await pilot.press('left_square_bracket')
            await pilot.pause()

            assert column(app.query_one('#cashflow-table', DataTable), 0)[-1] == '2026-10'
            assert 'past period' in str(app.query_one('#analytics-summary').render())


class TestDrillDown:
    async def test_enter_on_a_budget_row_shows_that_categorys_transactions(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('3')
            await pilot.pause()
            await pilot.press('enter')  # first row: dining
            await pilot.pause()

            assert app.query_one('#tabs', TabbedContent).active == 'transactions'
            table = app.query_one('#txn-table', DataTable)
            assert column(table, 2) == ['Blue Bottle']
            assert app.filters.since == date(2026, 11, 1)
            assert app.filters.until == date(2026, 11, 30)

    async def test_enter_on_a_merchant_searches_for_it(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('3', 'v', 'v')
            await pilot.pause()
            app.query_one('#merchant-table', DataTable).focus()
            await pilot.press('enter')
            await pilot.pause()

            assert app.query_one('#filter-text', Input).value == 'Blue Bottle'
            assert column(app.query_one('#txn-table', DataTable), 2) == ['Blue Bottle']

    async def test_enter_on_unclassified_shows_the_review_queue(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('3', 'v', 'v')
            await pilot.pause()
            table = app.query_one('#category-table', DataTable)
            table.focus()
            table.move_cursor(row=column(table, 0).index('unclassified'))
            await pilot.press('enter')
            await pilot.pause()

            assert app.filters.review_only
            assert sorted(column(app.query_one('#txn-table', DataTable), 2)) == [
                'Corner Deli',
                'Mystery Shop',
            ]


class TestRender:
    def test_pace_bar_marks_today_and_colors_by_level(self):
        text = render.pace_bar(0.5, 0.25, 'ahead', width=8)

        assert text.plain == '██│█░░░░'
        assert text.style == 'red'

    def test_change_colors_rises_red_and_falls_green(self):
        assert render.change(0.42).plain == '+42%'
        assert render.change(0.42).style == 'red'
        assert render.change(-0.1).style == 'green'
        assert render.change(None).plain == 'new'

    def test_sparkline_ignores_negative_values(self):
        assert sparkline([-5, 0, 10]) == '▁▁█'


class TestBalancesTab:
    async def test_lists_each_account_with_its_institution_and_balance(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('4')
            await pilot.pause()

            table = app.query_one('#balances-table', DataTable)
            assert app.query_one('#tabs', TabbedContent).active == 'balances'
            assert column(table, 0) == [
                'First Platypus Bank',
                'First Platypus Bank',
                'Second Bank',
            ]
            assert column(table, 1) == ['Checking', 'Savings', 'Card']
            assert column(table, 4) == ['$2,500.00', '—', '-$430.00']  # card is owed
            assert column(table, 5) == ['$2,400.00', '', '$4,570.00']
            assert column(table, 6) == ['', '', '$5,000.00']
            assert column(table, 7)[1] == 'never'

    async def test_summary_shows_assets_liabilities_and_net_worth(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('4')
            await pilot.pause()

            summary = str(app.query_one('#balances-summary').render())
            assert '$2,500.00' in summary and '$430.00' in summary
            assert 'Net worth' in summary and '$2,070.00' in summary

    async def test_trend_shows_net_worth_over_the_stored_snapshots(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('4')
            await pilot.pause()

            trend = str(app.query_one('#balances-trend').render())
            assert '$1,900.00' in trend and '$2,070.00' in trend
            assert '+$170.00' in trend

    async def test_sorts_on_any_column_with_unread_balances_last(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('4')
            table = app.query_one('#balances-table', DataTable)
            app.sort_by('balances', 4)  # Balance, lowest first
            await pilot.pause()
            assert column(table, 1) == ['Card', 'Checking', 'Savings']

            app.sort_by('balances', 4)
            await pilot.pause()
            assert column(table, 1) == ['Checking', 'Card', 'Savings']

            await pilot.press('S')
            await pilot.pause()
            assert column(table, 1) == ['Card', 'Checking', 'Savings']

    async def test_enter_shows_the_accounts_transactions(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('4')
            await pilot.pause()
            app.sort_by('balances', 1)  # Account A-Z: Card first
            await pilot.pause()
            await pilot.press('enter')
            await pilot.pause()

            assert app.query_one('#tabs', TabbedContent).active == 'transactions'
            assert sorted(column(app.query_one('#txn-table', DataTable), 2)) == [
                'Blue Bottle',
                'Mystery Shop',
            ]

    async def test_period_keys_leave_the_drill_targets_alone(self):
        service, _ = seeded_service()
        app = GoldmanApp(service)

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('4')
            await pilot.press('left_square_bracket')
            await pilot.pause()
            await pilot.press('enter')
            await pilot.pause()

            assert app.query_one('#tabs', TabbedContent).active == 'transactions'

    async def test_empty_database_says_to_sync(self):
        from goldman.app.tui.service import TuiService
        from tests.fakes.clock import FixedClock
        from tests.fakes.repositories import InMemoryDatabase
        from tests.fakes.tui import NOW

        app = GoldmanApp(TuiService(InMemoryDatabase(), FixedClock(NOW)))

        async with app.run_test(size=SIZE) as pilot:
            await pilot.press('4')
            await pilot.pause()

            assert app.query_one('#balances-table', DataTable).row_count == 0
            assert 'run goldman sync' in str(app.query_one('#balances-trend').render())


def still(app: GoldmanApp) -> GoldmanApp:
    """Turn off animations, so a snapshot is not taken mid tab-underline slide."""
    app.animation_level = 'none'
    return app


def pressing(table: str, *keys: str):
    """A `run_before` that presses `keys`, then focuses `table`, so a snapshot does
    not depend on how fast the keys were handled."""

    async def run(pilot) -> None:
        for key in keys:
            await pilot.press(key)
            await pilot.pause()
        # Focus is set after the pane shows; set it here so it never depends on timing.
        pilot.app.query_one(table, DataTable).focus()
        await pilot.pause()

    return run


class TestSnapshots:
    def test_budgets_tab(self, snap_compare):
        service, _ = seeded_service()

        assert snap_compare(still(GoldmanApp(service)), terminal_size=SIZE)

    def test_transactions_tab(self, snap_compare):
        service, _ = seeded_service()

        assert snap_compare(
            still(GoldmanApp(service)),
            terminal_size=SIZE,
            run_before=pressing('#txn-table', '2'),
        )

    def test_analytics_tab(self, snap_compare):
        service, _ = seeded_service()

        assert snap_compare(
            still(GoldmanApp(service)),
            terminal_size=SIZE,
            run_before=pressing('#pace-table', '3'),
        )

    def test_analytics_trends_view(self, snap_compare):
        service, _ = seeded_service()

        assert snap_compare(
            still(GoldmanApp(service)),
            terminal_size=SIZE,
            run_before=pressing('#cashflow-table', '3', 'v'),
        )

    def test_analytics_spending_view(self, snap_compare):
        service, _ = seeded_service()

        assert snap_compare(
            still(GoldmanApp(service)),
            terminal_size=SIZE,
            run_before=pressing('#category-table', '3', 'v', 'v'),
        )

    def test_balances_tab(self, snap_compare):
        service, _ = seeded_service()

        assert snap_compare(
            still(GoldmanApp(service)),
            terminal_size=SIZE,
            run_before=pressing('#balances-table', '4'),
        )
