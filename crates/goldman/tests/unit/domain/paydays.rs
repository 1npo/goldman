//! Which days are paydays.

use crate::support::*;
use goldman::domain::paydays::{PayEvery, Paydays};
use jiff::civil::{Date, Weekday};

fn paydays(every: PayEvery, day: Date) -> Paydays {
    Paydays { every, day }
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
