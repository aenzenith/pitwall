//! The sounds the user adds for events (Settings › Notifications › Sounds): a file picked in the
//! system's dialog is read once, made into Pitwall's own WAV (`sound_file.rs`) and kept in
//! `sounds/` beside the settings as `<hex>.wav`; the settings list it by its id (`custom:<hex>`)
//! and the picked file's name. Nothing else of the picked file is kept, and nothing is written
//! outside that folder.

use std::fs;
use std::path::{Path, PathBuf};

use super::Core;
use crate::i18n::t;
use crate::settings::CustomSound;
use crate::sound_file::{self, Problem};

/// Where they are kept.
pub(super) const DIR: &str = "sounds";
/// How many the list holds at most.
const MAX: usize = 32;
/// How long a name may be, in characters.
const NAME_MAX: usize = 40;

impl Core {
    pub(super) fn custom_sounds_dir(&self) -> PathBuf {
        self.cfg.settings_file.with_file_name(DIR)
    }

    /// The file at `file` as a sound of the user's own, listed last.
    pub fn custom_sound_add(&self, file: &Path) -> Result<CustomSound, String> {
        if self.lock().settings.custom_sounds.len() >= MAX {
            return Err(t!("core.error.soundTooMany", count = MAX));
        }
        let meta = fs::metadata(file).map_err(|_| t!("core.error.soundRead"))?;
        if !meta.is_file() {
            return Err(t!("core.error.soundRead"));
        }
        if meta.len() > sound_file::MAX_BYTES {
            return Err(t!("core.error.soundTooBig", mb = sound_file::MAX_BYTES / 1024 / 1024));
        }
        let bytes = fs::read(file).map_err(|_| t!("core.error.soundRead"))?;
        let extension = file.extension().and_then(|extension| extension.to_str()).map(str::to_ascii_lowercase);
        let wav = sound_file::convert(bytes, extension.as_deref()).map_err(|problem| match problem {
            Problem::NotAudio => t!("core.error.soundNotAudio"),
            Problem::Silent => t!("core.error.soundSilent"),
        })?;

        let mut random = [0_u8; 8];
        getrandom::fill(&mut random).map_err(|_| t!("core.error.soundSave"))?;
        let hex: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        let dir = self.custom_sounds_dir();
        let path = dir.join(format!("{hex}.wav"));
        let part = dir.join(format!("{hex}.wav.part"));
        fs::create_dir_all(&dir).and_then(|()| fs::write(&part, &wav)).and_then(|()| fs::rename(&part, &path)).map_err(|_| {
            let _ = fs::remove_file(&part);
            t!("core.error.soundSave")
        })?;

        let sound = CustomSound { id: format!("custom:{hex}"), name: name_of(file) };
        {
            let mut inner = self.lock();
            if inner.settings.custom_sounds.len() >= MAX {
                drop(inner);
                let _ = fs::remove_file(&path);
                return Err(t!("core.error.soundTooMany", count = MAX));
            }
            inner.settings.custom_sounds.push(sound.clone());
        }
        self.save_settings();
        self.notify();
        Ok(sound)
    }

    /// Takes a sound of the user's out of the list and deletes its file; an event that played it
    /// plays its own default again. An id that names none of them changes nothing.
    pub fn custom_sound_remove(&self, id: &str) {
        let Some(file) = crate::sound::custom_file(&self.custom_sounds_dir(), id) else {
            return;
        };
        {
            let mut inner = self.lock();
            inner.settings.custom_sounds.retain(|sound| sound.id != id);
            for (sound, default) in inner.settings.sounds.each_mut() {
                if sound == id {
                    *sound = default;
                }
            }
        }
        self.save_settings();
        let _ = fs::remove_file(file);
        self.notify();
    }
}

/// The picked file's name without its extension, its control characters out, cut to `NAME_MAX`.
fn name_of(file: &Path) -> String {
    let stem = file.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let name: String = stem.chars().filter(|c| !c.is_control()).collect::<String>().trim().chars().take(NAME_MAX).collect();
    if name.is_empty() {
        t!("settings.customSoundUnnamed")
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::core::CoreConfig;

    fn core_in(tmp: &Path) -> Arc<Core> {
        Core::new(
            CoreConfig {
                registry_dir: tmp.join("registry"),
                claude_dir: tmp.join("claude").join("projects"),
                codex_home: tmp.join("codex"),
                antigravity_home: tmp.join("antigravity"),
                settings_file: tmp.join("config").join("settings.json"),
                claude_settings: tmp.join("claude").join("settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            Arc::new(|_| {}),
        )
    }

    /// A picked file becomes a WAV of Pitwall's own in its folder, bounded in length and level;
    /// taking it out deletes only that file, puts the events that played it back on their own
    /// sound, and an id that isn't one of them (a path among them) deletes nothing.
    #[test]
    fn a_sound_added_is_kept_whole_in_its_folder_and_goes_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let picked = tmp.path().join("Ding.wav");
        fs::write(&picked, sound_file::tests::loud_stereo(8.0)).unwrap();

        let sound = core.custom_sound_add(&picked).unwrap();
        assert_eq!(sound.name, "Ding");
        // Windows takes no control character in a file's name, so the name's are dropped on a
        // path alone.
        assert_eq!(name_of(Path::new("Ding\u{7}.wav")), "Ding");
        let file = crate::sound::custom_file(&core.custom_sounds_dir(), &sound.id).unwrap();
        let wav = fs::read(&file).unwrap();
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(u16::from_le_bytes([wav[22], wav[23]]), 1, "mono");
        let rate = u32::from_le_bytes(wav[24..28].try_into().unwrap());
        let frames = (wav.len() - 44) / 2;
        assert_eq!(frames, (rate * sound_file::MAX_SECONDS) as usize, "its first seconds only");
        let peak = wav[44..].chunks(2).map(|pair| i16::from_le_bytes([pair[0], pair[1]]).unsigned_abs()).max().unwrap();
        assert!(peak <= 19_700, "no louder than Pitwall's own: {peak}");
        assert!(core.custom_sound_add(&tmp.path().join("missing.wav")).is_err());
        fs::write(tmp.path().join("noise.mp3"), b"not a sound at all").unwrap();
        assert!(core.custom_sound_add(&tmp.path().join("noise.mp3")).is_err());

        let mut settings = core.settings();
        settings.sounds.mail_new = sound.id.clone();
        settings.sounds.command_done = sound.id.clone();
        core.set_settings(settings);

        let outside = tmp.path().join("config").join("settings.json");
        for id in ["custom:../settings", "custom:../../config/settings", "custom:ABCDEF0123456789", "../settings.json"] {
            core.custom_sound_remove(id);
        }
        assert!(file.exists() && outside.exists());
        assert_eq!(core.settings().custom_sounds, vec![sound.clone()]);

        core.custom_sound_remove(&sound.id);
        let settings = core.settings();
        assert!(!file.exists() && settings.custom_sounds.is_empty());
        assert_eq!((settings.sounds.mail_new.as_str(), settings.sounds.command_done.as_str()), ("envelope", ""));
    }
}
