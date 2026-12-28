//! "Yalnız bu konuşma": the bonds between a conversation and a project, kept beside the settings
//! in `mail-bonds.json`, readable by the user alone and this Mac's own (never in a backup). What
//! it holds is each conversation's root Message-ID as a SHA-256 hash and the project's path; never
//! a Message-ID in clear. Written a few seconds after a change settles, swept once a day of bonds
//! idle 90 days and of projects no longer listed.

use super::*;
use crate::mail::bonds::Bonds;

pub(super) const FILE: &str = "mail-bonds.json";
/// A change is written once nothing changed for this long.
const SETTLE: Duration = Duration::from_secs(3);
/// The first sweep after a start, and the time between two.
const SWEEP_FIRST: u64 = 300;
const SWEEP_EVERY: u64 = 24 * 60 * 60;

pub(super) fn file_of(settings_file: &std::path::Path) -> PathBuf {
    settings_file.with_file_name(FILE)
}

/// The bonds in memory, and since when they differ from the file.
#[derive(Default)]
pub(super) struct Kept {
    pub(super) bonds: Bonds,
    changed: Option<Instant>,
}

impl Kept {
    pub(super) fn load(file: &std::path::Path) -> Self {
        let bonds = std::fs::read_to_string(file).ok().and_then(|text| serde_json::from_str::<Bonds>(&text).ok()).unwrap_or_default();
        Self { bonds, changed: None }
    }
}

/// The bonds into their file (none: the file goes), readable by the user alone.
pub(super) fn write(file: &std::path::Path, bonds: &Bonds) -> std::io::Result<()> {
    if bonds.bonds.is_empty() {
        return match std::fs::remove_file(file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    }
    let json = serde_json::to_string(bonds).map_err(std::io::Error::other)?;
    crate::core::write_private(file, &json)
}

impl Core {
    fn mail_bonds_file(&self) -> PathBuf {
        file_of(&self.cfg.settings_file)
    }

    /// A bond was made, used or taken out: written once it settles.
    pub(super) fn mail_bonds_changed(&self) {
        locked(&self.mail.bonds).changed = Some(Instant::now());
    }

    /// A message whose thread is bound was seen (it came, or was opened): its bond's idle days
    /// start again, so a conversation still going is never swept.
    pub(super) fn mail_bonds_touch(&self, header: &Header) {
        let touched = {
            let mut kept = locked(&self.mail.bonds);
            let touched = kept.bonds.touch(header, now_ms());
            if touched {
                kept.changed = Some(Instant::now());
            }
            touched
        };
        let _ = touched;
    }

    fn mail_bonds_save(&self) {
        let bonds = {
            let mut kept = locked(&self.mail.bonds);
            kept.changed = None;
            kept.bonds.clone()
        };
        let _ = write(&self.mail_bonds_file(), &bonds);
    }

    /// The loop's part: a settled change written, and the daily sweep.
    pub(super) fn mail_bonds_tick(&self, tick: u64) {
        let settled = locked(&self.mail.bonds).changed.is_some_and(|changed| changed.elapsed() >= SETTLE);
        if settled {
            self.mail_bonds_save();
        }
        if tick == SWEEP_FIRST || (tick > SWEEP_FIRST && (tick - SWEEP_FIRST).is_multiple_of(SWEEP_EVERY)) {
            self.mail_bonds_sweep();
        }
    }

    fn mail_bonds_sweep(&self) {
        let listed = listed(&self.lock());
        let swept = {
            let mut kept = locked(&self.mail.bonds);
            if kept.bonds.bonds.is_empty() {
                return;
            }
            kept.bonds.sweep(now_ms(), &|path: &str| listed.iter().any(|known| same_path(known, path)))
        };
        if swept {
            self.mail_bonds_save();
            self.mail_recount();
        }
    }

    /// The project `from` is the folder `to` now (`rehome_project`): its conversations go with it.
    pub(in crate::core) fn mail_bonds_rehome(&self, from: &str, to: &str) {
        let mut kept = locked(&self.mail.bonds);
        let mut moved = false;
        for bond in kept.bonds.bonds.iter_mut().filter(|bond| same_path(&bond.path, from)) {
            bond.path = to.to_string();
            moved = true;
        }
        drop(kept);
        if moved {
            self.mail_bonds_save();
            self.mail_recount();
        }
    }

    /// "Hepsini unut": every bond goes, and the file with them.
    pub fn mail_bonds_forget(&self) -> MailView {
        locked(&self.mail.bonds).bonds = Bonds::default();
        self.mail_bonds_save();
        self.mail_recount();
        self.mail_view()
    }

    /// The bonds as the file has them, written now (a quit).
    pub(in crate::core) fn mail_bonds_flush(&self) {
        if locked(&self.mail.bonds).changed.is_some() {
            self.mail_bonds_save();
        }
    }
}
