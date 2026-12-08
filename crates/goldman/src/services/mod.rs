//! The external services goldman talks to, each behind a trait the tests fake or a
//! server the tests stand in for:
//! Plaid ([`plaid`]), the token store ([`tokens`]), gpg ([`gpg`]), the Jev
//! classifier ([`jev`]), email ([`email`]), the Amazon
//! order export ([`amazon`]), and the webhook queue ([`pubsub`]).

pub mod amazon;
pub mod email;
pub mod gpg;
pub mod jev;
pub mod plaid;
pub mod pubsub;
pub mod tokens;
