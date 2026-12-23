//! What the door keeps on disk, beside the settings and readable by the user alone: its own static
//! key (`phone-door.json`) and the paired phones (`phone-devices.json`). Neither is in a backup or
//! a snapshot; a file that can't be read is set aside, never written over by an empty one before
//! the user pairs again.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use pitwall_link::noise::{keypair, Keypair};
use pitwall_link::rights::{Level, Terminal};
use serde::{Deserialize, Serialize};

const KEY_FILE: &str = "phone-door.json";
const DEVICES_FILE: &str = "phone-devices.json";
/// Paired phones at most.
const DEVICES_MAX: usize = 8;

#[derive(Serialize, Deserialize)]
struct KeyFile {
    private: String,
    public: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Device {
    pub id: String,
    pub name: String,
    /// The phone's Noise static public key, base64.
    pub noise: String,
    /// The phone's act key, SubjectPublicKeyInfo DER, base64.
    pub act: String,
    pub level: String,
    pub terminal: String,
    /// Whether it may type by voice, its takes written down by this Mac's whisper (Yanıtlar and
    /// up): on until the user turns it off.
    #[serde(default = "voice_on")]
    pub voice: bool,
    pub paired_at: u64,
    pub seen: Option<u64>,
    /// Its UnifiedPush address, when it gave one (`push.set`), and the events it wants woken for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub push_events: Vec<String>,
    /// Its news key's public half, base64 (`news.set`): the key the lock screen asks
    /// `notice.recent` with, behind no biometric prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub news: Option<String>,
    /// Settings › Telefon lets it name projects on its lock screen (off until the user turns it on).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub names: bool,
}

fn voice_on() -> bool {
    true
}

#[derive(Default, Serialize, Deserialize)]
struct DevicesFile {
    devices: Vec<Device>,
}

/// A paired phone as Settings › Telefon lists it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceView {
    pub id: String,
    pub name: String,
    pub level: String,
    pub terminal: String,
    pub voice: bool,
    pub paired_at: u64,
    pub seen: Option<u64>,
    pub connected: bool,
    /// Tabs it watches now.
    pub watching: Vec<u64>,
    /// Its act key's fingerprint (hex of the first bytes of its SHA-256).
    pub key: String,
    /// It gave an address to be woken at (never the address itself), and for which events.
    pub wake: bool,
    pub wake_events: Vec<String>,
    /// It gave a news key, and Settings lets it name projects on its lock screen.
    pub news: bool,
    pub names: bool,
}

pub(super) struct Store {
    dir: PathBuf,
    key: Keypair,
    devices: Vec<Device>,
    /// The key is in its file (a new one is written once the door is on, `keep`).
    saved: bool,
    /// The files were written by this run, so they are known to be the user's alone (Windows,
    /// where one put there otherwise takes its folder's access list; `keep`).
    guarded: bool,
    /// A file is there and couldn't be read: nothing is written over it and the door stays shut
    /// until it can (`keep` reads it again).
    unread: bool,
}

/// What file `path` holds, none when there is no such file.
fn read(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Writes `bytes` to `path` readable by the user alone, through a file beside it.
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    // A name of its own, made new (never one that was there, nor a link): its mode is ours.
    let temp = path.with_extension(format!("json.{}.tmp", pitwall_link::hex(&pitwall_link::random32()[..6])));
    let written = write_new(&temp, path, bytes);
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written
}

/// `write_private`'s file: made new at `temp`, readable by the user alone, then put in `path`'s place.
fn write_new(temp: &Path, path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    // On Windows a file takes its folder's access list, so this one is made with its own.
    #[cfg(windows)]
    let mut file = super::private_win::create_private(temp).map_err(|error| error.to_string())?;
    #[cfg(not(windows))]
    let mut file = {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(temp).map_err(|error| error.to_string())?
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600)).map_err(|error| error.to_string())?;
    }
    file.write_all(bytes).map_err(|error| error.to_string())?;
    file.sync_all().map_err(|error| error.to_string())?;
    drop(file);
    fs::rename(temp, path).map_err(|error| error.to_string())
}

/// A file that didn't parse is moved aside, so the next write doesn't lose what it held.
fn set_aside(path: &Path) {
    let aside = path.with_extension(format!("json.bad-{}", super::now_ms()));
    let _ = fs::rename(path, aside);
}

impl Store {
    pub fn load(dir: &Path) -> Store {
        let key_path = dir.join(KEY_FILE);
        let devices_path = dir.join(DEVICES_FILE);
        let (Ok(key_file), Ok(devices_file)) = (read(&key_path), read(&devices_path)) else {
            return Store { dir: dir.to_path_buf(), key: keypair().expect("a key pair"), devices: Vec::new(), saved: false, guarded: false, unread: true };
        };
        let key = match key_file.map(|bytes| serde_json::from_slice::<KeyFile>(&bytes)) {
            Some(Ok(file)) => {
                let private = pitwall_link::unb64(&file.private).and_then(|bytes| <[u8; 32]>::try_from(bytes).ok());
                let public = pitwall_link::unb64(&file.public).and_then(|bytes| <[u8; 32]>::try_from(bytes).ok());
                match (private, public) {
                    (Some(private), Some(public)) => Some(Keypair { private, public }),
                    _ => {
                        set_aside(&key_path);
                        None
                    }
                }
            }
            Some(Err(_)) => {
                set_aside(&key_path);
                None
            }
            None => None,
        };
        let devices = match devices_file.map(|bytes| serde_json::from_slice::<DevicesFile>(&bytes)) {
            Some(Ok(file)) => file.devices,
            Some(Err(_)) => {
                set_aside(&devices_path);
                Vec::new()
            }
            None => Vec::new(),
        };
        let mut store = Store { dir: dir.to_path_buf(), key: key.clone().unwrap_or_else(|| keypair().expect("a key pair")), devices, saved: key.is_some(), guarded: false, unread: false };
        if key.is_none() && !store.devices.is_empty() {
            // A new key: phones paired with an old one can't come in any more.
            store.devices.clear();
            let _ = store.save_devices();
        }
        store
    }

    /// Writes a new key into its file, once: nothing is written while the door was never on.
    /// Whether the door may open: never while a file of its can't be read, and on Windows only
    /// once both were written anew since the door was last shut (`shut`) with an access list of
    /// their own, since one that came there otherwise (a copy put back) may be read by others.
    pub fn keep(&mut self) -> bool {
        if self.unread {
            *self = Store::load(&self.dir);
            if self.unread {
                return false;
            }
        }
        if cfg!(windows) && !self.guarded {
            self.guarded = self.save_key().is_ok() && self.save_devices().is_ok();
            self.saved |= self.guarded;
            return self.guarded;
        }
        if !self.saved && self.save_key().is_ok() {
            self.saved = true;
        }
        true
    }

    /// The door shut: its files are looked after anew before it opens again.
    pub fn shut(&mut self) {
        self.guarded = false;
    }

    fn save_key(&self) -> Result<(), String> {
        if self.unread {
            return Err("unread".into());
        }
        let _ = fs::create_dir_all(&self.dir);
        let file = KeyFile { private: pitwall_link::b64(&self.key.private), public: pitwall_link::b64(&self.key.public) };
        write_private(&self.dir.join(KEY_FILE), &serde_json::to_vec(&file).map_err(|error| error.to_string())?)
    }

    fn save_devices(&self) -> Result<(), String> {
        self.write_devices(&self.devices)
    }

    fn write_devices(&self, devices: &[Device]) -> Result<(), String> {
        if self.unread {
            return Err("unread".into());
        }
        let _ = fs::create_dir_all(&self.dir);
        let file = DevicesFile { devices: devices.to_vec() };
        write_private(&self.dir.join(DEVICES_FILE), &serde_json::to_vec_pretty(&file).map_err(|error| error.to_string())?)
    }

    pub fn key(&self) -> &Keypair {
        &self.key
    }

    pub fn device(&self, id: &str) -> Option<&Device> {
        self.devices.iter().find(|device| device.id == id)
    }

    /// The paired phone whose Noise key is `key`.
    pub fn by_noise(&self, key: &[u8; 32]) -> Option<&Device> {
        let key = pitwall_link::b64(key);
        self.devices.iter().find(|device| device.noise == key)
    }

    /// The paired phone whose news key is `key`.
    pub fn by_news(&self, key: &[u8; 32]) -> Option<&Device> {
        let key = pitwall_link::b64(key);
        self.devices.iter().find(|device| device.news.as_deref() == Some(key.as_str()))
    }

    pub fn add(&mut self, name: &str, noise: &[u8; 32], act: &[u8], level: Level, terminal: Terminal) -> Result<Device, String> {
        let noise = pitwall_link::b64(noise);
        // A key some phone gave for its news line is never a daily key, as `set_news` holds the
        // other way round: the news line must never open the daily one's door.
        if self.devices.iter().any(|device| device.news.as_deref() == Some(noise.as_str())) {
            return Err("bad".into());
        }
        if self.devices.iter().filter(|device| device.noise != noise).count() >= DEVICES_MAX {
            return Err("full".into());
        }
        // No phone is paired with a key that isn't in its file.
        if !self.keep() || !self.saved {
            return Err("key".into());
        }
        // The same phone paired again takes its old place. The list is written first and held
        // only once it is: a pairing that couldn't be written lets nothing in.
        let mut devices: Vec<Device> = self.devices.iter().filter(|device| device.noise != noise).cloned().collect();
        let level_word = serde_json::to_value(level).ok().and_then(|value| value.as_str().map(str::to_string)).unwrap_or_else(|| "watch".into());
        let terminal_word = serde_json::to_value(terminal.under(level)).ok().and_then(|value| value.as_str().map(str::to_string)).unwrap_or_else(|| "off".into());
        let device = Device {
            id: pitwall_link::hex(&pitwall_link::random32()[..8]),
            name: clean_name(name),
            noise,
            act: pitwall_link::b64(act),
            level: level_word,
            terminal: terminal_word,
            voice: true,
            paired_at: super::now_ms(),
            seen: None,
            push: None,
            push_events: Vec::new(),
            news: None,
            names: false,
        };
        devices.push(device.clone());
        self.write_devices(&devices)?;
        self.devices = devices;
        Ok(device)
    }

    pub fn set(&mut self, id: &str, level: Option<Level>, terminal: Option<Terminal>, name: Option<&str>) -> Result<(), String> {
        // Written first, held once it is.
        let mut devices = self.devices.clone();
        let device = devices.iter_mut().find(|device| device.id == id).ok_or("gone")?;
        let word = |value: serde_json::Value| value.as_str().map(str::to_string).unwrap_or_default();
        if let Some(level) = level {
            device.level = word(serde_json::to_value(level).unwrap_or_default());
        }
        let level = Level::parse(&device.level).unwrap_or_default();
        let terminal = terminal.unwrap_or_else(|| Terminal::parse(&device.terminal).unwrap_or_default());
        device.terminal = word(serde_json::to_value(terminal.under(level)).unwrap_or_default());
        if let Some(name) = name {
            device.name = clean_name(name);
        }
        self.write_devices(&devices)?;
        self.devices = devices;
        Ok(())
    }

    pub fn set_voice(&mut self, id: &str, on: bool) -> Result<(), String> {
        // Written first, held once it is, as `set` is.
        let mut devices = self.devices.clone();
        devices.iter_mut().find(|device| device.id == id).ok_or("gone")?.voice = on;
        self.write_devices(&devices)?;
        self.devices = devices;
        Ok(())
    }

    pub fn seen(&mut self, id: &str) {
        if let Some(device) = self.devices.iter_mut().find(|device| device.id == id) {
            device.seen = Some(super::now_ms());
            let _ = self.save_devices();
        }
    }

    pub fn set_push(&mut self, id: &str, endpoint: Option<String>, events: Vec<String>) -> Result<(), String> {
        // Written first, held once it is, as `set` is.
        let mut devices = self.devices.clone();
        let device = devices.iter_mut().find(|device| device.id == id).ok_or("gone")?;
        device.push = endpoint;
        device.push_events = events;
        self.write_devices(&devices)?;
        self.devices = devices;
        Ok(())
    }

    /// A wake's address answered that it is gone (404, 410): dropped, unless the phone gave
    /// another meanwhile.
    pub fn drop_push(&mut self, id: &str, endpoint: &str) -> Result<(), String> {
        let mut devices = self.devices.clone();
        let Some(device) = devices.iter_mut().find(|device| device.id == id && device.push.as_deref() == Some(endpoint)) else {
            return Ok(());
        };
        device.push = None;
        self.write_devices(&devices)?;
        self.devices = devices;
        Ok(())
    }

    /// The phone's news key (`news.set`), or none to forget it. A key that is any phone's Noise
    /// key, or another phone's news key, is refused: the news line must never be a daily one's.
    pub fn set_news(&mut self, id: &str, key: Option<&[u8; 32]>) -> Result<(), String> {
        let key = key.map(|key| pitwall_link::b64(key));
        if let Some(key) = &key {
            if self.devices.iter().any(|device| &device.noise == key || (device.id != id && device.news.as_ref() == Some(key))) {
                return Err("bad".into());
            }
        }
        let mut devices = self.devices.clone();
        let device = devices.iter_mut().find(|device| device.id == id).ok_or("gone")?;
        device.news = key;
        self.write_devices(&devices)?;
        self.devices = devices;
        Ok(())
    }

    /// Settings › Telefon's "Kilit ekranında proje adı" for phone `id`.
    pub fn set_names(&mut self, id: &str, on: bool) -> Result<(), String> {
        let mut devices = self.devices.clone();
        let device = devices.iter_mut().find(|device| device.id == id).ok_or("gone")?;
        device.names = on;
        self.write_devices(&devices)?;
        self.devices = devices;
        Ok(())
    }

    /// The paired phones, for a wake or a notice to look through.
    pub fn devices(&self) -> &[Device] {
        &self.devices
    }

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        // Out of memory whatever the disk says: a phone the user removed is let in by nothing
        // while this Pitwall runs, and a failed write is told, so the user can remove it again.
        self.devices.retain(|device| device.id != id);
        self.save_devices()
    }

    pub fn rekey(&mut self) -> Result<(), String> {
        let key = keypair().map_err(|error| error.to_string())?;
        // The phones go first, in memory whatever the disk says, so none comes back with the old key.
        self.devices.clear();
        self.save_devices()?;
        self.key = key;
        self.saved = false;
        self.guarded = false;
        self.save_key()?;
        self.saved = true;
        Ok(())
    }

    pub fn views(&self, connected: &HashMap<String, Vec<u64>>) -> Vec<DeviceView> {
        use sha2::{Digest, Sha256};
        self.devices
            .iter()
            .map(|device| DeviceView {
                id: device.id.clone(),
                name: device.name.clone(),
                level: device.level.clone(),
                terminal: device.terminal.clone(),
                voice: device.voice,
                paired_at: device.paired_at,
                seen: device.seen,
                connected: connected.contains_key(&device.id),
                watching: connected.get(&device.id).cloned().unwrap_or_default(),
                key: pitwall_link::hex(&Sha256::digest(pitwall_link::unb64(&device.act).unwrap_or_default())[..4]),
                wake: device.push.is_some(),
                wake_events: if device.push.is_some() { device.push_events.clone() } else { Vec::new() },
                news: device.news.is_some(),
                names: device.names,
            })
            .collect()
    }
}

/// A phone's name as it gave it, held to one short line of letters it can show.
fn clean_name(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let name = name.trim();
    let name: String = name.chars().take(40).collect();
    if name.is_empty() {
        "Telefon".into()
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_key_and_devices_private_and_across_loads() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::load(dir.path());
        let key = store.key().public;
        let device = store.add("Pixel\u{7}  9", &[3u8; 32], b"act", Level::Answer, Terminal::Write).unwrap();
        assert_eq!(device.name, "Pixel  9");
        // Writing needs Yönetir: an answering phone watches at most.
        assert_eq!(device.terminal, "watch");
        let again = Store::load(dir.path());
        assert_eq!(again.key().public, key);
        assert_eq!(again.by_noise(&[3u8; 32]).map(|found| found.id.clone()), Some(device.id.clone()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for file in [KEY_FILE, DEVICES_FILE] {
                let mode = fs::metadata(dir.path().join(file)).unwrap().permissions().mode() & 0o777;
                assert_eq!(mode, 0o600, "{file}");
            }
        }
        // A news key is no Noise key, nor another phone's news key; a late "gone" for an address
        // the phone replaced meanwhile drops nothing.
        let other = store.add("Other", &[4u8; 32], b"act2", Level::Watch, Terminal::Off).unwrap();
        assert_eq!(store.set_news(&device.id, Some(&[3u8; 32])), Err("bad".into()));
        assert_eq!(store.set_news(&device.id, Some(&[4u8; 32])), Err("bad".into()));
        store.set_news(&other.id, Some(&[9u8; 32])).unwrap();
        assert_eq!(store.set_news(&device.id, Some(&[9u8; 32])), Err("bad".into()));
        store.set_news(&device.id, Some(&[8u8; 32])).unwrap();
        assert_eq!(store.by_news(&[8u8; 32]).map(|found| found.id.clone()), Some(device.id.clone()));
        // Nor the other way round: a phone's news key is never paired as a daily key (Codex's
        // final review, H6).
        assert_eq!(store.add("Third", &[8u8; 32], b"act3", Level::Manage, Terminal::Write).map(|found| found.id), Err("bad".into()));
        assert!(store.by_noise(&[8u8; 32]).is_none());
        store.set_push(&device.id, Some("https://push.example/new".into()), vec!["asked".into()]).unwrap();
        store.drop_push(&device.id, "https://push.example/old").unwrap();
        assert_eq!(store.device(&device.id).unwrap().push.as_deref(), Some("https://push.example/new"));
        store.drop_push(&device.id, "https://push.example/new").unwrap();
        assert!(store.device(&device.id).unwrap().push.is_none());
        // A broken devices file is set aside, not lost.
        fs::write(dir.path().join(DEVICES_FILE), b"{nope").unwrap();
        let broken = Store::load(dir.path());
        assert!(broken.by_noise(&[3u8; 32]).is_none());
        assert!(fs::read_dir(dir.path()).unwrap().any(|entry| entry.unwrap().file_name().to_string_lossy().contains("bad-")));
    }

    /// A file that is there and can't be read (locked by another program, on Windows) is no missing
    /// one: nothing is written over it and the door stays shut, until it can be read again.
    #[test]
    fn a_file_that_cant_be_read_is_never_written_over() {
        for name in [KEY_FILE, DEVICES_FILE] {
            let tmp = tempfile::tempdir().unwrap();
            let mut store = Store::load(tmp.path());
            assert!(store.keep());
            store.add("Phone", &[7; 32], b"act", Level::Watch, Terminal::Off).unwrap();
            let public = store.key().public;
            // A folder in its place: there, and no read of it works.
            let (path, away) = (tmp.path().join(name), tmp.path().join("away"));
            fs::rename(&path, &away).unwrap();
            fs::create_dir(&path).unwrap();
            let mut store = Store::load(tmp.path());
            assert!(!store.keep(), "the door opened without its {name}");
            assert!(store.add("Other", &[8; 32], b"act", Level::Watch, Terminal::Off).is_err());
            fs::remove_dir(&path).unwrap();
            fs::rename(&away, &path).unwrap();
            assert!(store.keep());
            assert_eq!((store.key().public, store.by_noise(&[7; 32]).is_some()), (public, true));
        }
    }
}
