//! Whether a message is from a person and to the user (`docs/MAIL.md` §4).

use std::sync::LazyLock;

use regex::Regex;

use super::{Header, Kind};

/// A sender's local part that no person reads: the whole of it, or its start before `-`, `.` or `+`.
static ROBOT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:no-?reply|do-?not-?reply|donotreply|notifications?|mailer-daemon|postmaster|bounces?|alerts?|news(?:letter)?|info)(?:[-.+].*)?$").unwrap()
});

/// A no-reply word as any part of it: `account-security-noreply`, `drive-shares-dm-noreply`.
static NO_REPLY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|[-._+])(?:no-?reply|do-?not-?reply|donotreply)(?:$|[-._+])").unwrap());

/// From no person: a no-reply sender, a list, bulk or an automatic message.
pub fn bulk(from: &str, list_id: bool, list_unsubscribe: bool, precedence: Option<&str>, auto_submitted: Option<&str>) -> bool {
    if list_id || list_unsubscribe {
        return true;
    }
    let local = from.trim().rsplit_once('@').map_or(from.trim(), |(local, _)| local).to_lowercase();
    if ROBOT.is_match(&local) || NO_REPLY.is_match(&local) {
        return true;
    }
    if precedence.is_some_and(|value| matches!(value.trim().to_ascii_lowercase().as_str(), "bulk" | "list" | "junk")) {
        return true;
    }
    // `Auto-Submitted: no` (or none) is a person's; anything else a machine's (RFC 3834).
    auto_submitted.is_some_and(|value| {
        let value = value.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        !value.is_empty() && value != "no"
    })
}

/// A machine's own sender, whose mail is a notice whatever list it comes through: GitHub's
/// `notifications@`, an alert, a bounce.
static MACHINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:notifications?|alerts?|mailer-daemon|postmaster|bounces?)(?:[-.+].*)?$").unwrap());

/// A person's, a list's or newsletter's, or a machine's notice: what is not `bulk` is a person's;
/// of the rest a machine's sender or an automatic message is a notice, a list or bulk mail news,
/// and a no-reply sender with no list a notice (a sign-in code, a receipt).
pub fn kind(from: &str, list_id: bool, list_unsubscribe: bool, precedence: Option<&str>, auto_submitted: Option<&str>) -> Kind {
    if !bulk(from, list_id, list_unsubscribe, precedence, auto_submitted) {
        return Kind::Person;
    }
    let local = from.trim().rsplit_once('@').map_or(from.trim(), |(local, _)| local).to_lowercase();
    let automatic = auto_submitted.is_some_and(|value| {
        let value = value.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        !value.is_empty() && value != "no"
    });
    if MACHINE.is_match(&local) || automatic {
        return Kind::Notice;
    }
    let listed = precedence.is_some_and(|value| matches!(value.trim().to_ascii_lowercase().as_str(), "bulk" | "list"));
    if list_id || list_unsubscribe || listed || local.starts_with("news") {
        return Kind::News;
    }
    Kind::Notice
}

/// The address is among To or Cc (any case).
pub fn to_you(header: &Header, address: &str) -> bool {
    let address = address.trim().to_lowercase();
    !address.is_empty() && header.to.iter().chain(&header.cc).any(|each| each.address.trim().to_lowercase() == address)
}
