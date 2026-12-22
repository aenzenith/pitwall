//! The API prices of models newer than this Pitwall: a small file on Pitwall's own GitHub release
//! `prices-1`, which `.github/workflows/prices.yml` keeps up to date from models.dev, so a new
//! model's tokens have their cost without an update of the app. It is asked for once a day while
//! Claude or Codex is on and Pitwall looks for its own updates (`auto_update`), a plain GET of a
//! fixed address with nothing of the user's, and kept beside the settings (`prices.json`) for a
//! start without a network. What it says of a model comes before the tables built in (`spend.rs`,
//! `codex_spend.rs`); a model neither has counts its tokens and no cost, never a guess.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::{Arc, PoisonError, RwLock};
use std::thread;
use std::time::Duration;

use serde::Deserialize;
use tauri::{AppHandle, Manager};

use crate::agent::Agent;
use crate::AppState;

const URL: &str = "https://github.com/aenzenith/pitwall/releases/download/prices-1/prices.json";
/// The form of the file this Pitwall reads.
const SCHEMA: u32 = 1;
const MAX_BYTES: u64 = 256 * 1024;
/// No price is above this (USD per million tokens): a file that says so is a broken one.
const MAX_PRICE: f64 = 1_000.0;
const FIRST: Duration = Duration::from_secs(20);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// How often it is looked whether the day is over, or a failed ask is tried again.
const LOOK: Duration = Duration::from_secs(60 * 60);

/// One model's prices, USD per million tokens; `read`, a cached token.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Listed {
    pub input: f64,
    pub output: f64,
    pub read: f64,
    /// What fast mode multiplies them by, where the list says.
    #[serde(default)]
    pub fast: Option<f64>,
    /// What a longer prompt multiplies them by.
    #[serde(default)]
    pub long: Option<Long>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Long {
    pub from: u64,
    pub times: f64,
}

#[derive(Debug, Default, PartialEq, Deserialize)]
pub struct Prices {
    schema: u32,
    #[serde(default)]
    pub claude: BTreeMap<String, Listed>,
    #[serde(default)]
    pub codex: BTreeMap<String, Listed>,
}

impl Prices {
    /// The file's text, only when all of it is sound.
    fn parse(text: &str) -> Option<Self> {
        let prices: Self = serde_json::from_str(text).ok()?;
        let price = |value: f64| (0.0..=MAX_PRICE).contains(&value);
        let times = |value: f64| (1.0..=100.0).contains(&value);
        let sound = |listed: &Listed| {
            price(listed.input) && price(listed.output) && price(listed.read) && listed.read <= listed.input && listed.fast.is_none_or(times) && listed.long.is_none_or(|long| times(long.times))
        };
        (prices.schema == SCHEMA && prices.claude.values().chain(prices.codex.values()).all(sound)).then_some(prices)
    }
}

static CURRENT: RwLock<Option<Arc<Prices>>> = RwLock::new(None);

/// The file as last read; none before the first.
pub fn current() -> Option<Arc<Prices>> {
    CURRENT.read().unwrap_or_else(PoisonError::into_inner).clone()
}

fn take(text: &str) -> bool {
    let Some(prices) = Prices::parse(text) else {
        return false;
    };
    *CURRENT.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(prices));
    true
}

/// The kept file at once, then a new one whenever it is a day old, for as long as the app runs.
pub fn start(app: &AppHandle) {
    let Ok(file) = app.path().app_config_dir().map(|dir| dir.join("prices.json")) else {
        return;
    };
    if let Ok(text) = fs::read_to_string(&file) {
        take(&text);
    }
    let app = app.clone();
    thread::spawn(move || {
        thread::sleep(FIRST);
        loop {
            let wanted = app.try_state::<AppState>().is_some_and(|state| state.core.settings().auto_update && [Agent::Claude, Agent::Codex].into_iter().any(|agent| state.core.agent_on(agent)));
            if wanted && due(&file) {
                refresh(&file);
            }
            thread::sleep(LOOK);
        }
    });
}

/// Whether the kept file is a day old, or not there.
fn due(file: &Path) -> bool {
    let age = fs::metadata(file).and_then(|meta| meta.modified()).ok().and_then(|at| at.elapsed().ok());
    age.is_none_or(|age| age >= DAY)
}

/// Asks for the file; one that isn't sound is neither used nor kept.
fn refresh(file: &Path) {
    if let Some(text) = download(URL).filter(|text| take(text)) {
        let _ = crate::registry::write_atomic(file, &text);
    }
}

fn download(url: &str) -> Option<String> {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

    let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(30)))
        .user_agent(concat!("Pitwall/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    agent.get(url).call().ok()?.body_mut().with_config().limit(MAX_BYTES).read_to_string().ok()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn listed(text: &str) -> Prices {
        Prices::parse(text).unwrap()
    }

    #[test]
    fn a_broken_file_is_not_taken() {
        let of = |schema: u32, model: &str| format!(r#"{{"schema":{schema},"updated":"2026-12-22","claude":{{"claude-opus-9-9":{model}}},"codex":{{}}}}"#);
        assert!(Prices::parse(&of(1, r#"{"input":4,"output":20,"read":0.2}"#)).is_some());
        assert!(Prices::parse(&of(2, r#"{"input":4,"output":20,"read":0.2}"#)).is_none(), "a newer form");
        for broken in [r#"{"input":4,"output":20}"#, r#"{"input":-4,"output":20,"read":0}"#, r#"{"input":4,"output":20000,"read":0.2}"#, r#"{"input":4,"output":20,"read":5}"#, r#"{"input":4,"output":20,"read":0.2,"fast":0}"#] {
            assert!(Prices::parse(&of(1, broken)).is_none(), "{broken}");
        }
        assert!(Prices::parse("<html>").is_none());
    }
}
