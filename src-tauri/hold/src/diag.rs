//! The holder's trace: the last 512 events, codes and numbers only, never a byte of input,
//! output, a line, a note or a checkpoint (CONTRACT.md §13).

use std::collections::VecDeque;
use std::time::Instant;

use serde::Serialize;

const EVENTS: usize = 512;

#[derive(Serialize, Clone)]
pub struct Event {
    /// What happened, from a fixed list.
    pub code: &'static str,
    /// Milliseconds since the holder started.
    pub ms: u64,
    /// An op, a seq or a count, as the code says.
    pub n: u64,
    /// The platform's error number.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub errno: Option<i32>,
}

pub struct Trace {
    start: Instant,
    events: VecDeque<Event>,
}

impl Trace {
    pub fn new(start: Instant) -> Trace {
        Trace { start, events: VecDeque::with_capacity(64) }
    }

    pub fn note(&mut self, code: &'static str, n: u64) {
        self.push(code, n, None);
    }

    pub fn error(&mut self, code: &'static str, n: u64, error: &std::io::Error) {
        self.push(code, n, Some(error.raw_os_error().unwrap_or(-1)));
    }

    fn push(&mut self, code: &'static str, n: u64, errno: Option<i32>) {
        if self.events.len() == EVENTS {
            self.events.pop_front();
        }
        self.events.push_back(Event { code, ms: self.start.elapsed().as_millis() as u64, n, errno });
    }

    pub fn events(&self) -> Vec<Event> {
        self.events.iter().cloned().collect()
    }
}
