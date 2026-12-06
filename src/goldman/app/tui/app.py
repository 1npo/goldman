"""`GoldmanApp`: Budgets, Transactions, and Analytics tabs over `TuiService`."""

from collections.abc import Callable, Sequence
from dataclasses import dataclass, replace
from datetime import date, timedelta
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

from goldman.app.tui import render
from goldman.app.tui.render import BAR_WIDTH, bar, sparkline
from goldman.app.tui.screens import Choice, HelpScreen, PickScreen, PromptScreen
from goldman.app.tui.service import (
    AnalyticsView,
    BalanceRow,
    RuleOption,
    TransactionQuery,
    TransactionRow,
    TuiService,
)
from goldman.core import insights as ins
from goldman.core.errors import GoldmanError
from goldman.core.models import (
    BudgetStatus,
    Category,
    ItemStatus,
    TransactionCategory,
    TransactionId,
)
from goldman.core.money import Money
from goldman.core.periods import Period, PeriodKind

TABS = ('budgets', 'transactions', 'analytics', 'balances')
KINDS = (PeriodKind.WEEK, PeriodKind.MONTH, PeriodKind.QUARTER, PeriodKind.YEAR)
VIEWS = (
    ('overview', 'Overview', '#pace-table'),
    ('trends', 'Trends', '#cashflow-table'),
    ('spending', 'Spending', '#category-table'),
    ('recurring', 'Recurring', '#recurring-table'),
    ('anomalies', 'Anomalies', '#anomaly-table'),
)
__all__ = ['BAR_WIDTH', 'GoldmanApp', 'bar', 'parse_date_range', 'sparkline']
HELP = """Tab / Shift+Tab or 1 2 3 4 switch tabs
[  ]                      previous / next period
k                         period kind: week, month, quarter, year
R                         refresh data
?                         this help
q                         quit

Budgets
e   edit the selected budget's cap   a   add a budget (from this period)
s   sort by a column (again to flip)  S   reverse the sort
    (clicking a column header also sorts)

Transactions
/   filter by text         c   filter by budget category
a   filter by account      d   filter by date range
r   review queue only      x   clear filters
s   sort by a column       S   reverse the sort
Enter   re-categorize the selected transaction, optionally with a rule
u   unlink: a purchase from its charge, or a charge from its purchases
l   link a purchase (Amazon, PayPal) to the charge that paid for it
g   show a linked row together with what it is linked to
    A dimmed "matched" row is a charge that its purchases replace; it no longer counts.

Balances
s   sort by a column       S   reverse the sort
Enter   show the selected account's transactions

Analytics
v / V   next / previous view: Overview, Trends, Spending, Recurring, Anomalies
Enter   on a category, merchant, or transaction: show its transactions"""


@dataclass(frozen=True, slots=True)
class SortColumn[T]:
    """A table column and what it sorts by; a key of None sorts last either way."""

    label: str
    key: Callable[[T], object]


def _link_label(row: TransactionRow) -> str:
    if row.covers:
        return f'matched ({row.covers})'
    return 'linked' if row.linked_to is not None else ''


BUDGET_COLUMNS: tuple[SortColumn[BudgetStatus], ...] = (
    SortColumn('Category', lambda s: s.category.name.casefold()),
    SortColumn('Cap', lambda s: s.budget.cap.cents if s.budget.cap else None),
    SortColumn('Spent', lambda s: s.spent.cents),
    SortColumn('Remaining', lambda s: s.remaining.cents),
    SortColumn('%', lambda s: s.fraction),
    SortColumn('Progress', lambda s: s.fraction),
)
TRANSACTION_COLUMNS: tuple[SortColumn[TransactionRow], ...] = (
    SortColumn('Date', lambda r: r.transaction.period_date),
    SortColumn('Account', lambda r: r.account_name.casefold()),
    SortColumn('Merchant', lambda r: r.merchant.casefold()),
    SortColumn('Description', lambda r: r.description.casefold()),
    SortColumn('Amount', lambda r: r.transaction.amount.cents),
    SortColumn('Category', lambda r: r.category.name.casefold() if r.category else None),
    SortColumn('Source', lambda r: r.source.value if r.source else None),
    SortColumn('Pending', lambda r: r.transaction.pending),
    SortColumn('Linked', lambda r: _link_label(r) or None),
)
BALANCE_COLUMNS: tuple[SortColumn[BalanceRow], ...] = (
    SortColumn('Institution', lambda r: r.institution.casefold()),
    SortColumn('Account', lambda r: r.account.name.casefold()),
    SortColumn('Type', lambda r: r.account.subtype or r.account.type),
    SortColumn('Mask', lambda r: r.account.mask),
    SortColumn('Balance', lambda r: r.worth.cents if r.worth else None),
    SortColumn(
        'Available',
        lambda r: (
            r.snapshot.available.cents if r.snapshot and r.snapshot.available else None
        ),
    ),
    SortColumn(
        'Limit',
        lambda r: r.snapshot.limit.cents if r.snapshot and r.snapshot.limit else None,
    ),
    SortColumn('Updated', lambda r: r.snapshot.taken_at if r.snapshot else None),
)
Sort = tuple[int, bool] | None
"""`(column index, descending)`, or None for the natural order."""


def sort_items[T](
    items: Sequence[T], columns: Sequence[SortColumn[T]], sort: Sort
) -> list[T]:
    if sort is None:
        return list(items)
    key = columns[sort[0]].key
    present = [i for i in items if key(i) is not None]
    missing = [i for i in items if key(i) is None]
    present.sort(key=key, reverse=sort[1])  # type: ignore[arg-type,return-value]
    return present + missing


def sort_labels[T](columns: Sequence[SortColumn[T]], sort: Sort) -> list[str]:
    arrow = {} if sort is None else {sort[0]: ' ▼' if sort[1] else ' ▲'}
    return [c.label + arrow.get(n, '') for n, c in enumerate(columns)]


class GoldmanApp(App[None]):
    TITLE = 'goldman'
    CSS = """
    #tabs { height: 1fr; }
    #filters { height: 1; padding: 0 1; color: $text-muted; }
    #status { height: 1; padding: 0 1; background: $boost; }
    DataTable { height: 1fr; }
    #analytics-title { height: 1; }
    #analytics-summary { height: 2; padding: 0 1; }
    #views { height: 1fr; }
    #views TabPane { padding: 0; }
    #pace-table { height: 1fr; }
    #projection { height: auto; padding: 0 1; }
    #trend-sparks { height: 1; padding: 0 1; }
    #cashflow-table { height: 14; }
    #delta-table { height: 1fr; min-height: 4; }
    #trend-panels { height: auto; }
    #trend-panels > Static { width: 1fr; height: auto; padding: 0 1; }
    #analytics-row { height: 1fr; }
    #analytics-row > Vertical { width: 1fr; height: 1fr; }
    #calendar { height: auto; }
    #calendar > Static { width: 1fr; height: auto; padding: 0 1; }
    #recurring-table { height: 1fr; }
    #recurring-total { height: auto; padding: 0 1; }
    #anomaly-table { height: 1fr; }
    #budgets-title { height: 1; }
    #balances-summary { height: 1; padding: 0 1; }
    #balances-trend { height: 3; padding: 0 1; }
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
        Binding('s', 'sort', 'Sort'),
        Binding('S', 'reverse_sort', 'Reverse sort'),
        Binding('v', 'next_view(1)', 'Next view'),
        Binding('V', 'next_view(-1)', 'Prev view', show=False),
        Binding('x', 'clear_filters', 'Clear'),
        Binding('u', 'unlink_row', 'Unlink'),
        Binding('l', 'link_row', 'Link'),
        Binding('g', 'show_linked', 'Show linked'),
        Binding('1', 'show_tab(0)', 'Budgets', show=False),
        Binding('2', 'show_tab(1)', 'Transactions', show=False),
        Binding('3', 'show_tab(2)', 'Analytics', show=False),
        Binding('4', 'show_tab(3)', 'Balances', show=False),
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
        self._sorts: dict[str, Sort] = {
            'budgets': None,
            'transactions': None,
            'balances': None,
        }
        self._drills: dict[str, list[dict[str, object]]] = {}
        self._view = 0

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
                yield Static(id='analytics-summary')
                with TabbedContent(initial='overview', id='views'):
                    with TabPane('Overview', id='overview'):
                        yield DataTable(
                            id='pace-table', cursor_type='row', zebra_stripes=True
                        )
                        yield Static(id='projection')
                    with TabPane('Trends', id='trends'):
                        yield Static(id='trend-sparks')
                        yield DataTable(id='cashflow-table', zebra_stripes=True)
                        yield DataTable(
                            id='delta-table', cursor_type='row', zebra_stripes=True
                        )
                        with Horizontal(id='trend-panels'):
                            yield Static(id='split')
                            yield Static(id='yoy')
                    with TabPane('Spending', id='spending'):
                        with Horizontal(id='analytics-row'):
                            with Vertical():
                                yield DataTable(
                                    id='category-table',
                                    cursor_type='row',
                                    zebra_stripes=True,
                                )
                            with Vertical():
                                yield DataTable(
                                    id='merchant-table',
                                    cursor_type='row',
                                    zebra_stripes=True,
                                )
                        with Horizontal(id='calendar'):
                            yield Static(id='weekday')
                            yield Static(id='month-day')
                    with TabPane('Recurring', id='recurring'):
                        yield DataTable(
                            id='recurring-table', cursor_type='row', zebra_stripes=True
                        )
                        yield Static(id='recurring-total')
                    with TabPane('Anomalies', id='anomalies'):
                        yield DataTable(
                            id='anomaly-table', cursor_type='row', zebra_stripes=True
                        )
            with TabPane('Balances', id='balances'):
                yield Static(id='balances-summary')
                yield DataTable(
                    id='balances-table', cursor_type='row', zebra_stripes=True
                )
                yield Static(id='balances-trend')
        yield Static(id='status')
        yield Footer()

    def on_mount(self) -> None:
        columns = {
            '#pace-table': (
                'Category',
                'Spent',
                'Cap',
                '%',
                'Pace (│ is today)',
                'Status',
            ),
            '#cashflow-table': (
                'Month',
                'Income',
                'Spend',
                'Net',
                'Saved',
                'Cumulative net',
                'Spend',
            ),
            '#delta-table': (
                'Category',
                'This month',
                'Last month',
                '3-mo avg',
                'vs avg',
                '6 months',
            ),
            '#category-table': ('Category', 'Spend', 'Count'),
            '#merchant-table': (
                'Top merchants',
                'Spend',
                'Visits',
                'Avg ticket',
                'vs prior',
            ),
            '#recurring-table': (
                'Merchant',
                'Category',
                'Amount',
                'Every',
                'Last',
                'Next',
                'Per year',
                'Price change',
            ),
            '#anomaly-table': (
                'Date',
                'Merchant',
                'Category',
                'Amount',
                'Typical',
                'Flag',
            ),
        }
        for selector, labels in columns.items():
            self.query_one(selector, DataTable).add_columns(*labels)
        self.sub_title = self.service.environment
        self.action_refresh()

    # --- refresh ---------------------------------------------------------------

    def action_refresh(self) -> None:
        self._refresh_budgets()
        self._refresh_transactions()
        self._refresh_analytics()
        self._refresh_balances()
        self._refresh_status()

    def _refresh_budgets(self) -> None:
        table = self.query_one('#budgets-table', DataTable)
        table.clear(columns=True)
        sort = self._sorts['budgets']
        table.add_columns(*sort_labels(BUDGET_COLUMNS, sort))
        statuses = self._statuses = sort_items(
            self.service.budgets(self.period), BUDGET_COLUMNS, sort
        )
        self.query_one('#budgets-title', Static).update(
            f'{self.kind.value.capitalize()} budgets for {self.period.label}'
            '  (\\[ and ] change period, k changes kind, s sorts)'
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
        table.clear(columns=True)
        sort = self._sorts['transactions']
        table.add_columns(*sort_labels(TRANSACTION_COLUMNS, sort))
        self._rows = sort_items(
            self.service.transactions(self.filters), TRANSACTION_COLUMNS, sort
        )
        for n, row in enumerate(self._rows):
            t = row.transaction
            cells = [
                t.period_date.isoformat(),
                row.account_name,
                row.merchant,
                row.description,
                t.amount.format(),
                row.category.name if row.category else Text('—', style='dim'),
                row.source.value if row.source else '',
                'yes' if t.pending else '',
                _link_label(row),
            ]
            if row.superseded:  # replaced by its purchases: shown, but not counted
                cells = [Text(str(c), style='dim') for c in cells]
            table.add_row(*cells, key=str(n))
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
        if q.only_ids is not None:
            parts.append('linked rows only')
        shown = f'{len(self._rows)} transactions'
        return f'{shown}; filters: ' + (', '.join(parts) if parts else 'none')

    def _refresh_analytics(self) -> None:
        view = self.service.analytics(self.period)
        ins_ = view.insights
        self._drills = {k: v for k, v in self._drills.items() if k == '#balances-table'}
        name = VIEWS[self._view][1]
        self.query_one('#analytics-title', Static).update(
            Text(
                f'{name} for {self.period.label}'
                '  (v / V change view, [ ] period, k kind, Enter shows transactions)'
            )
        )
        self.query_one('#analytics-summary', Static).update(render.summary_strip(ins_))
        self._fill_pace(ins_)
        self._fill_trends(ins_)
        self._fill_spending(view)
        self._fill_recurring(ins_)
        self._fill_anomalies(ins_)

    def _span(self, period: Period) -> dict[str, object]:
        return {'since': period.start, 'until': period.end - timedelta(days=1)}

    def _category_drill(
        self, category_id: int | None, period: Period
    ) -> dict[str, object]:
        if category_id is None:
            return {'review_only': True} | self._span(period)
        return {'category_id': category_id} | self._span(period)

    def _fill_pace(self, ins_: ins.Insights) -> None:
        table = self.query_one('#pace-table', DataTable)
        table.clear()
        drills = self._drills['#pace-table'] = []
        for p in ins_.pace:
            s = p.status
            style = render.LEVEL_STYLE[p.level]
            table.add_row(
                s.category.name,
                s.spent.format(),
                s.budget.cap.format() if s.budget.cap else '',
                f'{s.fraction * 100:.0f}%',
                render.pace_bar(s.fraction, p.elapsed, p.level),
                Text(render.LEVEL_LABEL[p.level], style=style),
            )
            drills.append(self._category_drill(s.category.category_id, self.period))
        self.query_one('#projection', Static).update(render.projection_text(ins_))

    def _fill_trends(self, ins_: ins.Insights) -> None:
        self.query_one('#trend-sparks', Static).update(render.trend_sparks(ins_))
        table = self.query_one('#cashflow-table', DataTable)
        table.clear()
        top = max((f.spend.cents for f in ins_.months), default=0)
        for flow, cumulative in zip(ins_.months, ins_.cumulative, strict=True):
            table.add_row(
                flow.month.label,
                flow.income.format(),
                flow.spend.format(),
                render.signed(flow.net),
                render.percent(flow.savings_rate) or '—',
                render.signed(cumulative),
                Text(bar(flow.spend.cents / top if top > 0 else 0), style='red'),
            )
        deltas = self.query_one('#delta-table', DataTable)
        deltas.clear()
        drills = self._drills['#delta-table'] = []
        ids = {c.name.casefold(): c.category_id for c in self.service.categories()}
        for t in ins_.trends:
            deltas.add_row(
                t.name,
                t.this.format(),
                t.last.format(),
                t.average.format(),
                render.change(t.delta),
                sparkline(t.history),
            )
            drills.append(
                self._category_drill(ids.get(t.name.casefold()), ins_.trend_anchor)
            )
        self.query_one('#split', Static).update(render.split_text(ins_))
        self.query_one('#yoy', Static).update(render.yoy_text(ins_))

    def _fill_spending(self, view: AnalyticsView) -> None:
        cats = self.query_one('#category-table', DataTable)
        cats.clear()
        drills = self._drills['#category-table'] = []
        for c in view.by_category:
            cats.add_row(c.name, c.spend.format(), str(c.count))
            drills.append(self._category_drill(c.category_id, self.period))
        merchants = self.query_one('#merchant-table', DataTable)
        merchants.clear()
        drills = self._drills['#merchant-table'] = []
        for m in view.merchants:
            merchants.add_row(
                m.merchant,
                m.spend.format(),
                str(m.count),
                m.average.format(),
                render.change(m.change),
            )
            drills.append({'text': m.merchant} | self._span(self.period))
        self.query_one('#weekday', Static).update(render.weekday_text(view.insights))
        self.query_one('#month-day', Static).update(render.month_day_text(view.insights))

    def _fill_recurring(self, ins_: ins.Insights) -> None:
        table = self.query_one('#recurring-table', DataTable)
        table.clear()
        drills = self._drills['#recurring-table'] = []
        for r in ins_.recurring:
            bump = r.increase
            table.add_row(
                r.merchant,
                r.category or Text('—', style='dim'),
                r.amount.format(),
                r.cadence,
                r.last.isoformat(),
                r.next.isoformat(),
                r.annual.format(),
                Text(f'▲ +{bump.format()}', style='bold red') if bump else '',
            )
            drills.append({'text': r.merchant})
        yearly = sum(r.annual.cents for r in ins_.recurring)
        raised = sum(1 for r in ins_.recurring if r.increase)
        total = Text(
            f'{len(ins_.recurring)} recurring charges: '
            f'{Money(round(yearly / 12)).format()}/month, {Money(yearly).format()}/year'
        )
        if raised:
            total.append(f'; {raised} charged more than last time', style='bold red')
        self.query_one('#recurring-total', Static).update(total)

    def _fill_anomalies(self, ins_: ins.Insights) -> None:
        table = self.query_one('#anomaly-table', DataTable)
        table.clear()
        drills = self._drills['#anomaly-table'] = []
        for a in ins_.anomalies:
            e = a.entry
            table.add_row(
                e.day.isoformat(),
                e.merchant,
                e.category or Text('—', style='dim'),
                a.spend.format(),
                a.typical.format() if a.typical else '',
                Text(a.flag, style='bold red'),
            )
            drills.append({'text': e.merchant} | self._span(self.period))

    def _refresh_balances(self) -> None:
        view = self.service.balances()
        table = self.query_one('#balances-table', DataTable)
        table.clear(columns=True)
        sort = self._sorts['balances']
        table.add_columns(*sort_labels(BALANCE_COLUMNS, sort))
        drills = self._drills['#balances-table'] = []
        for row in sort_items(view.rows, BALANCE_COLUMNS, sort):
            a, snap = row.account, row.snapshot
            table.add_row(
                row.institution,
                a.name,
                a.subtype or a.type,
                a.mask or '',
                render.signed(row.worth) if row.worth else Text('—', style='dim'),
                snap.available.format() if snap and snap.available else '',
                snap.limit.format() if snap and snap.limit else '',
                snap.taken_at.astimezone().strftime('%Y-%m-%d %H:%M')
                if snap
                else Text('never', style='dim'),
            )
            drills.append({'account_id': a.account_id})
        self.query_one('#balances-summary', Static).update(
            render.net_worth_summary(view.net_worth)
        )
        self.query_one('#balances-trend', Static).update(
            render.net_worth_trend(view.series)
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
            'analytics': VIEWS[self._view][2],
            'balances': '#balances-table',
        }[TABS[index]]
        self.call_after_refresh(lambda: self.query_one(table, DataTable).focus())

    def action_next_view(self, step: int) -> None:
        self._view = (self._view + step) % len(VIEWS)
        name, label, table = VIEWS[self._view]
        self.query_one('#views', TabbedContent).active = name
        self._refresh_analytics()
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
            'unlink_row',
            'link_row',
            'show_linked',
        }:
            return on_transactions
        if action in {'edit_budget', 'add_budget'}:
            return not on_transactions and self._tab == 'budgets'
        if action in {'sort', 'reverse_sort'}:
            return self._tab in self._sorts
        if action == 'next_view':
            return self._tab == 'analytics'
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
        table_id = event.data_table.id or ''
        if table_id == 'txn-table':
            self.action_recategorize()
        else:
            self._drill(table_id, event.cursor_row)

    # --- sorting ----------------------------------------------------------------

    def _columns(self, tab: str) -> Sequence[SortColumn]:  # type: ignore[type-arg]
        return {
            'budgets': BUDGET_COLUMNS,
            'transactions': TRANSACTION_COLUMNS,
            'balances': BALANCE_COLUMNS,
        }[tab]

    def _refresh_sorted(self, tab: str) -> None:
        {
            'budgets': self._refresh_budgets,
            'transactions': self._refresh_transactions,
            'balances': self._refresh_balances,
        }[tab]()

    def sort_by(self, tab: str, column: int) -> None:
        """Sort `tab` by `column`: ascending, or flipped if it is already the key."""
        current = self._sorts[tab]
        descending = current is not None and current[0] == column and not current[1]
        self._sorts[tab] = (column, descending)
        self._refresh_sorted(tab)

    def action_sort(self) -> None:
        tab = self._tab
        labels = sort_labels(self._columns(tab), self._sorts[tab])
        choices = [Choice(label, n) for n, label in enumerate(labels)]
        choices.append(Choice('Default order', -1))
        self.push_screen(
            PickScreen('Sort by', choices), lambda n: self._picked_sort(tab, n)
        )

    def _picked_sort(self, tab: str, column: int | None) -> None:
        if column is None:
            return
        if column < 0:
            self._sorts[tab] = None
            self._refresh_sorted(tab)
        else:
            self.sort_by(tab, column)

    def action_reverse_sort(self) -> None:
        tab = self._tab
        current = self._sorts[tab]
        self._sorts[tab] = (0, False) if current is None else (current[0], not current[1])
        self._refresh_sorted(tab)

    def on_data_table_header_selected(self, event: DataTable.HeaderSelected) -> None:
        tab = {
            'budgets-table': 'budgets',
            'txn-table': 'transactions',
            'balances-table': 'balances',
        }.get(event.data_table.id or '')
        if tab is not None:
            self.sort_by(tab, event.column_index)

    # --- drill-down -------------------------------------------------------------

    def _drill(self, table_id: str, row: int) -> None:
        targets = self._drills.get(f'#{table_id}', [])
        if not 0 <= row < len(targets):
            return
        target = targets[row]
        self.filters = TransactionQuery(**target)  # type: ignore[arg-type]
        box = self.query_one('#filter-text', Input)
        box.value = self.filters.text
        self._refresh_transactions()
        self.action_show_tab(TABS.index('transactions'))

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
        choices = [Choice(c.name, c) for c in self.service.transaction_categories()]
        self.push_screen(
            PickScreen(f'Category for {row.merchant}', choices),
            lambda category: self._chosen(row, category),
        )

    # --- links -------------------------------------------------------------------

    def action_unlink_row(self) -> None:
        row = self._selected_row()
        if row is None:
            return
        if row.linked_to is None and not row.covers:
            self.notify('This row is not linked', severity='warning')
            return
        count = self.service.unlink(row.transaction.transaction_id)
        self.notify(f'{row.merchant}: {count} link{"" if count == 1 else "s"} removed')
        self.action_refresh()

    def action_link_row(self) -> None:
        row = self._selected_row()
        if row is None:
            return
        if not row.is_detail:
            self.notify(
                'Select the Amazon or PayPal purchase to link to a charge',
                severity='warning',
            )
            return
        if row.linked_to is not None:
            self.notify('Already linked; unlink it first (u)', severity='warning')
            return
        found = self.service.link_candidates(row.transaction.transaction_id)
        if not found:
            self.notify('No charge near that date', severity='warning')
            return
        choices = [
            Choice(
                f'{c.transaction.period_date}  {c.transaction.amount.format():>10}  '
                f'{c.merchant[:18]}  {c.account_name[:14]}',
                c.transaction.transaction_id,
            )
            for c in found
        ]
        self.push_screen(
            PickScreen(
                f'Charge that paid {row.merchant} {row.transaction.amount.format()}',
                choices,
            ),
            lambda settlement: self._linked(row, settlement),
        )

    def _linked(self, row: TransactionRow, settlement_id: TransactionId | None) -> None:
        if settlement_id is None:
            return
        try:
            self.service.link(row.transaction.transaction_id, settlement_id)
        except GoldmanError as e:
            self.notify(str(e), severity='error')
            return
        self.notify(f'{row.merchant} linked; the charge no longer counts')
        self.action_refresh()

    def action_show_linked(self) -> None:
        row = self._selected_row()
        if row is None:
            return
        if row.linked_to is None and not row.covers:
            self.notify('This row is not linked', severity='warning')
            return
        ids = self.service.linked_ids(row.transaction.transaction_id)
        self.filters = TransactionQuery(only_ids=ids)
        self._refresh_transactions()

    def _selected_row(self) -> TransactionRow | None:
        table = self.query_one('#txn-table', DataTable)
        if not self._rows or table.row_count == 0:
            return None
        index = table.cursor_row
        return self._rows[index] if 0 <= index < len(self._rows) else None

    def _chosen(self, row: TransactionRow, category: TransactionCategory | None) -> None:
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
        self,
        row: TransactionRow,
        category: TransactionCategory,
        option: RuleOption | None,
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
