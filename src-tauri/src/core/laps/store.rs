//! The laps' files beside `settings.json`: `laps.json` (the jobs), `lap-events.json` (those that
//! wait for an event, and every job's order), `lap-runs/<lap>.json` (each
//! job's kept runs, no text) and `lap-runs/<lap>/<run>.log` (a script's last lines). All are
//! written atomically and readable by the user alone, since prompts, scripts and their output are
//! the user's text; a `laps.json` that doesn't parse is moved aside (`laps.json.broken-<ms>`) and
//! never written over, as `board.json` is.

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::events::Kept;
use super::types::{Lap, LapRun};
use crate::core::output::MARKER as MARK;
use crate::core::restore::write_private;
use crate::resolve::strip_ansi;
use crate::settings::set_aside;

/// A script's output kept per run: its last lines, at most this many bytes.
pub const OUTPUT_LINES: usize = 200;
pub const OUTPUT_BYTES: usize = 64 * 1024;
const FILE_VERSION: u32 = 1;
const LAPS_FILE: &str = "laps.json";
/// The jobs that wait for an event, with their brakes: a file of their own, since an older Pitwall
/// sets a `laps.json` aside whose jobs it doesn't know.
const EVENTS_FILE: &str = "lap-events.json";
const RUNS_DIR: &str = "lap-runs";

/// An id the core gives (`l-…`, `r-…`): letters, digits and dashes, so it can name a file. One a
/// file was written with by hand names none, and its job isn't read.
pub(super) fn own_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

#[derive(Default)]
pub struct Store {
    pub dir: PathBuf,
    /// False when a `laps.json` that couldn't be used couldn't be set aside either: nothing is
    /// written over it in this run.
    writable: bool,
    /// The same of `lap-events.json`.
    events_writable: bool,
    /// `lap-events.json` as it is on the disk, none while there is none.
    events: Option<String>,
}

impl Store {
    /// Beside `settings_file`.
    pub fn beside(settings_file: &Path) -> Self {
        Self { dir: settings_file.parent().map(Path::to_path_buf).unwrap_or_default(), writable: true, events_writable: true, events: None }
    }

    /// In `dir`.
    pub fn at(dir: &Path) -> Self {
        Self { dir: dir.to_path_buf(), writable: true, events_writable: true, events: None }
    }

    pub fn laps_file(&self) -> PathBuf {
        self.dir.join(LAPS_FILE)
    }

    pub fn events_file(&self) -> PathBuf {
        self.dir.join(EVENTS_FILE)
    }

    fn runs_file(&self, lap: &str) -> Option<PathBuf> {
        own_id(lap).then(|| self.dir.join(RUNS_DIR).join(format!("{lap}.json")))
    }

    fn output_dir(&self, lap: &str) -> Option<PathBuf> {
        own_id(lap).then(|| self.dir.join(RUNS_DIR).join(lap))
    }

    fn output_file(&self, lap: &str, run: &str) -> Option<PathBuf> {
        Some(self.output_dir(lap)?.join(format!("{}.log", own_id(run).then_some(run)?)))
    }

    /// The jobs of both files, in the user's order. A file that isn't JSON or holds no list gives
    /// none; a job in it that doesn't fit (or has an id the core never gives, or twice) costs only
    /// itself. Such a file is moved aside (`laps.json.broken-<ms>`) only with `aside`, by the
    /// Pitwall that holds the lock, which then writes back the jobs that fit (`true`); without it
    /// nothing is moved, and nothing is written over the file from this store.
    pub fn load_laps(&mut self, aside: bool) -> (Vec<Lap>, bool) {
        let laps = read_jobs(&self.laps_file(), aside, |_| true);
        self.writable = laps.writable;
        let events = read_jobs(&self.events_file(), aside, Lap::is_event);
        self.events_writable = events.writable;
        self.events = events.text;

        let mut jobs = laps.jobs;
        // A crash between the two files' writes can leave a job in both: `laps.json`'s is the one.
        jobs.extend(events.jobs.into_iter().filter(|lap| !jobs_have(&laps.ids, &lap.id)));
        let order: Vec<String> = events.whole.as_ref().and_then(|whole| whole.get("order")).and_then(Value::as_array).into_iter().flatten().filter_map(|id| id.as_str().map(str::to_string)).collect();
        (super::in_order(jobs, &order), laps.write_back || events.write_back)
    }

    /// What `lap-events.json` holds beside the jobs, as `load_laps` found it.
    pub fn load_kept(&self) -> Kept {
        self.events.as_deref().and_then(|text| serde_json::from_str(text).ok()).unwrap_or_default()
    }

    /// Whether the jobs and what is kept of the events could be written. `lap-events.json` is
    /// written only when what it holds changed, so a Pitwall with no event job never has one. A job
    /// that goes from one file to the other is written where it goes first, and is there alone or
    /// where it was should the second write fail.
    pub fn save_all(&mut self, laps: &[Lap], kept: &Kept) -> bool {
        let (events, timed): (Vec<&Lap>, Vec<&Lap>) = laps.iter().partition(|lap| lap.is_event());
        let next = (!events.is_empty() || !kept.is_empty() || self.events.is_some()).then(|| events_text(laps, &events, kept));
        if next == self.events {
            return self.save_laps(&timed);
        }
        let Some(next) = next.filter(|_| self.writable && self.events_writable) else {
            return false;
        };
        // One that waits for an event no longer: `laps.json` has to have it before the other lets go.
        let was: Vec<String> = self.events.as_deref().and_then(|text| serde_json::from_str::<Value>(text).ok()).and_then(|whole| whole.get("laps").and_then(Value::as_array).map(|laps| laps.iter().filter_map(|lap| lap.get("id")?.as_str().map(str::to_string)).collect())).unwrap_or_default();
        if timed.iter().any(|lap| was.contains(&lap.id)) {
            let before = fs::read_to_string(self.laps_file()).ok();
            if !self.save_laps(&timed) {
                return false;
            }
            if self.save_events(&next) {
                return true;
            }
            if let Some(before) = before {
                let _ = write_private(&self.laps_file(), &before);
            }
            return false;
        }
        let before = self.events.clone();
        if !self.save_events(&next) {
            return false;
        }
        if self.save_laps(&timed) {
            return true;
        }
        match before {
            Some(before) => {
                self.save_events(&before);
            }
            None => {
                let _ = fs::remove_file(self.events_file());
                self.events = None;
            }
        }
        false
    }

    fn save_events(&mut self, text: &str) -> bool {
        match write_private(&self.events_file(), text) {
            Ok(()) => {
                self.events = Some(text.to_string());
                true
            }
            Err(error) => {
                eprintln!("[pitwall] {} could not be written: {error}", self.events_file().display());
                false
            }
        }
    }

    fn save_laps(&self, laps: &[&Lap]) -> bool {
        if !self.writable {
            return false;
        }
        let laps: Vec<Value> = laps.iter().map(|lap| lap.to_file()).collect();
        let json = serde_json::json!({ "v": FILE_VERSION, "laps": laps });
        let written = serde_json::to_string_pretty(&json).map_err(|error| error.to_string()).and_then(|text| write_private(&self.laps_file(), &text).map_err(|error| error.to_string()));
        if let Err(error) = &written {
            eprintln!("[pitwall] {} could not be written: {error}", self.laps_file().display());
        }
        written.is_ok()
    }

    /// Every job's kept runs, oldest first. A file that can't be read gives none; a run in it
    /// that doesn't fit is left out.
    pub fn load_runs(&self, laps: &[Lap]) -> HashMap<String, Vec<LapRun>> {
        laps.iter()
            .filter_map(|lap| {
                let raw = fs::read(self.runs_file(&lap.id)?).ok()?;
                let items: Vec<Value> = serde_json::from_slice(&raw).ok()?;
                let runs: Vec<LapRun> = items.into_iter().filter_map(|item| serde_json::from_value::<LapRun>(item).ok()).filter(|run| own_id(&run.id) && run.lap == lap.id).collect();
                Some((lap.id.clone(), runs))
            })
            .collect()
    }

    /// Writes `lap`'s runs, keeping the last `keep` (at least one) and deleting the output of
    /// those dropped: the oldest that ended, never one that still goes. Whether they are on disk
    /// as they are now.
    pub fn save_runs(&self, lap: &str, runs: &mut Vec<LapRun>, keep: u32) -> bool {
        let Some(file) = self.runs_file(lap) else {
            return false;
        };
        let mut over = runs.len().saturating_sub(keep.max(1) as usize);
        runs.retain(|run| {
            if over == 0 || run.ended_at.is_none() {
                return true;
            }
            over -= 1;
            if let Some(output) = self.output_file(lap, &run.id) {
                let _ = fs::remove_file(output);
            }
            false
        });
        let written = serde_json::to_string_pretty(runs).map_err(|error| error.to_string()).and_then(|text| write_private(&file, &text).map_err(|error| error.to_string()));
        if let Err(error) = &written {
            eprintln!("[pitwall] {} could not be written: {error}", file.display());
        }
        written.is_ok()
    }

    /// Keeps a script's output for a run: the command line it ran (`command`, each of its lines
    /// marked with U+001E, as the core's own lines of an output are, so that nothing reading the
    /// output takes it for a line the script printed), then the last `OUTPUT_LINES`, ANSI
    /// stripped, at most `OUTPUT_BYTES`, mode 0600.
    pub fn save_output(&self, lap: &str, run: &str, command: &str, lines: &[String]) -> bool {
        let Some(file) = self.output_file(lap, run) else {
            return false;
        };
        let ran = command.lines().map(|line| format!("{MARK}{}", line.chars().filter(|c| *c != MARK).collect::<String>()));
        let text = ran.chain(kept_output(lines).into_iter().map(|line| line.replace(MARK, ""))).collect::<Vec<_>>().join("\n");
        if let Some(dir) = file.parent() {
            if fs::create_dir_all(dir).is_err() {
                return false;
            }
        }
        write_private(&file, &text).is_ok()
    }

    /// A run's kept output, the lines its script printed alone.
    pub fn read_output(&self, lap: &str, run: &str) -> Option<Vec<String>> {
        self.read_kept(lap, run).map(|(_, lines)| lines)
    }

    /// A run's kept output: the command line it ran (none in an output kept before it was), and
    /// the lines its script printed.
    pub fn read_kept(&self, lap: &str, run: &str) -> Option<(Option<String>, Vec<String>)> {
        let text = fs::read_to_string(self.output_file(lap, run)?).ok()?;
        if text.is_empty() {
            return Some((None, Vec::new()));
        }
        let (ran, lines): (Vec<&str>, Vec<&str>) = text.split('\n').partition(|line| line.starts_with(MARK));
        let command = ran.iter().map(|line| line.trim_start_matches(MARK)).collect::<Vec<_>>().join("\n");
        Some(((!command.is_empty()).then_some(command), lines.into_iter().map(str::to_string).collect()))
    }

    /// Everything of a job (its runs and outputs).
    pub fn forget(&self, lap: &str) {
        if let Some(file) = self.runs_file(lap) {
            let _ = fs::remove_file(file);
        }
        if let Some(dir) = self.output_dir(lap) {
            // Only the job's own outputs are in it.
            for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
                if entry.file_name().to_string_lossy().ends_with(".log") {
                    let _ = fs::remove_file(entry.path());
                }
            }
            let _ = fs::remove_dir(&dir);
        }
    }
}

fn jobs_have(ids: &[String], id: &str) -> bool {
    ids.iter().any(|known| known == id)
}

/// `lap-events.json`: the event jobs, every job's place in the user's order, and what is kept.
fn events_text(laps: &[Lap], events: &[&Lap], kept: &Kept) -> String {
    let mut whole = serde_json::to_value(kept).unwrap_or_default();
    if let Some(fields) = whole.as_object_mut() {
        fields.insert("v".into(), FILE_VERSION.into());
        fields.insert("order".into(), laps.iter().map(|lap| lap.id.clone()).collect::<Vec<_>>().into());
        fields.insert("laps".into(), events.iter().map(|lap| lap.to_file()).collect::<Vec<_>>().into());
    }
    serde_json::to_string_pretty(&whole).unwrap_or_default()
}

/// A file of jobs as it was read.
struct Read {
    jobs: Vec<Lap>,
    ids: Vec<String>,
    whole: Option<Value>,
    text: Option<String>,
    writable: bool,
    write_back: bool,
}

/// `file`'s jobs (`Store::load_laps`), those `own` takes: another's is none of its.
fn read_jobs(file: &Path, aside: bool, own: impl Fn(&Lap) -> bool) -> Read {
    let mut read = Read { jobs: Vec::new(), ids: Vec::new(), whole: None, text: None, writable: true, write_back: false };
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return read,
        Err(error) => {
            read.writable = aside && set_aside(file, &error.to_string());
            return read;
        }
    };
    let items = match serde_json::from_str::<Value>(&text) {
        Ok(whole) => {
            let items = whole.get("laps").and_then(Value::as_array).cloned();
            read.whole = Some(whole);
            items.ok_or_else(|| "no list of laps".to_string())
        }
        Err(error) => Err(error.to_string()),
    };
    let items = match items {
        Ok(items) => items,
        Err(reason) => {
            read.writable = aside && set_aside(file, &reason);
            read.whole = None;
            return read;
        }
    };
    let mut left_out = 0;
    for item in items {
        match Lap::of_file(item) {
            Ok(lap) if own_id(&lap.id) && own(&lap) && !jobs_have(&read.ids, &lap.id) => {
                read.ids.push(lap.id.clone());
                read.jobs.push(lap);
            }
            _ => left_out += 1,
        }
    }
    read.text = Some(text);
    if left_out > 0 {
        read.writable = aside && set_aside(file, &format!("{left_out} unusable laps"));
        read.write_back = read.writable;
    }
    read
}

/// What of a script's `lines` is kept: the last `OUTPUT_LINES`, ANSI stripped, the oldest left
/// out until they hold `OUTPUT_BYTES` at most.
pub(super) fn kept_output(lines: &[String]) -> Vec<String> {
    let mut kept: Vec<String> = lines[lines.len().saturating_sub(OUTPUT_LINES)..].iter().map(|line| strip_ansi(line)).collect();
    let mut bytes: usize = kept.iter().map(|line| line.len() + 1).sum();
    let mut from = 0;
    while bytes > OUTPUT_BYTES && from < kept.len() {
        bytes -= kept[from].len() + 1;
        from += 1;
    }
    kept.drain(..from);
    kept
}
