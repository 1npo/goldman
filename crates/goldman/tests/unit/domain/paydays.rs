//! Which days are paydays.

use crate::support::*;
use goldman::domain::paydays::{PayEvery, Paydays};
use jiff::civil::{Date, Weekday};

fn paydays(every: PayEvery, day: Date) -> Paydays {
    Paydays {
        every,
        day,
        early_days: 2,
    }
}

#[test]
fn the_default_is_every_other_friday() {
    let next = Paydays::default().next(day(2026, 12, 26), 3);
    assert_eq!(next, [day(2027, 1, 1), day(2027, 1, 15), day(2027, 1, 29)]);
    assert!(next.iter().all(|d| d.weekday() == Weekday::Friday));
}

#[test]
fn paydays_repeat_before_the_day_they_are_counted_from() {
    let weekly = paydays(PayEvery::Week, day(2027, 1, 1));
    assert_eq!(weekly.on_or_after(day(2026, 11, 28)), day(2026, 12, 4));
    assert_eq!(weekly.on_or_after(day(2026, 12, 4)), day(2026, 12, 4));
    let biweekly = paydays(PayEvery::TwoWeeks, day(2027, 1, 1));
    assert_eq!(biweekly.on_or_after(day(2026, 11, 28)), day(2026, 12, 4));
    assert_eq!(biweekly.on_or_after(day(2026, 12, 5)), day(2026, 12, 18));
}

#[test]
fn a_monthly_payday_is_the_last_day_of_a_shorter_month() {
    let monthly = paydays(PayEvery::Month, day(2026, 1, 31));
    assert_eq!(
        monthly.next(day(2027, 1, 31), 3),
        [day(2027, 2, 28), day(2027, 3, 31), day(2027, 4, 30)]
    );
}

#[test]
fn the_next_paydays_come_after_today() {
    assert_eq!(
        Paydays::default().next(day(2027, 1, 1), 1),
        [day(2027, 1, 15)]
    );
}

#[test]
fn an_early_deposit_comes_at_most_two_weekdays_before_the_payday() {
    let from = |payday| Paydays::default().window(payday).from;
    assert_eq!(
        from(day(2027, 1, 1)),
        day(2026, 12, 30),
        "Friday: Wednesday"
    );
    assert_eq!(from(day(2026, 12, 1)), day(2026, 11, 27), "Tuesday: Friday");
    assert_eq!(
        from(day(2026, 11, 1)),
        day(2026, 10, 28),
        "Sunday, paid Friday: Wednesday"
    );
}

#[test]
fn without_early_deposits_only_a_weekend_payday_is_paid_before_its_day() {
    let paydays = Paydays {
        early_days: 0,
        ..Paydays::default()
    };
    assert_eq!(paydays.window(day(2027, 1, 1)).from, day(2027, 1, 1));
    assert_eq!(paydays.window(day(2026, 11, 1)).from, day(2026, 10, 30));
}

#[test]
fn a_setting_saved_before_early_deposits_could_be_changed_has_the_default() {
    let old: Paydays = serde_json::from_str(r#"{"every":"week","day":"2027-01-01"}"#).unwrap();
    assert_eq!(old.early_days, 2);
}
