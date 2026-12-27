//! Google Chat's engine: Chat's REST API as the signed-in user, with Meet's, People's and Drive's
//! for a meeting link, a name and a picked file, and what is worked out of a message. Blocking,
//! with no `Core` and no Tauri: the core (`core/gchat/`) runs it on threads of its own. Nothing
//! here writes a file, logs a message, a name or a secret, or keeps anything past a call. The plan
//! is `docs/planlar/GOOGLE-CHAT.md`.

pub mod api;
pub mod cards;
pub mod names;
pub mod secret;
pub mod text;

use serde::{Deserialize, Serialize};

/// What the sign-in asks for, all at once: Google lets a desktop app ask for no more later on.
/// What the user doesn't tick only closes what needs it (`Need`). No scope deletes a space.
pub const SCOPES: &str = "openid email profile \
    https://www.googleapis.com/auth/chat.messages \
    https://www.googleapis.com/auth/chat.spaces \
    https://www.googleapis.com/auth/chat.memberships \
    https://www.googleapis.com/auth/chat.users.readstate \
    https://www.googleapis.com/auth/chat.users.spacesettings \
    https://www.googleapis.com/auth/chat.users.sections \
    https://www.googleapis.com/auth/chat.users.availability \
    https://www.googleapis.com/auth/chat.customemojis \
    https://www.googleapis.com/auth/meetings.space.created \
    https://www.googleapis.com/auth/directory.readonly \
    https://www.googleapis.com/auth/contacts.readonly \
    https://www.googleapis.com/auth/contacts.other.readonly";

/// The two without which there is no chat to show: a sign-in that lacks one isn't kept.
pub const NEEDED: [&str; 2] = ["chat.messages", "chat.spaces"];

/// Why something failed, as a fixed reason: never Google's own text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Problem {
    /// Google Chat is off in Settings.
    Off,
    /// No one is signed in.
    SignedOut,
    /// The sign-in no longer holds: signing in again is the way.
    Expired,
    /// The access token isn't good any more: the core takes a new one and asks again.
    Token,
    /// The Google Cloud project's Chat app isn't set up (its Configuration page): reading works,
    /// writing doesn't.
    Setup,
    /// An API isn't turned on in the Google Cloud project.
    NotEnabled,
    /// The permission for it wasn't given at the sign-in.
    Scope,
    /// Google refused the sign-in itself.
    Auth,
    /// Google said no: a rule of the space's or of the company's.
    Denied,
    /// Too many requests: the next ones wait.
    Limited,
    NotFound,
    Offline,
    Timeout,
    Server,
    /// The text is longer than a message may be.
    TooLong,
    TooBig,
    Keyring,
    /// This build carries no client of its own, and none was given.
    NoClient,
    Cancelled,
    Busy,
    /// Refused by Pitwall itself (a name that isn't one, nothing to send…).
    Refused,
    /// The answer never came: it may have gone.
    Unsure,
    Agent,
}

impl From<crate::mail::Problem> for Problem {
    fn from(problem: crate::mail::Problem) -> Self {
        use crate::mail::Problem as Mail;
        match problem {
            Mail::Auth | Mail::NoMailbox => Self::Auth,
            Mail::Expired => Self::Expired,
            Mail::Offline | Mail::Tls => Self::Offline,
            Mail::Server => Self::Server,
            Mail::NotFound | Mail::NoFolder => Self::NotFound,
            Mail::TooBig => Self::TooBig,
            Mail::NoOAuth => Self::NoClient,
            Mail::Cancelled => Self::Cancelled,
            Mail::Timeout => Self::Timeout,
            Mail::Refused => Self::Refused,
            Mail::Keyring => Self::Keyring,
            Mail::Busy => Self::Busy,
            Mail::Agent => Self::Agent,
        }
    }
}

/// An RFC 3339 time as milliseconds since the epoch.
pub fn millis(at: &str) -> Option<u64> {
    chrono::DateTime::parse_from_rfc3339(at.trim()).ok().and_then(|at| u64::try_from(at.timestamp_millis()).ok())
}

/// Milliseconds as RFC 3339, as Chat's filters take it.
pub fn rfc3339(ms: u64) -> String {
    let at = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(i64::try_from(ms).unwrap_or(i64::MAX)).unwrap_or_default();
    at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}
