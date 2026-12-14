//! Calendar periods and the clock.

use goldman::domain::{Clock, FixedClock, Period, PeriodKind, SystemClock};
use jiff::Timestamp;
use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;

const MONDAY: Weekday = Weekday::Monday;
const SUNDAY: Weekday = Weekday::Sunday;

fn d(text: &str) -> Date {
    text.parse().unwrap()
}

fn kind(name: &str) -> PeriodKind {
    name.parse().unwrap()
}

fn period(k: &str, start: &str, end: &str) -> Period {
    Period::new(kind(k), d(start), d(end)).unwrap()
}

#[test]
fn a_period_must_end_after_it_starts() {
    assert!(Period::new(PeriodKind::Day, d("2026-01-02"), d("2026-01-02")).is_err());
}

#[test]
fn kinds_parse_and_print_as_lowercase_names() {
    for name in ["day", "week", "month", "quarter", "year"] {
        assert_eq!(kind(name).to_string(), name);
    }
    assert!("fortnight".parse::<PeriodKind>().is_err());
}

#[test]
fn containing_gives_the_half_open_period_around_a_day() {
    let cases = [
        ("day", "2026-11-21", MONDAY, "2026-11-21", "2026-11-22"),
        ("day", "2026-12-31", MONDAY, "2026-12-31", "2027-01-01"),
        ("day", "2028-02-29", MONDAY, "2028-02-29", "2028-03-01"),
        ("week", "2026-11-21", MONDAY, "2026-11-16", "2026-11-23"),
        ("week", "2026-11-16", MONDAY, "2026-11-16", "2026-11-23"),
        ("week", "2026-11-22", MONDAY, "2026-11-16", "2026-11-23"),
        ("week", "2026-11-21", SUNDAY, "2026-11-15", "2026-11-22"),
        ("week", "2026-11-22", SUNDAY, "2026-11-22", "2026-11-29"),
        ("week", "2026-12-02", MONDAY, "2026-11-30", "2026-12-07"),
        ("week", "2027-01-01", MONDAY, "2026-12-28", "2027-01-04"),
        ("week", "2027-01-03", MONDAY, "2026-12-28", "2027-01-04"),
        ("week", "2027-01-03", SUNDAY, "2027-01-03", "2027-01-10"),
        ("week", "2027-01-02", SUNDAY, "2026-12-27", "2027-01-03"),
        ("week", "2028-03-01", MONDAY, "2028-02-28", "2028-03-06"),
        ("month", "2026-11-21", MONDAY, "2026-11-01", "2026-12-01"),
        ("month", "2026-12-31", MONDAY, "2026-12-01", "2027-01-01"),
        ("month", "2028-02-29", MONDAY, "2028-02-01", "2028-03-01"),
        ("month", "2027-02-28", MONDAY, "2027-02-01", "2027-03-01"),
        ("quarter", "2026-03-31", MONDAY, "2026-01-01", "2026-04-01"),
        ("quarter", "2026-04-01", MONDAY, "2026-04-01", "2026-07-01"),
        ("quarter", "2026-09-30", MONDAY, "2026-07-01", "2026-10-01"),
        ("quarter", "2026-12-31", MONDAY, "2026-10-01", "2027-01-01"),
        ("quarter", "2027-01-01", MONDAY, "2027-01-01", "2027-04-01"),
        ("year", "2026-11-21", MONDAY, "2026-01-01", "2027-01-01"),
        ("year", "2028-02-29", MONDAY, "2028-01-01", "2029-01-01"),
    ];
    for (k, day, week_start, start, end) in cases {
        let p = Period::containing(kind(k), d(day), week_start);
        assert_eq!(
            (p.start(), p.end()),
            (d(start), d(end)),
            "{k} {day} {week_start:?}"
        );
        assert_eq!(p.kind(), kind(k));
    }
}

#[test]
fn previous_gives_the_period_just_before() {
    let cases = [
        (
            ("day", "2027-01-01", "2027-01-02"),
            ("day", "2026-12-31", "2027-01-01"),
        ),
        (
            ("day", "2028-03-01", "2028-03-02"),
            ("day", "2028-02-29", "2028-03-01"),
        ),
        (
            ("week", "2027-01-04", "2027-01-11"),
            ("week", "2026-12-28", "2027-01-04"),
        ),
        (
            ("week", "2027-01-03", "2027-01-10"),
            ("week", "2026-12-27", "2027-01-03"),
        ),
        (
            ("month", "2027-01-01", "2027-02-01"),
            ("month", "2026-12-01", "2027-01-01"),
        ),
        (
            ("month", "2028-03-01", "2028-04-01"),
            ("month", "2028-02-01", "2028-03-01"),
        ),
        (
            ("quarter", "2027-01-01", "2027-04-01"),
            ("quarter", "2026-10-01", "2027-01-01"),
        ),
        (
            ("quarter", "2026-04-01", "2026-07-01"),
            ("quarter", "2026-01-01", "2026-04-01"),
        ),
        (
            ("year", "2027-01-01", "2028-01-01"),
            ("year", "2026-01-01", "2027-01-01"),
        ),
    ];
    for ((k, s, e), (pk, ps, pe)) in cases {
        assert_eq!(period(k, s, e).previous(), period(pk, ps, pe), "{k} {s}");
    }
}

#[test]
fn next_gives_the_period_just_after() {
    let cases = [
        (
            ("day", "2028-02-28", "2028-02-29"),
            ("day", "2028-02-29", "2028-03-01"),
        ),
        (
            ("week", "2026-12-28", "2027-01-04"),
            ("week", "2027-01-04", "2027-01-11"),
        ),
        (
            ("week", "2026-12-27", "2027-01-03"),
            ("week", "2027-01-03", "2027-01-10"),
        ),
        (
            ("month", "2026-12-01", "2027-01-01"),
            ("month", "2027-01-01", "2027-02-01"),
        ),
        (
            ("month", "2028-01-01", "2028-02-01"),
            ("month", "2028-02-01", "2028-03-01"),
        ),
        (
            ("quarter", "2026-10-01", "2027-01-01"),
            ("quarter", "2027-01-01", "2027-04-01"),
        ),
        (
            ("year", "2026-01-01", "2027-01-01"),
            ("year", "2027-01-01", "2028-01-01"),
        ),
    ];
    for ((k, s, e), (nk, ns, ne)) in cases {
        assert_eq!(period(k, s, e).next(), period(nk, ns, ne), "{k} {s}");
    }
}

#[test]
fn next_then_previous_is_identity() {
    let start = period("week", "2026-12-27", "2027-01-03");
    assert_eq!(start.next().previous(), start);
}

#[test]
fn contains_includes_the_start_and_excludes_the_end() {
    let p = period("month", "2026-11-01", "2026-12-01");
    assert!(p.contains(d("2026-11-01")));
    assert!(p.contains(d("2026-11-30")));
    assert!(!p.contains(d("2026-12-01")));
    assert!(!p.contains(d("2026-10-31")));
}

#[test]
fn days_counts_the_days_in_a_period() {
    let cases = [
        (("day", "2026-11-21", "2026-11-22"), 1),
        (("week", "2026-11-16", "2026-11-23"), 7),
        (("month", "2028-02-01", "2028-03-01"), 29),
        (("month", "2027-02-01", "2027-03-01"), 28),
        (("quarter", "2026-01-01", "2026-04-01"), 90),
        (("year", "2028-01-01", "2029-01-01"), 366),
    ];
    for ((k, s, e), days) in cases {
        assert_eq!(period(k, s, e).days(), days, "{k} {s}");
    }
}

#[test]
fn labels_name_the_period() {
    let cases = [
        (("day", "2026-11-21", "2026-11-22"), "2026-11-21"),
        (("month", "2026-11-01", "2026-12-01"), "2026-11"),
        (("quarter", "2026-10-01", "2027-01-01"), "2026-Q4"),
        (("quarter", "2026-01-01", "2026-04-01"), "2026-Q1"),
        (("year", "2026-01-01", "2027-01-01"), "2026"),
        (("week", "2026-11-16", "2026-11-23"), "2026-W47"),
        (("week", "2025-12-29", "2026-01-05"), "2026-W01"),
        (("week", "2026-12-28", "2027-01-04"), "2026-W53"),
        (("week", "2027-01-04", "2027-01-11"), "2027-W01"),
        (("week", "2024-12-30", "2025-01-06"), "2025-W01"),
        // Sunday-start weeks take the ISO week of their Thursday.
        (("week", "2026-12-27", "2027-01-03"), "2026-W53"),
        (("week", "2027-01-03", "2027-01-10"), "2027-W01"),
        (("week", "2026-11-15", "2026-11-22"), "2026-W47"),
    ];
    for ((k, s, e), label) in cases {
        assert_eq!(period(k, s, e).label(), label, "{k} {s}");
    }
}

fn new_york() -> TimeZone {
    TimeZone::get("America/New_York").unwrap()
}

fn instant(text: &str) -> Timestamp {
    text.parse().unwrap()
}

#[test]
fn the_clock_reads_time_in_its_zone() {
    let clock = FixedClock::new(instant("2026-11-21T15:00:00Z"), new_york());

    let now = clock.now();

    assert_eq!(now.timestamp(), instant("2026-11-21T15:00:00Z"));
    assert_eq!(now.hour(), 10);
    assert_eq!(now.time_zone(), &new_york());
}

#[test]
fn today_follows_the_zone_not_utc() {
    let cases = [
        ("2026-11-21T03:30:00Z", "2026-11-20"),
        ("2026-11-21T05:00:00Z", "2026-11-21"),
        ("2026-11-22T04:59:59Z", "2026-11-21"),
    ];
    for (at, today) in cases {
        let clock = FixedClock::new(instant(at), new_york());
        assert_eq!(clock.today(), d(today), "{at}");
    }
}

#[test]
fn a_fixed_clock_advances_when_told() {
    let clock = FixedClock::new(instant("2026-11-21T23:30:00Z"), TimeZone::UTC);

    clock.advance(jiff::SignedDuration::from_hours(25));

    assert_eq!(clock.now().timestamp(), instant("2026-11-23T00:30:00Z"));
    assert_eq!(clock.today(), d("2026-11-23"));
}

#[test]
fn the_system_clock_is_in_its_zone() {
    let clock = SystemClock::new(new_york());

    assert_eq!(clock.now().time_zone(), &new_york());
}
