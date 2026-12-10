//! "Only this conversation": a project tied to a thread by the SHA-256 of its root Message-ID,
//! kept by the core in `mail-bonds.json` (never a Message-ID in clear). Pure: the core reads and
//! writes the file.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{bare_id, hex, Header};

/// A bond not matched for this long is dropped.
pub const IDLE_DAYS: u64 = 90;

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bond {
    /// Hex SHA-256 of the root Message-ID, trimmed of `<>` and spaces.
    pub hash: String,
    pub path: String,
    /// Last matched or made, Unix ms.
    pub last: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Bonds {
    pub bonds: Vec<Bond>,
}

/// A Message-ID's hash, as a bond keeps it; none for an empty id.
fn hash(id: &str) -> Option<String> {
    let id = bare_id(id);
    (!id.is_empty()).then(|| hex(&Sha256::digest(id.as_bytes())))
}

/// The hashes a message may be bound by: its own id, its In-Reply-To and every one of References.
fn hashes(header: &Header) -> Vec<String> {
    header.message_id.iter().chain(&header.in_reply_to).chain(&header.references).filter_map(|id| hash(id)).collect()
}

impl Bonds {
    /// The hash of a message's thread root: the first of References, else In-Reply-To, else its own
    /// Message-ID.
    pub fn root(header: &Header) -> Option<String> {
        header.references.iter().find_map(|id| hash(id)).or_else(|| header.in_reply_to.as_deref().and_then(hash)).or_else(|| header.message_id.as_deref().and_then(hash))
    }

    fn matched(&self, header: &Header) -> Option<usize> {
        let hashes = hashes(header);
        self.bonds.iter().position(|bond| hashes.contains(&bond.hash))
    }

    /// The project a message's thread is bound to (its own id, In-Reply-To or any of References).
    pub fn find(&self, header: &Header) -> Option<&str> {
        self.matched(header).map(|at| self.bonds[at].path.as_str())
    }

    /// Marks the bond a message matched as used now; whether anything changed. A bond is marked
    /// once a day at most: the 90 days need no finer time, and the file isn't written each read.
    pub fn touch(&mut self, header: &Header, now: u64) -> bool {
        match self.matched(header) {
            Some(at) if now >= self.bonds[at].last + DAY_MS => {
                self.bonds[at].last = now;
                true
            }
            _ => false,
        }
    }

    pub fn bind(&mut self, header: &Header, path: &str, now: u64) {
        if let Some(at) = self.matched(header) {
            let bond = &mut self.bonds[at];
            bond.path = path.to_string();
            bond.last = now;
        } else if let Some(hash) = Self::root(header) {
            self.bonds.push(Bond { hash, path: path.to_string(), last: now });
        }
    }

    /// Takes off the bond a message matched; whether there was one.
    pub fn unbind(&mut self, header: &Header) -> bool {
        let hashes = hashes(header);
        let before = self.bonds.len();
        self.bonds.retain(|bond| !hashes.contains(&bond.hash));
        self.bonds.len() != before
    }

    /// Drops bonds idle for `IDLE_DAYS` and those of a path no longer listed; whether any went.
    pub fn sweep(&mut self, now: u64, listed: &dyn Fn(&str) -> bool) -> bool {
        let before = self.bonds.len();
        self.bonds.retain(|bond| now.saturating_sub(bond.last) < IDLE_DAYS * DAY_MS && listed(&bond.path));
        self.bonds.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mail(id: &str, in_reply_to: Option<&str>, references: &[&str]) -> Header {
        Header {
            message_id: Some(id.to_string()),
            in_reply_to: in_reply_to.map(String::from),
            references: references.iter().map(|each| each.to_string()).collect(),
            ..Header::default()
        }
    }

    #[test]
    fn a_reply_in_the_thread_finds_its_bond() {
        let root = mail("<root.1@acme.com>", None, &[]);
        let mut bonds = Bonds::default();
        bonds.bind(&root, "/p/acme", 1_000);

        // A reply two steps down, its References starting from the root as written by another client.
        let reply = mail("c.3@x.org", Some("b.2@y.org"), &[" <root.1@acme.com> ", "b.2@y.org"]);
        assert_eq!(bonds.find(&reply), Some("/p/acme"));
        // One that only names the message it answers.
        let short = mail("d.4@x.org", Some("root.1@acme.com"), &[]);
        assert_eq!(bonds.find(&short), Some("/p/acme"));
        // Another thread finds nothing.
        assert_eq!(bonds.find(&mail("e.5@x.org", Some("other@x.org"), &["other@x.org"])), None);

        assert!(bonds.unbind(&reply));
        assert_eq!(bonds.find(&root), None);
    }

    #[test]
    fn bonds_idle_90_days_or_of_an_unlisted_project_are_swept() {
        let day = DAY_MS;
        let mut bonds = Bonds::default();
        bonds.bind(&mail("a@x.org", None, &[]), "/p/one", 0);
        bonds.bind(&mail("b@x.org", None, &[]), "/p/two", 0);
        bonds.bind(&mail("c@x.org", None, &[]), "/p/gone", 0);

        // Matched on day 50: it lives on past day 90.
        assert!(bonds.touch(&mail("r@x.org", Some("a@x.org"), &["a@x.org"]), 50 * day));
        assert!(bonds.sweep(89 * day, &|path| path != "/p/gone"));
        assert_eq!(bonds.bonds.len(), 2);
        assert!(bonds.sweep(90 * day, &|_| true));
        assert_eq!(bonds.bonds.iter().map(|bond| bond.path.as_str()).collect::<Vec<_>>(), ["/p/one"]);
        assert!(!bonds.sweep(139 * day, &|_| true));
        assert!(bonds.sweep(140 * day, &|_| true));
        assert!(bonds.bonds.is_empty());
    }

    #[test]
    fn kept_bonds_hold_no_message_id() {
        let mut bonds = Bonds::default();
        bonds.bind(&mail("<CAF=secret.thread+42@mail.gmail.com>", None, &[]), "/p/acme", 7);
        let json = serde_json::to_string(&bonds).unwrap();
        for piece in ["CAF", "secret", "thread", "mail.gmail.com", "@"] {
            assert!(!json.contains(piece), "{piece} in {json}");
        }
        assert!(json.contains(&hash("CAF=secret.thread+42@mail.gmail.com").unwrap()));
    }
}
