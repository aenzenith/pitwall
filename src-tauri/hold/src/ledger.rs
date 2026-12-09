//! The op ledger (CONTRACT.md §8): an op seen again is never done again.

use std::collections::{BTreeMap, VecDeque};

use serde_json::Value;
use sha2::{Digest, Sha256};

const RECORDS: usize = 4096;
/// The most ops of one client pending at once; past it a new one is turned down unrecorded.
const PENDING: usize = 1024;
/// Room past `PENDING` for the ops that end things (`Kill`, `Release`, `Detach`): a client whose
/// input stands still can still end its session.
const URGENT: usize = 64;
const CLIENTS: usize = 8;
const SEEN: usize = 65_536;

/// How an op ended, or that it hasn't yet.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Pending,
    Done(Value),
    Failed(String),
}

/// What a new op is to the ledger.
#[derive(Debug, PartialEq)]
pub enum Seen {
    /// Never seen: do it.
    New,
    /// Seen with the same payload: answer as recorded (nothing yet while pending).
    Again(Answer),
    /// Seen with another payload.
    Conflict,
    /// At or below the watermark with no record left.
    Settled,
    /// Too many of the client's ops are pending: not recorded, so it may be sent again later.
    Full,
}

struct Record {
    hash: [u8; 32],
    answer: Answer,
}

#[derive(Default)]
struct Client {
    /// Every op at or below it is settled and forgotten.
    floor: Option<u64>,
    records: BTreeMap<u64, Record>,
    pending: usize,
}

#[derive(Default)]
pub struct Ledger {
    clients: VecDeque<(u64, Client)>,
    seen: VecDeque<u64>,
}

pub fn hash(parts: &[&[u8]]) -> [u8; 32] {
    let mut digest = Sha256::new();
    for part in parts {
        digest.update((part.len() as u64).to_le_bytes());
        digest.update(part);
    }
    digest.finalize().into()
}

impl Ledger {
    /// A client id at the handshake: false when it was seen once and its records are gone.
    pub fn admit(&mut self, cid: u64) -> bool {
        if self.clients.iter().any(|(id, _)| *id == cid) {
            return true;
        }
        if self.seen.contains(&cid) {
            return false;
        }
        self.seen.push_back(cid);
        if self.seen.len() > SEEN {
            self.seen.pop_front();
        }
        self.clients.push_back((cid, Client::default()));
        if self.clients.len() > CLIENTS {
            self.clients.pop_front();
        }
        true
    }

    fn client(&mut self, cid: u64) -> Option<&mut Client> {
        self.clients.iter_mut().find(|(id, _)| *id == cid).map(|(_, client)| client)
    }

    /// An op arriving; a new one is recorded as pending. An `urgent` one (that ends things) has
    /// room of its own past the usual bound.
    pub fn begin(&mut self, cid: u64, op: u64, hash: [u8; 32], urgent: bool) -> Seen {
        let Some(client) = self.client(cid) else {
            return Seen::Settled;
        };
        if let Some(record) = client.records.get(&op) {
            return if record.hash == hash { Seen::Again(record.answer.clone()) } else { Seen::Conflict };
        }
        if client.floor.is_some_and(|floor| op <= floor) {
            return Seen::Settled;
        }
        if client.pending >= PENDING + if urgent { URGENT } else { 0 } {
            return Seen::Full;
        }
        client.records.insert(op, Record { hash, answer: Answer::Pending });
        client.pending += 1;
        while client.records.len() > RECORDS {
            // The oldest settled record goes; a pending one stays until it settles.
            let Some(oldest) = client
                .records
                .iter()
                .find(|(_, record)| record.answer != Answer::Pending)
                .map(|(op, _)| *op)
            else {
                break;
            };
            client.records.remove(&oldest);
            client.floor = Some(client.floor.map_or(oldest, |floor| floor.max(oldest)));
        }
        Seen::New
    }

    pub fn settle(&mut self, cid: u64, op: u64, answer: Answer) {
        let Some(client) = self.client(cid) else {
            return;
        };
        if let Some(record) = client.records.get_mut(&op) {
            if record.answer == Answer::Pending && answer != Answer::Pending {
                client.pending -= 1;
            }
            record.answer = answer;
        }
    }

    /// A capacity refusal did no work: remove only its pending admission, so the same op can retry.
    pub fn refuse(&mut self, cid: u64, op: u64) {
        if let Some(client) = self.client(cid) {
            if client.records.get(&op).is_some_and(|record| record.answer == Answer::Pending) {
                client.records.remove(&op);
                client.pending -= 1;
            }
        }
    }

    /// Whether `cid` holds records here: a client refused at the handshake is never admitted.
    pub fn knows(&self, cid: u64) -> bool {
        self.clients.iter().any(|(id, _)| *id == cid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A retried op must never reach the child twice, whatever came between.
    #[test]
    fn an_op_is_done_once() {
        let mut ledger = Ledger::default();
        assert!(ledger.admit(1));
        let h = hash(&[b"ls\r"]);
        assert_eq!(ledger.begin(1, 10, h, false), Seen::New);
        assert_eq!(ledger.begin(1, 10, h, false), Seen::Again(Answer::Pending));
        assert_eq!(ledger.begin(1, 10, hash(&[b"rm\r"]), false), Seen::Conflict);
        ledger.settle(1, 10, Answer::Done(serde_json::json!({"written": 3})));
        assert_eq!(ledger.begin(1, 10, h, false), Seen::Again(Answer::Done(serde_json::json!({"written": 3}))));
        for op in 11..(11 + RECORDS as u64 + 5) {
            assert_eq!(ledger.begin(1, op, h, false), Seen::New);
            ledger.settle(1, op, Answer::Failed("fenced".into()));
        }
        assert_eq!(ledger.begin(1, 10, h, false), Seen::Settled);
        // A client id whose records were let go is refused, never taken as new.
        for cid in 2..(2 + CLIENTS as u64) {
            assert!(ledger.admit(cid));
        }
        assert!(!ledger.admit(1));
        assert_eq!(ledger.begin(1, 99_999, h, false), Seen::Settled);
    }

    // A client whose input stands still (its child reads nothing) must still end its session.
    #[test]
    fn a_kill_passes_a_full_ledger() {
        let mut ledger = Ledger::default();
        assert!(ledger.admit(1));
        let h = hash(&[b"x"]);
        for op in 0..PENDING as u64 {
            assert_eq!(ledger.begin(1, op, h, false), Seen::New);
        }
        assert_eq!(ledger.begin(1, 5000, h, false), Seen::Full);
        assert_eq!(ledger.begin(1, 5001, hash(&[b"kill"]), true), Seen::New);
        for op in 6000..6000 + URGENT as u64 - 1 {
            assert_eq!(ledger.begin(1, op, h, true), Seen::New);
        }
        assert_eq!(ledger.begin(1, 7000, h, true), Seen::Full);
        // The refused op is still new after capacity becomes available.
        for op in 0..2 {
            ledger.settle(1, op, Answer::Done(serde_json::json!({})));
        }
        for op in 6000..6000 + URGENT as u64 - 1 {
            ledger.settle(1, op, Answer::Done(serde_json::json!({})));
        }
        assert_eq!(ledger.begin(1, 5000, h, false), Seen::New);
    }
}
