//! Repeating charges and deposits from the streams Plaid detects.

mod support;

use goldman::domain::recurring::{
    Frequency, RecurringStream, StreamStatus, is_current, monthly_amount, monthly_total, select,
};
use goldman::domain::{Currency, Money};
use support::*;

fn eur() -> Currency {
    Currency::new("EUR").unwrap()
}

fn stream(name: &str, amount: &str, frequency: Frequency) -> RecurringStream {
    let amount = -Money::parse(amount).unwrap();
    RecurringStream {
        stream_id: format!("s-{name}"),
        account_id: "acct-1".to_owned(),
        description: name.to_uppercase(),
        merchant_name: Some(name.to_owned()),
        frequency,
        average_amount: amount,
        last_amount: amount,
        first_date: day(2026, 1, 5),
        last_date: day(2026, 11, 5),
        predicted_next_date: Some(day(2026, 12, 5)),
        is_active: true,
        status: StreamStatus::Mature,
        inflow: false,
    }
}

fn monthly(name: &str, amount: &str) -> RecurringStream {
    stream(name, amount, Frequency::Monthly)
}

fn names(streams: &[&RecurringStream]) -> Vec<String> {
    streams.iter().map(|s| s.name().to_owned()).collect()
}

#[test]
fn each_frequency_becomes_a_monthly_average_rounded_half_even() {
    let cases = [
        (Frequency::Monthly, "15.49", -1549),
        (Frequency::Annually, "1200.00", -10000),
        (Frequency::Weekly, "10.00", -4333),
        (Frequency::Biweekly, "100.00", -21667),
        (Frequency::SemiMonthly, "50.00", -10000),
        // Halves round to even: 1.5 → 2, 0.5 → 0, 2.5 → 2 cents.
        (Frequency::Annually, "0.18", -2),
        (Frequency::Annually, "0.06", -0),
        (Frequency::Annually, "0.30", -2),
    ];
    for (frequency, amount, cents) in cases {
        let got = monthly_amount(&stream("x", amount, frequency));
        assert_eq!(got, Some(Money::usd(cents)), "{frequency:?} {amount}");
    }
}

#[test]
fn unknown_frequency_has_no_monthly_amount() {
    assert_eq!(
        monthly_amount(&stream("x", "9.99", Frequency::Unknown)),
        None
    );
}

#[test]
fn monthly_amount_keeps_the_currency() {
    let mut s = monthly("x", "1");
    s.average_amount = Money::new(-1000, eur());
    assert_eq!(monthly_amount(&s), Some(Money::new(-1000, eur())));
}

#[test]
fn plaid_names_parse_and_anything_else_is_unknown() {
    assert_eq!(
        "SEMI_MONTHLY".parse::<Frequency>(),
        Ok(Frequency::SemiMonthly)
    );
    assert_eq!("FORTNIGHTLY".parse::<Frequency>(), Ok(Frequency::Unknown));
    assert_eq!(Frequency::Biweekly.as_str(), "BIWEEKLY");
    assert_eq!(
        "EARLY_DETECTION".parse::<StreamStatus>(),
        Ok(StreamStatus::EarlyDetection)
    );
    assert_eq!("NEW".parse::<StreamStatus>(), Ok(StreamStatus::Unknown));
}

#[test]
fn name_is_the_merchant_else_the_description() {
    let mut s = monthly("Netflix", "1");
    assert_eq!(s.name(), "Netflix");
    s.merchant_name = None;
    assert_eq!(s.name(), "NETFLIX");
    s.merchant_name = Some(String::new());
    assert_eq!(s.name(), "NETFLIX");
}

#[test]
fn current_means_active_and_not_tombstoned() {
    let s = monthly("x", "1");
    assert!(is_current(&s));
    assert!(!is_current(&RecurringStream {
        is_active: false,
        ..s.clone()
    }));
    assert!(!is_current(&RecurringStream {
        status: StreamStatus::Tombstoned,
        ..s.clone()
    }));
    assert!(is_current(&RecurringStream {
        status: StreamStatus::EarlyDetection,
        ..s
    }));
}

#[test]
fn select_orders_by_monthly_cost_largest_first() {
    let streams = [
        monthly("Netflix", "15.49"),
        stream("Allstate", "1200.00", Frequency::Annually),
        stream("Coffee", "10.00", Frequency::Weekly),
    ];
    assert_eq!(
        names(&select(&streams, false, false)),
        ["Allstate", "Coffee", "Netflix"]
    );
}

#[test]
fn select_puts_unknown_frequencies_last_and_breaks_ties_by_name() {
    let streams = [
        stream("Z", "999.00", Frequency::Unknown),
        monthly("beta", "5.00"),
        monthly("Alpha", "5.00"),
    ];
    assert_eq!(
        names(&select(&streams, false, false)),
        ["Alpha", "beta", "Z"]
    );
}

#[test]
fn select_takes_outflows_or_inflows() {
    let pay = RecurringStream {
        inflow: true,
        ..monthly("Payroll", "2400")
    };
    let streams = [monthly("Netflix", "15.49"), pay];
    assert_eq!(names(&select(&streams, false, false)), ["Netflix"]);
    assert_eq!(names(&select(&streams, true, false)), ["Payroll"]);
}

#[test]
fn select_hides_ended_streams_unless_asked() {
    let ended = [RecurringStream {
        status: StreamStatus::Tombstoned,
        is_active: false,
        ..monthly("Gym", "40")
    }];
    assert!(select(&ended, false, false).is_empty());
    assert_eq!(names(&select(&ended, false, true)), ["Gym"]);
}

#[test]
fn monthly_total_sums_known_frequencies_in_one_currency() {
    let mut euro = monthly("C", "1");
    euro.average_amount = Money::new(-5000, eur());
    let streams = [
        monthly("A", "10.00"),
        stream("B", "1200.00", Frequency::Annually),
        stream("D", "99.00", Frequency::Unknown),
        euro,
    ];
    assert_eq!(monthly_total(&streams, Currency::USD), Money::usd(-11000));
    assert_eq!(monthly_total(&[], Currency::USD), Money::usd(0));
}
