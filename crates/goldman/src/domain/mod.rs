//! The core: money, calendar periods, time, the records goldman stores, and the rules
//! that act on them. The operations here reach storage only through
//! [`crate::storage::Tx`], never a database directly.

pub mod alerts;
pub mod budgets;
pub mod categories;
pub mod classify;
mod clock;
pub mod insights;
mod matching;
mod model;
mod money;
pub mod notify;
pub mod orders;
pub mod paydays;
mod period;
pub mod plan;
mod pyjson;
pub mod reconcile;
pub mod recurring;
pub mod refunds;
pub mod reports;
pub mod webhooks;

pub use clock::{Clock, FixedClock, SystemClock};
pub use model::*;
pub use money::{Currency, Money};
pub use period::{EmptyPeriod, Period, PeriodKind, UnknownPeriodKind};
pub use pyjson::{python_json, python_json_indented};
