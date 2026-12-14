//! Money: parsing user text, Plaid amounts, arithmetic, and formatting.

use goldman::domain::{Currency, Money};

fn usd(cents: i64) -> Money {
    Money::usd(cents)
}

fn eur(cents: i64) -> Money {
    Money::new(cents, Currency::new("EUR").unwrap())
}

#[test]
fn currency_must_be_three_capital_letters() {
    for bad in ["usd", "US", "DOLLARS", ""] {
        assert!(Currency::new(bad).is_err(), "{bad:?} was accepted");
    }
    assert_eq!(Currency::new("CAD").unwrap().as_str(), "CAD");
}

#[test]
fn same_cents_in_different_currencies_are_not_equal() {
    assert_ne!(usd(100), eur(100));
}

#[test]
fn valid_text_parses_to_exact_cents() {
    let cases = [
        ("12.34", 1234),
        ("-0.01", -1),
        ("1,234.56", 123_456),
        ("$5", 500),
        ("-$3.00", -300),
        ("$-3.00", -300),
        ("0", 0),
        ("7.5", 750),
        (".99", 99),
        ("  42.00 ", 4200),
        ("1,000,000", 100_000_000),
        ("+2.50", 250),
    ];
    for (text, cents) in cases {
        assert_eq!(Money::parse(text).unwrap(), usd(cents), "parsing {text:?}");
    }
}

#[test]
fn invalid_text_is_refused_naming_it() {
    for text in [
        "1.234", "abc", "", "$", "1,23.00", "12,34", "1.2.3", "--1", "1e3", "NaN", "5$", "+-1",
        "-$-1", "1,234,56",
    ] {
        let err = Money::parse(text).unwrap_err();
        assert_eq!(err.to_string(), format!("Not an amount of money: '{text}'"));
    }
}

#[test]
fn parse_in_keeps_the_currency() {
    let eur_code = Currency::new("EUR").unwrap();
    assert_eq!(Money::parse_in("1.00", eur_code).unwrap(), eur(100));
}

#[test]
fn plaid_amounts_flip_sign_so_positive_means_money_in() {
    let cases = [
        ("12.34", -1234),
        ("-500.0", 50_000),
        ("0.1", -10),
        ("1234567.89", -123_456_789),
        ("19.95", -1995),
        ("0", 0),
        ("25", -2500),
    ];
    for (amount, cents) in cases {
        assert_eq!(
            Money::from_plaid(amount, Currency::USD).unwrap(),
            usd(cents),
            "{amount}"
        );
    }
}

#[test]
fn plaid_amounts_with_more_than_two_places_round_half_even() {
    assert_eq!(Money::from_plaid("0.125", Currency::USD).unwrap(), usd(-12));
    assert_eq!(Money::from_plaid("0.135", Currency::USD).unwrap(), usd(-14));
    assert_eq!(Money::from_plaid("-0.125", Currency::USD).unwrap(), usd(12));
    assert_eq!(
        Money::from_plaid("0.1251", Currency::USD).unwrap(),
        usd(-13)
    );
}

#[test]
fn garbage_plaid_amounts_are_refused() {
    for amount in ["NaN", "inf", "abc", "", "1.2.3", "--1"] {
        assert!(
            Money::from_plaid(amount, Currency::USD).is_err(),
            "{amount}"
        );
    }
}

#[test]
fn arithmetic_works_on_cents() {
    assert_eq!(usd(150) + usd(-25), usd(125));
    assert_eq!(usd(150) - usd(200), usd(-50));
    assert_eq!(-usd(300), usd(-300));
    assert_eq!(usd(-300).abs(), usd(300));
}

#[test]
#[should_panic(expected = "Cannot combine USD with EUR")]
fn adding_different_currencies_panics() {
    let _ = usd(1) + eur(1);
}

#[test]
fn amounts_order_by_cents() {
    assert!(usd(-5) < usd(0) && usd(0) < usd(5));
    assert!(usd(5) <= usd(5) && usd(5) >= usd(5));
    assert!(usd(6) > usd(5));
}

#[test]
fn different_currencies_do_not_compare() {
    assert_eq!(usd(1).partial_cmp(&eur(2)), None);
}

#[test]
fn sum_adds_up_and_an_empty_sum_is_zero() {
    assert_eq!(
        Money::sum([usd(100), usd(250), usd(-50)], Currency::USD),
        usd(300)
    );
    let eur_code = Currency::new("EUR").unwrap();
    assert_eq!(Money::sum([], eur_code), eur(0));
}

#[test]
fn formats_with_symbol_and_separators() {
    let cases = [
        (usd(123_456), "$1,234.56"),
        (usd(-300), "-$3.00"),
        (usd(0), "$0.00"),
        (usd(5), "$0.05"),
        (usd(-1), "-$0.01"),
        (usd(123_456_789_012), "$1,234,567,890.12"),
        (eur(150), "EUR 1.50"),
        (eur(-150), "-EUR 1.50"),
    ];
    for (money, text) in cases {
        assert_eq!(money.to_string(), text);
    }
}

#[test]
fn formatted_amounts_parse_back() {
    assert_eq!(
        Money::parse(&usd(-123_456).to_string()).unwrap(),
        usd(-123_456)
    );
}

#[test]
fn decimal_text_is_plain_and_signed() {
    assert_eq!(usd(-1234).decimal(), "-12.34");
    assert_eq!(usd(25_000).decimal(), "250.00");
    assert_eq!(usd(-5).decimal(), "-0.05");
}
