//! pitwall-hold: the process that holds a terminal's or a chat's child for Pitwall, so that the
//! child outlives an update, a quit that keeps it, a crash and a switch between builds. The
//! contract between it and Pitwall is `CONTRACT.md`.

pub mod auth;
pub mod child;
pub mod client;
pub mod diag;
pub mod launch;
pub mod ledger;
pub mod link;
#[cfg(windows)]
pub mod link_win;
pub mod meta;
pub mod proto;
pub mod screen;
pub mod server;
pub mod status;
pub mod wire;
