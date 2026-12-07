//! The external services goldman talks to, each behind a trait the tests fake:
//! Plaid ([`plaid`]), the token store ([`tokens`]), and gpg ([`gpg`]).

pub mod gpg;
pub mod plaid;
pub mod tokens;
