"""Text drawing for the TUI: bars, sparklines, and the Analytics panels.

Pure functions from numbers to `rich.text.Text`, so they are tested without Textual.
"""

from rich.text import Text

from goldman.core import insights as ins
from goldman.core.money import Money

BAR_WIDTH = 20
LEVEL_STYLE = {'ok': 'green', 'watch': 'yellow', 'ahead': 'red', 'over': 'bold red'}
LEVEL_LABEL = {
    'ok': 'on pace',
    'watch': 'a bit fast',
    'ahead': 'ahead of pace',
    'over': 'over the cap',
}
WEEKDAYS = ('Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun')


def bar(fraction: float, width: int = BAR_WIDTH) -> str:
    filled = min(width, round(max(fraction, 0.0) * width))
    return '█' * filled + '░' * (width - filled)


def sparkline(values: list[int]) -> str:
    blocks = '▁▂▃▄▅▆▇█'
    top = max(values, default=0)
    if top <= 0:
        return blocks[0] * len(values)
    return ''.join(blocks[min(7, max(v, 0) * 8 // top)] for v in values)


def pace_bar(fraction: float, elapsed: float, level: str, width: int = 24) -> Text:
    """A budget bar with a `│` where the calendar is: fill past it means spending
    faster than time passes."""
    marker = min(width - 1, round(elapsed * width))
    cells = list(bar(fraction, width))
    cells[marker] = '│'
    return Text(''.join(cells), style=LEVEL_STYLE[level])


def percent(value: float | None, *, signed: bool = False) -> str:
    if value is None:
        return ''
    return f'{value * 100:+.0f}%' if signed else f'{value * 100:.0f}%'


def change(value: float | None) -> Text:
    """A change in spend: red when it rose, green when it fell, `new` with no base."""
    if value is None:
        return Text('new', style='cyan')
    if abs(value) < 0.005:
        return Text('0%', style='dim')
    return Text(percent(value, signed=True), style='red' if value > 0 else 'green')


def money(value: Money) -> str:
    return value.format()


def signed(value: Money) -> Text:
    style = 'green' if value.cents > 0 else ('red' if value.cents < 0 else 'dim')
    return Text(value.format(), style=style)


def _cell(label: str, value: str, width: int) -> tuple[str, str]:
    return label.ljust(width), value.ljust(width)


def summary_strip(view: ins.Insights, width: int = 30) -> Text:
    """Four headline numbers: spent, budget left, savings rate, projected total."""
    rate = 'n/a (no income)' if view.savings_rate is None else percent(view.savings_rate)
    left = 'no budgets' if view.budget_remaining is None else money(view.budget_remaining)
    if view.projection is None:
        projected, projected_style = 'past period', 'dim'
    else:
        projected = money(view.projection.total)
        over = view.projection.budget is not None and (
            view.projection.total > view.projection.budget
        )
        projected_style = 'bold red' if over else 'bold'
    cells = [
        ('Spent', money(view.spent), 'bold'),
        (
            'Budget left',
            left,
            'bold red'
            if view.budget_remaining is not None and view.budget_remaining.cents < 0
            else 'bold',
        ),
        ('Savings rate', rate, 'bold'),
        (f'Projected {view.period.kind.value} end', projected, projected_style),
    ]
    text = Text()
    for label, _, _ in cells:
        text.append(label.ljust(width), style='dim')
    text.append('\n')
    for _, value, style in cells:
        text.append(value.ljust(width), style=style)
    return text


def projection_text(view: ins.Insights) -> Text:
    p = view.projection
    text = Text()
    if p is None:
        text.append('Projection: only for the current period.', style='dim')
        return text
    text.append('Projected end of period  ', style='bold')
    text.append(money(p.total), style='bold')
    if p.budget is not None:
        left = p.budget - p.total
        text.append(f' against budgets of {money(p.budget)} ')
        text.append(
            f'({money(left)} left)' if left.cents >= 0 else f'({money(-left)} over)',
            style='green' if left.cents >= 0 else 'bold red',
        )
    text.append(
        f'\n  {money(p.spent)} so far + {money(p.upcoming)} of recurring charges due'
        f' + {money(p.daily_rate)}/day x {p.days_left} days left',
        style='dim',
    )
    return text


def split_text(view: ins.Insights) -> Text:
    """Fixed / variable / discretionary as a stacked bar and a percentage table."""
    text = Text('Fixed, variable, discretionary\n', style='bold')
    styles = {ins.FIXED: 'blue', ins.VARIABLE: 'yellow', ins.DISCRETIONARY: 'magenta'}
    width = 40
    stacked = Text()
    for line in view.split:
        stacked.append('█' * round(line.fraction * width), style=styles[line.bucket])
    text.append_text(stacked)
    for line in view.split:
        text.append(f'\n{line.bucket:<14}', style=styles[line.bucket])
        text.append(f'{money(line.spend):>12} {percent(line.fraction):>5}')
    return text


def yoy_text(view: ins.Insights) -> Text:
    text = Text('Year over year\n', style='bold')
    y = view.year_over_year
    if y is None:
        text.append('Needs a year of history.', style='dim')
        return text
    text.append(
        f'{view.period.label}  {money(y.current)} vs {y.label}  {money(y.previous)}  '
    )
    text.append_text(change(y.change(y.current, y.previous)))
    text.append(f'\nYear to date  {money(y.ytd_current)} vs {money(y.ytd_previous)}  ')
    text.append_text(change(y.change(y.ytd_current, y.ytd_previous)))
    return text


def weekday_text(view: ins.Insights) -> Text:
    text = Text('Spend by day of week', style='bold')
    top = max(view.weekday, default=0)
    for name, cents in zip(WEEKDAYS, view.weekday, strict=True):
        text.append(f'\n{name} ')
        text.append(bar(cents / top if top > 0 else 0, 20), style='cyan')
        text.append(f' {money(Money(cents))}')
    return text


def month_day_text(view: ins.Insights) -> Text:
    days = view.month_day
    text = Text('Spend by day of month\n', style='bold')
    text.append(sparkline(days), style='cyan')
    ruler = [' '] * 31
    for day in (1, 5, 10, 15, 20, 25, 30):
        for n, ch in enumerate(str(day)):
            ruler[day - 1 + n] = ch
    text.append('\n' + ''.join(ruler).rstrip(), style='dim')
    if any(days):
        peak = max(range(31), key=lambda n: days[n])
        text.append(f'\nBusiest: day {peak + 1} ({money(Money(days[peak]))})')
    return text


def trend_sparks(view: ins.Insights) -> Text:
    first, last = view.months[0].month.label, view.months[-1].month.label
    text = Text('Spend ')
    text.append(sparkline([f.spend.cents for f in view.months]), style='red')
    text.append('  Income ')
    text.append(sparkline([f.income.cents for f in view.months]), style='green')
    text.append(f'  {first} → {last}', style='dim')
    return text


NET_WORTH_POINTS = 60


def net_worth_summary(worth: ins.NetWorth) -> Text:
    text = Text()
    for label, value, style in (
        ('Assets', worth.assets, 'green'),
        ('Liabilities', worth.liabilities, 'red'),
        ('Net worth', worth.net, 'bold green' if worth.net.cents >= 0 else 'bold red'),
    ):
        text.append(f'{label} ', style='dim')
        text.append(money(value).ljust(14), style=style)
    return text


def net_worth_trend(series: list[ins.NetWorthPoint]) -> Text:
    """Net worth over the stored snapshots as a sparkline (the last 60 days with one),
    with the start, the end, and the change."""
    if len(series) < 2:
        return Text(
            'Net worth history builds up as goldman syncs; one day of balances so far.'
            if series
            else 'No balances stored yet; run goldman sync.',
            style='dim',
        )
    points = series[-NET_WORTH_POINTS:]
    cents = [p.worth.net.cents for p in points]
    low = min(cents)
    first, last = points[0], points[-1]
    delta = Money(cents[-1] - cents[0])
    text = Text('Net worth ')
    text.append(sparkline([c - low for c in cents]), style='cyan')
    text.append(f'\n{first.day} {money(first.worth.net)} → {last.day} ')
    text.append(money(last.worth.net), style='bold')
    text.append('  ')
    text.append(
        ('+' if delta.cents > 0 else '') + money(delta),
        style='green' if delta.cents > 0 else ('red' if delta.cents < 0 else 'dim'),
    )
    return text
