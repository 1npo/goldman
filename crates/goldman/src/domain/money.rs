//! Exact amounts of money as signed integer cents.
//!
//! Sign convention: positive is money in (a deposit, a refund), negative is money out
//! (a purchase). Plaid uses the opposite sign; [`Money::from_plaid`] is the only place
//! that flips it.

use std::cmp::Ordering;
use std::fmt;
use std::ops::{Add, Neg, Sub};

use crate::error::{Error, Result, quote};

/// A 3-letter ISO 4217 currency code.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Currency([u8; 3]);

impl Currency {
    pub const USD: Self = Self(*b"USD");

    /// Refuses anything but three ASCII capital letters.
    pub fn new(code: &str) -> Result<Self> {
        match code.as_bytes() {
            &[a, b, c] if [a, b, c].iter().all(u8::is_ascii_uppercase) => Ok(Self([a, b, c])),
            _ => Err(Error::InvalidAmount(format!(
                "Currency must be a 3-letter ISO code, got {}",
                quote(code)
            ))),
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).expect("currency codes are ASCII")
    }
}

impl fmt::Debug for Currency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Display for Currency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An amount in one currency. Arithmetic across currencies is a bug and panics:
/// callers check the currency first where amounts can differ.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Money {
    cents: i64,
    currency: Currency,
}

impl Money {
    #[must_use]
    pub const fn new(cents: i64, currency: Currency) -> Self {
        Self { cents, currency }
    }

    #[must_use]
    pub const fn usd(cents: i64) -> Self {
        Self::new(cents, Currency::USD)
    }

    #[must_use]
    pub const fn zero(currency: Currency) -> Self {
        Self::new(0, currency)
    }

    #[must_use]
    pub const fn cents(&self) -> i64 {
        self.cents
    }

    #[must_use]
    pub const fn currency(&self) -> Currency {
        self.currency
    }

    #[must_use]
    pub const fn abs(self) -> Self {
        Self::new(self.cents.abs(), self.currency)
    }

    /// Parses user-typed US dollars such as `1,234.56`, `$5`, or `-0.01`.
    pub fn parse(text: &str) -> Result<Self> {
        Self::parse_in(text, Currency::USD)
    }

    /// Parses user-typed text: an optional sign, an optional `$` (a `-` may also
    /// follow it), digits with optional comma thousands separators, and at most two
    /// decimal places.
    pub fn parse_in(text: &str, currency: Currency) -> Result<Self> {
        let invalid = || Error::InvalidAmount(format!("Not an amount of money: {}", quote(text)));
        let mut rest = text.trim();
        let mut negative = false;
        let mut signed = false;
        if let Some(r) = rest.strip_prefix(['-', '+']) {
            negative = rest.starts_with('-');
            signed = true;
            rest = r;
        }
        rest = rest.strip_prefix('$').unwrap_or(rest);
        if let Some(r) = rest.strip_prefix('-') {
            if signed {
                return Err(invalid());
            }
            negative = true;
            rest = r;
        }
        let (whole, fraction) = match rest.split_once('.') {
            Some((w, f)) => (w, Some(f)),
            None => (rest, None),
        };
        let whole_ok = if whole.contains(',') {
            let mut groups = whole.split(',');
            let first = groups.next().unwrap_or_default();
            (1..=3).contains(&first.len())
                && is_digits(first)
                && groups.all(|g| g.len() == 3 && is_digits(g))
        } else {
            whole.is_empty() || is_digits(whole)
        };
        let fraction_ok = fraction.is_none_or(|f| (1..=2).contains(&f.len()) && is_digits(f));
        if !whole_ok || !fraction_ok || (whole.is_empty() && fraction.is_none()) {
            return Err(invalid());
        }
        let whole: i64 = if whole.is_empty() {
            0
        } else {
            whole.replace(',', "").parse().map_err(|_| invalid())?
        };
        let fraction: i64 = match fraction {
            Some(f) if f.len() == 1 => f.parse::<i64>().map_err(|_| invalid())? * 10,
            Some(f) => f.parse().map_err(|_| invalid())?,
            None => 0,
        };
        let cents = whole
            .checked_mul(100)
            .and_then(|c| c.checked_add(fraction))
            .ok_or_else(invalid)?;
        Ok(Self::new(if negative { -cents } else { cents }, currency))
    }

    /// Converts a Plaid `amount` (positive is money out), as the decimal text of the
    /// JSON number, to goldman's sign. More than two decimal places round half to even.
    pub fn from_plaid(amount: &str, currency: Currency) -> Result<Self> {
        let invalid = || Error::InvalidAmount(format!("Not a Plaid amount: {}", quote(amount)));
        let (negative, digits) = match amount.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, amount),
        };
        let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
        if whole.is_empty() || !is_digits(whole) || !(fraction.is_empty() || is_digits(fraction)) {
            return Err(invalid());
        }
        let whole: i64 = whole.parse().map_err(|_| invalid())?;
        let padded = format!("{fraction:0<2}");
        let (kept, dropped) = padded.split_at(2);
        let mut cents = whole
            .checked_mul(100)
            .and_then(|c| c.checked_add(kept.parse::<i64>().ok()?))
            .ok_or_else(invalid)?;
        let dropped = dropped.trim_end_matches('0');
        let round_up = match dropped.as_bytes().first() {
            Some(b'5') if dropped.len() == 1 => !cents.unsigned_abs().is_multiple_of(2),
            Some(d) => *d >= b'5',
            None => false,
        };
        if round_up {
            cents += 1;
        }
        // Plaid's sign is the opposite of goldman's.
        Ok(Self::new(if negative { cents } else { -cents }, currency))
    }

    /// Adds up `amounts`; an empty sum is zero in `currency`.
    pub fn sum(amounts: impl IntoIterator<Item = Self>, currency: Currency) -> Self {
        amounts.into_iter().fold(Self::zero(currency), Add::add)
    }

    /// The amount as plain signed decimal text, such as `-12.34`: no symbol, no
    /// separators.
    #[must_use]
    pub fn decimal(&self) -> String {
        let sign = if self.cents < 0 { "-" } else { "" };
        let abs = self.cents.unsigned_abs();
        format!("{sign}{}.{:02}", abs / 100, abs % 100)
    }

    fn check(self, other: Self) {
        assert!(
            self.currency == other.currency,
            "Cannot combine {} with {}",
            self.currency,
            other.currency
        );
    }
}

fn is_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// For people: `$1,234.56`, `-$3.00`, `EUR 1.50`.
impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.cents < 0 { "-" } else { "" };
        let abs = self.cents.unsigned_abs();
        let whole = (abs / 100).to_string();
        let mut grouped = String::with_capacity(whole.len() + whole.len() / 3);
        for (i, c) in whole.chars().enumerate() {
            if i > 0 && (whole.len() - i).is_multiple_of(3) {
                grouped.push(',');
            }
            grouped.push(c);
        }
        if self.currency == Currency::USD {
            write!(f, "{sign}${grouped}.{:02}", abs % 100)
        } else {
            write!(f, "{sign}{} {grouped}.{:02}", self.currency, abs % 100)
        }
    }
}

impl Add for Money {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        self.check(other);
        Self::new(self.cents + other.cents, self.currency)
    }
}

impl Sub for Money {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        self.check(other);
        Self::new(self.cents - other.cents, self.currency)
    }
}

impl Neg for Money {
    type Output = Self;
    fn neg(self) -> Self {
        Self::new(-self.cents, self.currency)
    }
}

/// Amounts in different currencies have no order, so `Money` is not `Ord`: sort by
/// [`Money::cents`] within one currency.
impl PartialOrd for Money {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        (self.currency == other.currency).then(|| self.cents.cmp(&other.cents))
    }
}

/// `{"amount": "-12.34", "currency": "USD"}`: exact decimal text, never a float.
impl serde::Serialize for Money {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct as _;
        let mut out = s.serialize_struct("Money", 2)?;
        out.serialize_field("amount", &self.decimal())?;
        out.serialize_field("currency", self.currency.as_str())?;
        out.end()
    }
}

impl<'de> serde::Deserialize<'de> for Money {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        struct Wire {
            amount: String,
            currency: String,
        }
        let wire = Wire::deserialize(d)?;
        let currency = Currency::new(&wire.currency).map_err(serde::de::Error::custom)?;
        Self::parse_in(&wire.amount, currency).map_err(serde::de::Error::custom)
    }
}
