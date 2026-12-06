//! Wire types shared between Concourse and inboard-relay.
//!
//! Concourse sends a [`job::Job`] down the relay's event stream; the relay
//! answers with a [`job::Result`]. A relay announces what it can do with a
//! [`register::Registration`]. A fetch's body travels apart from its result,
//! and [`fetch`] describes what the result says about it.

pub mod fetch;
pub mod host;
pub mod job;
pub mod register;

pub use url::Url;
