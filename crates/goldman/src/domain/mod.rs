//! The core: money, calendar periods, time, the records goldman stores, and the rules
//! that act on them. The operations here reach storage only through
//! [`crate::storage::Tx`], never a database directly.

pub mod budgets;
pub mod categories;
pub mod classify;
mod clock;
mod model;
mod money;
mod period;

pub use clock::{Clock, FixedClock, SystemClock};
pub use model::*;
pub use money::{Currency, Money};
pub use period::{EmptyPeriod, Period, PeriodKind, UnknownPeriodKind};
