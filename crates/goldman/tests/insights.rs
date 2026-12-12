//! What the Analytics view computes, from fixed dates and no database.
#![allow(
    clippy::float_cmp,
    clippy::cast_precision_loss,
    clippy::redundant_closure_for_method_calls,
    clippy::assigning_clones
)]

mod support;

use goldman::domain::insights::{self as ins, Cadence, Entry, PaceLevel};
use goldman::domain::{
    Account, BalanceSnapshot, Budget, BudgetStatus, Category, Currency, Money, Period, PeriodKind,
};
use jiff::Timestamp;
use jiff::civil::{Date, Weekday};
use support::*;

fn nov() -> Period {
    Period::containing(PeriodKind::Month, day(2026, 11, 1), Weekday::Monday)
}
fn today() -> Date {
    day(2026, 11, 15)
}

fn spend_full(on: Date, amount: &str, merchant: &str, category: &str, counts: bool) -> Entry {
    let mut t = txn(&format!("{merchant}-{on}-{amount}"), amount, on);
    t.merchant_name = Some(merchant.to_owned());
    t.name = merchant.to_owned();
    Entry::new(t, Some(category), counts)
}
fn spend(on: Date, amount: &str) -> Entry {
    spend_full(on, amount, "Shop", "dining", true)
}
fn spend_at(on: Date, amount: &str, merchant: &str) -> Entry {
    spend_full(on, amount, merchant, "dining", true)
}
fn spend_in(on: Date, amount: &str, category: &str) -> Entry {
    spend_full(on, amount, "Shop", category, true)
}
fn income_in(on: Date, amount: &str, category: &str) -> Entry {
    let mut t = txn(&format!("in-{on}-{amount}"), "0.00", on);
    t.merchant_name = Some("Employer".to_owned());
    t.name = "Employer".to_owned();
    t.amount = Money::parse(amount).unwrap();
    Entry::new(t, Some(category), false)
}
fn income(on: Date, amount: &str) -> Entry {
    income_in(on, amount, "income")
}

fn status(name: &str, cap: i64, spent: i64) -> BudgetStatus {
    BudgetStatus {
        category: Category {
            id: 1,
            ..Category::new(name)
        },
        budget: Budget {
            id: 1,
            category_id: 1,
            period_kind: PeriodKind::Month,
            cap: Some(Money::usd(cap)),
            effective_from: day(2026, 1, 1),
            thresholds: None,
        },
        spent: Money::usd(spent),
        remaining: Money::usd(cap - spent),
        fraction: spent as f64 / cap as f64,
    }
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} is not {b}");
}

// --- pace ---------------------------------------------------------------------------

#[test]
fn pace_flags_spending_that_outruns_the_calendar() {
    let lines = ins::pace(
        &[
            status("ok", 10000, 4000),
            status("hot", 10000, 7500),
            status("over", 10000, 12000),
        ],
        &nov(),
        today(),
    );
    let level = |n: &str| {
        lines
            .iter()
            .find(|l| l.status.category.name == n)
            .unwrap()
            .level
    };
    assert_eq!(level("ok"), PaceLevel::Ok);
    assert_eq!(level("hot"), PaceLevel::Ahead);
    assert_eq!(level("over"), PaceLevel::Over);
}

#[test]
fn pace_slightly_ahead_is_a_watch() {
    let lines = ins::pace(&[status("x", 10000, 5200)], &nov(), today());
    assert_eq!(lines[0].level, PaceLevel::Watch);
}

#[test]
fn pace_orders_the_furthest_ahead_first() {
    let lines = ins::pace(
        &[status("a", 10000, 1000), status("b", 10000, 9000)],
        &nov(),
        today(),
    );
    let names: Vec<_> = lines
        .iter()
        .map(|l| l.status.category.name.as_str())
        .collect();
    assert_eq!(names, ["b", "a"]);
}

#[test]
fn elapsed_is_clamped_outside_the_period() {
    assert_eq!(ins::elapsed_fraction(&nov(), day(2026, 10, 1)), 0.0);
    assert_eq!(ins::elapsed_fraction(&nov(), day(2026, 12, 1)), 1.0);
    assert_eq!(ins::elapsed_fraction(&nov(), day(2026, 11, 30)), 1.0);
    near(ins::elapsed_fraction(&nov(), today()), 0.5);
}

// --- cash flow ----------------------------------------------------------------------

#[test]
fn cashflow_has_income_spend_net_savings_rate_and_running_total() {
    let entries = [
        income(day(2026, 10, 1), "1000.00"),
        spend(day(2026, 10, 5), "400.00"),
        income(day(2026, 11, 1), "1000.00"),
        spend(day(2026, 11, 5), "1200.00"),
        spend_full(day(2026, 11, 6), "50.00", "Shop", "transfers", false),
    ];
    let months = ins::months_ending(&nov(), 2);
    let flows = ins::cashflow(&entries, &months);

    let labels: Vec<_> = flows.iter().map(|f| f.month.label()).collect();
    assert_eq!(labels, ["2026-10", "2026-11"]);
    let nets: Vec<_> = flows.iter().map(|f| f.net().cents()).collect();
    assert_eq!(nets, [60000, -20000]);
    near(flows[0].savings_rate.unwrap(), 0.6);
    near(flows[1].savings_rate.unwrap(), -0.2);
    let running: Vec<_> = ins::running_net(&flows).iter().map(|m| m.cents()).collect();
    assert_eq!(running, [60000, 40000]);
}

#[test]
fn no_income_has_no_savings_rate() {
    assert_eq!(ins::savings_rate(Money::usd(0), Money::usd(500)), None);
}

#[test]
fn money_in_under_another_category_is_not_income() {
    let refund = income_in(day(2026, 11, 2), "20.00", "shopping");
    assert_eq!(ins::income_total(&[refund], &nov()).cents(), 0);
}

// --- category trends ----------------------------------------------------------------

fn trend_entries() -> Vec<Entry> {
    vec![
        spend_in(day(2026, 8, 5), "100.00", "groceries"),
        spend_in(day(2026, 9, 5), "100.00", "groceries"),
        spend_in(day(2026, 10, 5), "100.00", "groceries"),
        spend_in(day(2026, 11, 5), "142.00", "groceries"),
        spend_in(day(2026, 11, 6), "30.00", "travel"),
        spend_in(day(2026, 9, 6), "10.00", "dining"),
        spend_in(day(2026, 11, 7), "12.00", "dining"),
    ]
}

#[test]
fn trends_compare_this_month_to_last_and_the_three_month_average() {
    let trends = ins::category_trends(&trend_entries(), &nov());
    let g = trends.iter().find(|t| t.name == "groceries").unwrap();
    assert_eq!(g.this.cents(), 14200);
    assert_eq!(g.last.cents(), 10000);
    assert_eq!(g.average.cents(), 10000);
    near(g.delta().unwrap(), 0.42);
    assert_eq!(
        g.history[g.history.len() - 4..],
        [10000, 10000, 10000, 14200]
    );
}

#[test]
fn trends_put_new_categories_first_then_the_biggest_change() {
    let trends = ins::category_trends(&trend_entries(), &nov());
    let names: Vec<_> = trends.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["travel", "dining", "groceries"]);
    assert_eq!(trends[0].delta(), None);
}

#[test]
fn trends_leave_out_income_and_transfers() {
    let entries = [
        income(day(2026, 11, 1), "100.00"),
        spend_full(day(2026, 11, 2), "9.00", "Shop", "transfers", false),
    ];
    assert!(ins::category_trends(&entries, &nov()).is_empty());
}

// --- spend split --------------------------------------------------------------------

#[test]
fn split_buckets_default_categories_and_treats_unknown_as_variable() {
    let entries = [
        spend_in(day(2026, 11, 1), "500.00", "housing"),
        spend_in(day(2026, 11, 2), "300.00", "groceries"),
        spend_in(day(2026, 11, 3), "200.00", "dining"),
        spend_in(day(2026, 11, 4), "100.00", "pets"),
    ];
    let split = ins::spend_split(&entries, &nov());
    let cents: Vec<_> = split
        .iter()
        .map(|s| (s.bucket.as_str(), s.spend.cents()))
        .collect();
    assert_eq!(
        cents,
        [
            ("fixed", 50000),
            ("variable", 40000),
            ("discretionary", 20000)
        ]
    );
    near(split[0].fraction, 500.0 / 1100.0);
}

#[test]
fn split_of_an_empty_period_has_zero_fractions() {
    let fractions: Vec<_> = ins::spend_split(&[], &nov())
        .iter()
        .map(|s| s.fraction)
        .collect();
    assert_eq!(fractions, [0.0, 0.0, 0.0]);
}

// --- recurring ----------------------------------------------------------------------

fn monthly(amounts: &[&str], merchant: &str) -> Vec<Entry> {
    let months = [
        (2026, 6),
        (2026, 7),
        (2026, 8),
        (2026, 9),
        (2026, 10),
        (2026, 11),
    ];
    months[months.len() - amounts.len()..]
        .iter()
        .zip(amounts)
        .map(|(&(y, m), a)| spend_full(day(y, m, 3), a, merchant, "subscriptions", true))
        .collect()
}

#[test]
fn recurring_finds_a_monthly_charge_with_its_next_date_and_annual_cost() {
    let found = ins::detect_recurring(&monthly(&["15.49"; 5], "Netflix"), today());
    assert_eq!(found.len(), 1);
    let r = &found[0];
    assert_eq!(
        (r.merchant.as_str(), r.cadence),
        ("Netflix", Cadence::Monthly)
    );
    assert_eq!(r.amount.cents(), 1549);
    assert_eq!(r.last, day(2026, 11, 3));
    assert_eq!(r.next, day(2026, 12, 3));
    assert_eq!(r.annual().cents(), 1549 * 12);
    assert_eq!(r.increase(), None);
}

#[test]
fn recurring_flags_a_price_increase() {
    let mut amounts = vec!["15.49"; 4];
    amounts.push("17.99");
    let found = ins::detect_recurring(&monthly(&amounts, "Netflix"), today());
    assert_eq!(found[0].increase(), Some(Money::usd(250)));
}

#[test]
fn recurring_ignores_erratic_amounts_and_irregular_gaps() {
    let mut entries = monthly(&["10.00", "90.00", "25.00", "60.00"], "Grocer");
    entries.extend([1, 2, 9, 11, 14].map(|d| spend_at(day(2026, 11, d), "12.00", "Cafe")));
    assert!(ins::detect_recurring(&entries, today()).is_empty());
}

#[test]
fn recurring_needs_three_charges_and_a_recent_one() {
    let mut entries = monthly(&["15.00"; 2], "Netflix");
    entries.extend([2, 3, 4].map(|m| spend_at(day(2026, m, 1), "9.00", "Old")));
    assert!(ins::detect_recurring(&entries, today()).is_empty());
}

#[test]
fn an_annual_charge_needs_only_two() {
    let entries = [
        spend_full(day(2025, 11, 30), "99.00", "Prime", "subscriptions", true),
        spend_full(day(2026, 11, 28), "99.00", "Prime", "subscriptions", true),
    ];
    let found = ins::detect_recurring(&entries, today());
    assert_eq!(found[0].cadence, Cadence::Annual);
    assert_eq!(found[0].next, day(2027, 11, 28));
}

#[test]
fn recurring_weekly() {
    let entries =
        [(10, 18), (10, 25), (11, 1), (11, 8)].map(|(m, d)| spend_at(day(2026, m, d), "5.00", "W"));
    let found = ins::detect_recurring(&entries, today());
    assert_eq!(found[0].cadence, Cadence::Weekly);
    assert_eq!(found[0].next, day(2026, 11, 15));
}

#[test]
fn month_end_charges_step_to_the_end_of_a_shorter_month() {
    let entries =
        [(8, 31), (9, 30), (10, 31)].map(|(m, d)| spend_at(day(2026, m, d), "10.00", "Gym"));
    let found = ins::detect_recurring(&entries, day(2026, 11, 5));
    assert_eq!(found[0].next, day(2026, 11, 30));
}

// --- anomalies ----------------------------------------------------------------------

fn history() -> Vec<Entry> {
    [1, 5, 9, 13]
        .map(|d| spend_at(day(2026, 10, d), "20.00", &format!("Cafe{d}")))
        .to_vec()
}

#[test]
fn anomaly_flags_a_purchase_far_above_the_categorys_typical_size() {
    let mut entries = history();
    entries.push(spend_at(day(2026, 11, 3), "70.00", "Cafe1"));
    let rows = ins::anomalies(&entries, &nov());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].typical, Some(Money::usd(2000)));
    near(rows[0].ratio.unwrap(), 3.5);
    assert_eq!(rows[0].flag(), "3.5x typical");
}

#[test]
fn anomaly_flags_a_large_first_time_merchant() {
    let mut entries = history();
    entries.push(spend_at(day(2026, 11, 3), "250.00", "Brand New"));
    let rows = ins::anomalies(&entries, &nov());
    assert!(rows[0].first_time);
    assert!(rows[0].flag().contains("first-time merchant"));
}

#[test]
fn no_first_time_flag_without_any_history() {
    let rows = ins::anomalies(&[spend_at(day(2026, 11, 3), "250.00", "Brand New")], &nov());
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].first_time && !rows[0].flagged());
}

#[test]
fn anomalies_list_the_largest_first_and_keep_small_flagged_ones() {
    let mut entries = history();
    entries.push(spend_full(
        day(2026, 11, 2),
        "500.00",
        "Cafe1",
        "housing",
        true,
    ));
    entries.push(spend_at(day(2026, 11, 3), "60.00", "Cafe2"));
    for n in 0..20 {
        entries.push(spend_full(
            day(2026, 11, 4),
            &format!("{}.00", 100 + n),
            &format!("Big{n}"),
            "housing",
            true,
        ));
    }
    let rows = ins::anomalies(&entries, &nov());
    let amounts: Vec<_> = rows.iter().map(|a| a.spend.cents()).collect();
    assert!(amounts.windows(2).all(|w| w[0] >= w[1]));
    assert!(
        rows.iter()
            .any(|a| a.entry.merchant() == "Cafe2" && a.flagged())
    );
    assert!(rows.len() <= ins::TOP_TRANSACTIONS * 2);
}

// --- calendar -----------------------------------------------------------------------

#[test]
fn weekday_and_day_of_month_totals() {
    let entries = [
        spend(day(2026, 11, 2), "10.00"),
        spend(day(2026, 11, 9), "5.00"),
        spend(day(2026, 11, 8), "7.00"),
    ];
    let weekday = ins::weekday_spend(&entries, &nov());
    let month_day = ins::month_day_spend(&entries, &nov());
    assert_eq!(
        (weekday[0], weekday[6], weekday.iter().sum::<i64>()),
        (1500, 700, 2200)
    );
    assert_eq!((month_day[1], month_day[8], month_day[7]), (1000, 500, 700));
}

// --- merchants ----------------------------------------------------------------------

#[test]
fn merchants_count_visits_average_ticket_and_change_from_the_prior_period() {
    let entries = [
        spend_at(day(2026, 10, 5), "100.00", "Cafe"),
        spend_at(day(2026, 11, 1), "10.00", "Cafe"),
        spend_at(day(2026, 11, 2), "20.00", "cafe"),
        spend_at(day(2026, 11, 3), "300.00", "Store"),
    ];
    let stats = ins::merchant_stats(&entries, &nov(), ins::TOP_MERCHANTS);
    let (store, cafe) = (&stats[0], &stats[1]);
    assert_eq!((store.merchant.as_str(), store.count), ("Store", 1));
    assert_eq!(
        (cafe.count, cafe.spend.cents(), cafe.average().cents()),
        (2, 3000, 1500)
    );
    near(cafe.change().unwrap(), -0.7);
    assert_eq!(store.change(), None);
}

// --- projection ---------------------------------------------------------------------

#[test]
fn projection_adds_upcoming_recurring_and_the_recent_daily_rate() {
    let netflix: Vec<_> = (7..=10)
        .map(|m| spend_at(day(2026, m, 20), "10.00", "Netflix"))
        .collect();
    let recurring = ins::detect_recurring(&netflix, today());
    let entries: Vec<_> = (2..16)
        .map(|d| spend_at(day(2026, 11, d), "10.00", &format!("S{d}")))
        .collect();

    let p = ins::project(
        &entries,
        &nov(),
        today(),
        &recurring,
        Some(Money::usd(90000)),
    )
    .unwrap();

    assert_eq!(p.spent.cents(), 14000);
    assert_eq!(p.upcoming.cents(), 1000);
    assert_eq!(p.daily_rate.cents(), 1000);
    assert_eq!(p.days_left, 15);
    assert_eq!(p.total().cents(), 14000 + 1000 + 1000 * 15);
    assert_eq!(p.budget, Some(Money::usd(90000)));
}

#[test]
fn projection_is_none_when_today_is_outside_the_period() {
    assert_eq!(ins::project(&[], &nov(), day(2026, 12, 2), &[], None), None);
}

// --- year over year -----------------------------------------------------------------

#[test]
fn year_over_year_compares_the_period_and_the_year_to_date() {
    let entries = [
        spend(day(2025, 1, 10), "50.00"),
        spend(day(2025, 11, 10), "100.00"),
        spend(day(2025, 12, 1), "999.00"),
        spend(day(2026, 1, 10), "60.00"),
        spend(day(2026, 11, 10), "150.00"),
    ];
    let y = ins::year_over_year(&entries, &nov(), today()).unwrap();
    assert_eq!((y.current.cents(), y.previous.cents()), (15000, 10000));
    assert_eq!(y.label, "2025-11");
    assert_eq!(
        (y.ytd_current.cents(), y.ytd_previous.cents()),
        (21000, 15000)
    );
    near(
        ins::YearOverYear::change(y.current, y.previous).unwrap(),
        0.5,
    );
}

#[test]
fn year_over_year_needs_data_from_the_year_before() {
    assert_eq!(
        ins::year_over_year(&[spend(day(2026, 6, 1), "5.00")], &nov(), today()),
        None
    );
    assert_eq!(ins::year_over_year(&[], &nov(), today()), None);
}

// --- build_insights -----------------------------------------------------------------

#[test]
fn build_insights_summarizes_the_period() {
    let entries = [
        income(day(2026, 11, 1), "1000.00"),
        spend(day(2026, 11, 2), "250.00"),
    ];
    let view = ins::build_insights(&entries, &[status("dining", 10000, 4000)], &nov(), today());
    assert_eq!(view.spent.cents(), 25000);
    assert_eq!(view.income.cents(), 100_000);
    near(view.savings_rate.unwrap(), 0.75);
    assert_eq!(view.budget_remaining, Some(Money::usd(6000)));
    assert_eq!(view.months.len(), ins::TREND_MONTHS);
    assert_eq!(view.months.last().unwrap().month.label(), "2026-11");
    assert!(view.projection.is_some());
}

#[test]
fn a_past_period_anchors_trends_on_its_own_month_and_has_no_projection() {
    let october = Period::containing(PeriodKind::Month, day(2026, 10, 1), Weekday::Monday);
    let view = ins::build_insights(&[], &[], &october, today());
    assert_eq!(view.months.last().unwrap().month.label(), "2026-10");
    assert!(view.projection.is_none());
    assert_eq!(view.budget_remaining, None);
}

#[test]
fn history_reaches_two_years_back() {
    assert_eq!(ins::history_start(&nov(), today()), day(2024, 11, 1));
}

// --- net worth ----------------------------------------------------------------------

fn snap(
    account: &str,
    d: i8,
    current: Option<i64>,
    available: Option<i64>,
    hour: i64,
    currency: &str,
) -> BalanceSnapshot {
    let cur = Currency::new(currency).unwrap();
    BalanceSnapshot {
        account_id: account.to_owned(),
        taken_at: format!("2026-11-{d:02}T00:00:00Z")
            .parse::<Timestamp>()
            .unwrap()
            + jiff::SignedDuration::from_hours(hour),
        current: current.map(|c| Money::new(c, cur)),
        available: available.map(|c| Money::new(c, cur)),
        limit: None,
    }
}
fn s(account: &str, d: i8, current: Option<i64>) -> BalanceSnapshot {
    snap(account, d, current, None, 12, "USD")
}

#[test]
fn net_worth_is_assets_minus_what_is_owed_on_credit_and_loans() {
    let bank = s("a", 1, Some(100_000));
    let broker = s("b", 1, Some(50_000));
    let card = snap("c", 1, Some(20_000), Some(480_000), 12, "USD");
    let loan = s("d", 1, Some(300_000));
    let worth = ins::net_worth([
        ("depository", &bank),
        ("investment", &broker),
        ("credit", &card),
        ("loan", &loan),
    ]);
    assert_eq!(
        (worth.assets, worth.liabilities, worth.net()),
        (
            Money::usd(150_000),
            Money::usd(320_000),
            Money::usd(-170_000)
        )
    );
}

#[test]
fn an_asset_without_a_current_balance_uses_available() {
    let x = snap("a", 1, None, Some(7000), 12, "USD");
    assert_eq!(ins::worth("depository", &x), Some(Money::usd(7000)));
    assert_eq!(ins::worth("credit", &x), None);
}

#[test]
fn other_currencies_and_empty_snapshots_are_left_out() {
    let eur = snap("a", 1, Some(500), None, 12, "EUR");
    let none = s("b", 1, None);
    let w = ins::net_worth([("depository", &eur), ("depository", &none)]);
    assert_eq!(w.net(), Money::usd(0));
}

#[test]
fn liabilities_count_negative_per_account() {
    assert_eq!(
        ins::worth("credit", &s("c", 1, Some(20_000))),
        Some(Money::usd(-20_000))
    );
}

fn accounts() -> Vec<Account> {
    let mut credit = account("c", "item-1");
    credit.kind = "credit".to_owned();
    vec![account("a", "item-1"), credit]
}

#[test]
fn the_series_carries_each_account_forward_to_days_it_was_not_read() {
    let history = [
        s("a", 1, Some(100_000)),
        s("c", 1, Some(30_000)),
        s("a", 3, Some(120_000)),
    ];
    let series = ins::net_worth_series(&accounts(), &history);
    let points: Vec<_> = series
        .iter()
        .map(|p| (p.day.day(), p.worth.net().cents()))
        .collect();
    assert_eq!(points, [(1, 70_000), (3, 90_000)]);
}

#[test]
fn the_last_snapshot_of_a_day_wins() {
    let history = [
        snap("a", 1, Some(100), None, 8, "USD"),
        snap("a", 1, Some(300), None, 20, "USD"),
        snap("a", 1, Some(200), None, 9, "USD"),
    ];
    let series = ins::net_worth_series(&accounts(), &history);
    assert_eq!(series.len(), 1);
    assert_eq!(series[0].worth.assets, Money::usd(300));
}

#[test]
fn the_series_ignores_accounts_that_are_not_listed() {
    let history = [s("gone", 1, Some(999_999)), s("a", 1, Some(100))];
    let series = ins::net_worth_series(&accounts(), &history);
    assert_eq!(series[0].worth.net(), Money::usd(100));
}

#[test]
fn no_history_has_no_points() {
    assert!(ins::net_worth_series(&accounts(), &[]).is_empty());
}
