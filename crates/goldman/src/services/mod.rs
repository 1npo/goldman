//! The external services goldman talks to, each behind a trait the tests fake:
//! Plaid ([`plaid`]), the token store ([`tokens`]), gpg ([`gpg`]), and the Jev
//! classifier ([`jev`]).

pub mod gpg;
pub mod jev;
pub mod plaid;
pub mod tokens;
