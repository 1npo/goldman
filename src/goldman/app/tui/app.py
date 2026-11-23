"""`GoldmanApp`: Budgets, Transactions, and Analytics tabs over `TuiService`."""

from dataclasses import replace
from datetime import date
from typing import ClassVar

from rich.text import Text
from textual.app import App, ComposeResult
from textual.binding import Binding
from textual.containers import Horizontal, Vertical
from textual.widgets import (
    DataTable,
    Footer,
    Header,
    Input,
    Static,
    TabbedContent,
    TabPane,
)

from goldman.app.tui.screens import Choice, HelpScreen, PickScreen, PromptScreen
from goldman.app.tui.service import (
    RuleOption,
    TransactionQuery,
    TransactionRow,
    TuiService,
)
from goldman.core.errors import GoldmanError
from goldman.core.models import BudgetStatus, Category, ItemStatus
from goldman.core.periods import Period, PeriodKind

TABS = ('budgets', 'transactions', 'analytics')
KINDS = (PeriodKind.WEEK, PeriodKind.MONTH, PeriodKind.QUARTER, PeriodKind.YEAR)
BAR_WIDTH = 20
HELP = """Tab / Shift+Tab or 1 2 3   switch tabs
[  ]                      previous / next period
k                         period kind: week, month, quarter, year
R                         refresh data
?                         this help
q                         quit

Budgets
e   edit the selected budget's cap   a   add a budget (from this period)

Transactions
/   filter by text         c   filter by category
a   filter by account      d   filter by date range
r   review queue only      x   clear filters
Enter   re-categorize the selected transaction, optionally with a rule"""


def bar(fraction: float, width: int = BAR_WIDTH) -> str:
    filled = min(width, round(max(fraction, 0.0) * width))
    return '█' * filled + '░' * (width - filled)


def sparkline(values: list[int]) -> str:
    blocks = '▁▂▃▄▅▆▇█'
    top = max(values, default=0)
    if top <= 0:
        return blocks[0] * len(values)
    return ''.join(blocks[min(7, v * 8 // top)] for v in values)


class GoldmanApp(App[None]):
    TITLE = 'goldman'
    CSS = """
    #tabs { height: 1fr; }
    #filters { height: 1; padding: 0 1; color: $text-muted; }
    #status { height: 1; padding: 0 1; background: $boost; }
    DataTable { height: 1fr; }
    #analytics-title { height: 1; }
    #analytics-row { height: 1fr; }
    #analytics-row > Vertical { width: 1fr; height: 1fr; }
    #analytics-trend { height: 3; padding: 0 1; }
    #budgets-title { height: 1; }
    """
    BINDINGS: ClassVar[list[Binding]] = [
        Binding('q', 'quit', 'Quit'),
        Binding('question_mark', 'help', 'Help'),
        Binding('R', 'refresh', 'Refresh'),
        Binding('left_square_bracket', 'shift_period(-1)', 'Prev period'),
        Binding('right_square_bracket', 'shift_period(1)', 'Next period'),
        Binding('tab', 'next_tab(1)', 'Next tab', show=False, priority=True),
        Binding('shift+tab', 'next_tab(-1)', 'Prev tab', show=False, priority=True),
        Binding('slash', 'filter_text', 'Search'),
        Binding('c', 'filter_category', 'Category'),
        Binding('k', 'cycle_kind', 'Period kind'),
        Binding('e', 'edit_budget', 'Edit cap'),
        Binding('a', 'add_budget', 'Add budget'),
        Binding('a', 'filter_account', 'Account'),
        Binding('d', 'filter_dates', 'Dates'),
        Binding('r', 'toggle_review', 'Review only'),
        Binding('x', 'clear_filters', 'Clear'),
        Binding('1', 'show_tab(0)', 'Budgets', show=False),
        Binding('2', 'show_tab(1)', 'Transactions', show=False),
        Binding('3', 'show_tab(2)', 'Analytics', show=False),
    ]

    def __init__(self, service: TuiService):
        super().__init__()
        self.service = service
        self.kind = PeriodKind.MONTH
        self.period: Period = service.current_period(self.kind)
        self.filters = TransactionQuery()
        self._rows: list[TransactionRow] = []
        self._statuses: list[BudgetStatus] = []
        self._accounts_by_name: dict[str, str] = {}

    # --- layout ----------------------------------------------------------------

    def compose(self) -> ComposeResult:
        yield Header()
        with TabbedContent(initial='budgets', id='tabs'):
            with TabPane('Budgets', id='budgets'):
                yield Static(id='budgets-title')
                yield DataTable(id='budgets-table', cursor_type='row', zebra_stripes=True)
            with TabPane('Transactions', id='transactions'):
                yield Input(placeholder='Search merchant or name', id='filter-text')
                yield Static(id='filters')
                yield DataTable(id='txn-table', cursor_type='row', zebra_stripes=True)
            with TabPane('Analytics', id='analytics'):
                yield Static(id='analytics-title')
                with Horizontal(id='analytics-row'):
                    with Vertical():
                        yield DataTable(id='category-table', zebra_stripes=True)
                    with Vertical():
                        yield DataTable(id='merchant-table', zebra_stripes=True)
                yield Static(id='analytics-trend')
        yield Static(id='status')
        yield Footer()

    def on_mount(self) -> None:
        budgets = self.query_one('#budgets-table', DataTable)
        budgets.add_columns('Category', 'Cap', 'Spent', 'Remaining', '%', 'Progress')
        txns = self.query_one('#txn-table', DataTable)
        txns.add_columns(
            'Date', 'Account', 'Merchant', 'Amount', 'Category', 'Source', 'Pending'
        )
        self.query_one('#category-table', DataTable).add_columns(
            'Category', 'Spend', 'Count'
        )
        self.query_one('#merchant-table', DataTable).add_columns(
            'Top merchants', 'Spend', 'Count'
        )
        self.sub_title = self.service.environment
        self.action_refresh()

    # --- refresh ---------------------------------------------------------------

    def action_refresh(self) -> None:
        self._refresh_budgets()
        self._refresh_transactions()
        self._refresh_analytics()
        self._refresh_status()

    def _refresh_budgets(self) -> None:
        table = self.query_one('#budgets-table', DataTable)
        table.clear()
        statuses = self._statuses = self.service.budgets(self.period)
        self.query_one('#budgets-title', Static).update(
            f'{self.kind.value.capitalize()} budgets for {self.period.label}'
            '  (\\[ and ] change period, k changes kind)'
        )
        for s in statuses:
            over = s.fraction >= 1.0
            style = 'bold red' if over else ('yellow' if s.fraction >= 0.8 else '')
            table.add_row(
                s.category.name,
                s.budget.cap.format() if s.budget.cap else '',
                s.spent.format(),
                s.remaining.format(),
                f'{s.fraction * 100:.0f}%',
                Text(bar(s.fraction), style=style),
            )

    def _refresh_transactions(self) -> None:
        table = self.query_one('#txn-table', DataTable)
        table.clear()
        self._rows = self.service.transactions(self.filters)
        for n, row in enumerate(self._rows):
            t = row.transaction
            table.add_row(
                t.period_date.isoformat(),
                row.account_name,
                row.merchant,
                t.amount.format(),
                row.category.name if row.category else Text('—', style='dim'),
                row.source.value if row.source else '',
                'yes' if t.pending else '',
                key=str(n),
            )
        self.query_one('#filters', Static).update(self._filter_summary())

    def _filter_summary(self) -> str:
        q = self.filters
        parts = []
        if q.text:
            parts.append(f'text "{q.text}"')
        if q.category_id is not None:
            name = next(
                (
                    c.name
                    for c in self.service.categories()
                    if c.category_id == q.category_id
                ),
                '?',
            )
            parts.append(f'category {name}')
        if q.account_id is not None:
            parts.append(
                f'account {dict(self.service.accounts()).get(q.account_id, "?")}'
            )
        if q.since or q.until:
            parts.append(f'dates {q.since or ""}..{q.until or ""}')
        if q.review_only:
            parts.append('review queue only')
        shown = f'{len(self._rows)} transactions'
        return f'{shown}; filters: ' + (', '.join(parts) if parts else 'none')

    def _refresh_analytics(self) -> None:
        view = self.service.analytics(self.period)
        self.query_one('#analytics-title', Static).update(
            f'Spending for {self.period.label}'
        )
        cats = self.query_one('#category-table', DataTable)
        cats.clear()
        for c in view.by_category:
            cats.add_row(c.name, c.spend.format(), str(c.count))
        merchants = self.query_one('#merchant-table', DataTable)
        merchants.clear()
        for m in view.merchants:
            merchants.add_row(m.merchant, m.spend.format(), str(m.count))
        line = sparkline([m.spend.cents for m in view.trend])
        first, last = view.trend[0].month.label, view.trend[-1].month.label
        self.query_one('#analytics-trend', Static).update(
            f'12-month spend {first} → {last}\n{line}'
        )

    def _refresh_status(self) -> None:
        s = self.service.status()
        sync = ', '.join(
            f'{name} {when.strftime("%Y-%m-%d %H:%M") if when else "never"}'
            for name, when in s.last_sync.items()
        )
        parts = [s.environment, f'synced: {sync or "no Items"}']
        if s.attention:
            parts.append(
                'needs attention: '
                + ', '.join(
                    f'{i.institution_name or i.item_id} ({i.status.value})'
                    for i in s.attention
                    if i.status != ItemStatus.OK
                )
            )
        parts.append(f'review queue: {s.review_count}')
        self.query_one('#status', Static).update(' │ '.join(parts))

    # --- navigation ------------------------------------------------------------

    def _tab_index(self) -> int:
        return TABS.index(self.query_one('#tabs', TabbedContent).active)

    def action_show_tab(self, index: int) -> None:
        self.query_one('#tabs', TabbedContent).active = TABS[index]
        table = {
            'budgets': '#budgets-table',
            'transactions': '#txn-table',
            'analytics': '#category-table',
        }[TABS[index]]
        self.call_after_refresh(lambda: self.query_one(table, DataTable).focus())

    def action_next_tab(self, step: int) -> None:
        self.action_show_tab((self._tab_index() + step) % len(TABS))

    def action_shift_period(self, step: int) -> None:
        self.period = (
            self.service.next(self.period)
            if step > 0
            else self.service.previous(self.period)
        )
        self._refresh_budgets()
        self._refresh_analytics()

    def action_cycle_kind(self) -> None:
        self.kind = KINDS[(KINDS.index(self.kind) + 1) % len(KINDS)]
        self.period = self.service.current_period(self.kind)
        self._refresh_budgets()
        self._refresh_analytics()

    def action_help(self) -> None:
        self.push_screen(HelpScreen(HELP))

    # --- transaction filters ----------------------------------------------------

    def check_action(self, action: str, parameters: tuple[object, ...]) -> bool | None:
        on_transactions = self.query_one('#tabs', TabbedContent).active == 'transactions'
        if action in {
            'filter_text',
            'filter_category',
            'filter_account',
            'filter_dates',
            'toggle_review',
            'clear_filters',
            'recategorize',
        }:
            return on_transactions
        if action in {'edit_budget', 'add_budget'}:
            return not on_transactions and self._tab == 'budgets'
        return True

    @property
    def _tab(self) -> str:
        return self.query_one('#tabs', TabbedContent).active

    def action_filter_text(self) -> None:
        box = self.query_one('#filter-text', Input)
        box.value = self.filters.text
        box.focus()

    def on_input_changed(self, event: Input.Changed) -> None:
        if event.input.id == 'filter-text':
            self.filters = _replace(self.filters, text=event.value)
            self._refresh_transactions()

    def on_input_submitted(self, event: Input.Submitted) -> None:
        if event.input.id == 'filter-text':
            self._close_text_filter()

    def _close_text_filter(self) -> None:
        self.query_one('#txn-table', DataTable).focus()

    def on_key(self, event) -> None:  # noqa: ANN001
        if event.key == 'escape' and self.query_one('#filter-text', Input).has_focus:
            self._close_text_filter()
            event.stop()

    def action_filter_category(self) -> None:
        choices = [Choice('All categories', None)] + [
            Choice(c.name, c.category_id) for c in self.service.categories()
        ]
        self.push_screen(
            PickScreen('Filter by category', choices), self._set_filter_category
        )

    def _set_filter_category(self, value: int | None | bool) -> None:
        # PickScreen dismisses None for Escape and for "All"; both clear the filter.
        self.filters = _replace(self.filters, category_id=value or None)
        self._refresh_transactions()

    def action_filter_account(self) -> None:
        choices = [Choice('All accounts', None)] + [
            Choice(name, account_id) for account_id, name in self.service.accounts()
        ]
        self.push_screen(PickScreen('Filter by account', choices), self._set_account)

    def _set_account(self, value: str | None) -> None:
        self.filters = _replace(self.filters, account_id=value)  # type: ignore[arg-type]
        self._refresh_transactions()

    def action_filter_dates(self) -> None:
        self.push_screen(
            PromptScreen(
                'Date range (YYYY-MM-DD..YYYY-MM-DD, either end optional)',
                placeholder='2026-11-01..2026-11-30',
            ),
            self._set_dates,
        )

    def _set_dates(self, text: str | None) -> None:
        if text is None:
            return
        try:
            since, until = parse_date_range(text)
        except ValueError as e:
            self.notify(str(e), severity='error')
            return
        self.filters = _replace(self.filters, since=since, until=until)
        self._refresh_transactions()

    def action_toggle_review(self) -> None:
        self.filters = _replace(self.filters, review_only=not self.filters.review_only)
        self._refresh_transactions()

    def action_clear_filters(self) -> None:
        self.filters = TransactionQuery()
        box = self.query_one('#filter-text', Input)
        box.value = ''
        self._refresh_transactions()

    def on_data_table_row_selected(self, event: DataTable.RowSelected) -> None:
        if event.data_table.id == 'txn-table':
            self.action_recategorize()

    # --- budgets ---------------------------------------------------------------

    def action_edit_budget(self) -> None:
        table = self.query_one('#budgets-table', DataTable)
        names = [s.category.name for s in self._statuses]
        if not names or not 0 <= table.cursor_row < len(names):
            return
        status = self._statuses[table.cursor_row]
        cap = status.budget.cap.format() if status.budget.cap else ''
        self._ask_cap(status.category, cap.removeprefix('$').replace(',', ''))

    def action_add_budget(self) -> None:
        have = {s.category.category_id for s in self._statuses}
        choices = [
            Choice(c.name, c)
            for c in self.service.categories()
            if c.category_id not in have
        ]
        if not choices:
            self.notify(f'Every category has a {self.kind.value} budget')
            return
        self.push_screen(
            PickScreen(f'Add a {self.kind.value} budget for', choices),
            lambda category: category and self._ask_cap(category, ''),
        )

    def _ask_cap(self, category: Category, value: str) -> None:
        self.push_screen(
            PromptScreen(
                f'{self.kind.value.capitalize()} cap for {category.name}, '
                'from the start of this period (e.g. 250.00)',
                value=value,
            ),
            lambda text: self._save_cap(category, text),
        )

    def _save_cap(self, category: Category, text: str | None) -> None:
        if text is None or not text.strip():
            return
        try:
            budget = self.service.set_budget(category, self.kind, text.strip())
        except GoldmanError as e:
            self.notify(str(e), severity='error')
            return
        assert budget.cap is not None
        self.notify(f'{category.name}: {self.kind.value} cap {budget.cap.format()}')
        self.action_refresh()

    # --- re-categorize ---------------------------------------------------------

    def action_recategorize(self) -> None:
        row = self._selected_row()
        if row is None:
            return
        choices = [Choice(c.name, c) for c in self.service.categories()]
        self.push_screen(
            PickScreen(f'Category for {row.merchant}', choices),
            lambda category: self._chosen(row, category),
        )

    def _selected_row(self) -> TransactionRow | None:
        table = self.query_one('#txn-table', DataTable)
        if not self._rows or table.row_count == 0:
            return None
        index = table.cursor_row
        return self._rows[index] if 0 <= index < len(self._rows) else None

    def _chosen(self, row: TransactionRow, category: Category | None) -> None:
        if category is None:
            return
        options = self.service.rule_options(row.transaction.transaction_id, category)
        self.push_screen(
            PickScreen(
                f'Make a rule for {category.name}?',
                [Choice(o.label, o) for o in options],
            ),
            lambda option: self._apply(row, category, option),
        )

    def _apply(
        self, row: TransactionRow, category: Category, option: RuleOption | None
    ) -> None:
        if option is None:
            return
        txn_id = row.transaction.transaction_id
        try:
            result = self.service.recategorize(txn_id, category, option.rule)
        except GoldmanError as e:
            self.notify(str(e), severity='error')
            return
        message = f'{row.merchant} → {category.name}'
        if result.rule is not None:
            message += (
                f'; rule {result.rule.rule_id} categorized {result.also_categorized} more'
            )
        self.notify(message)
        self.action_refresh()


def _replace(query: TransactionQuery, **changes: object) -> TransactionQuery:
    return replace(query, **changes)  # type: ignore[arg-type]


def parse_date_range(text: str) -> tuple[date | None, date | None]:
    """`'A..B'`, `'A..'`, `'..B'`, or `'A'` (one day); blank clears. Else `ValueError`."""
    text = text.strip()
    if not text:
        return None, None
    low, sep, high = text.partition('..')
    try:
        since = date.fromisoformat(low.strip()) if low.strip() else None
        until = date.fromisoformat(high.strip()) if high.strip() else None
    except ValueError:
        raise ValueError(
            f'{text!r} is not a date range; use YYYY-MM-DD..YYYY-MM-DD'
        ) from None
    if not sep:
        until = since
    if since and until and until < since:
        raise ValueError('The end of the range is before its start')
    return since, until
