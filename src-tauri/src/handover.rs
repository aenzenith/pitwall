//! A switch between the installed app and a dev build (`npm run tauri dev`), which share the
//! bundle id, the settings folder and the single-instance lock: the Pitwall that starts asks the
//! one that runs to hand its sessions over and go (`ask`), before the single-instance check would
//! send it away; the one that runs hears that (`listen`) on a socket of its own beside the
//! holders' metas (or in the private runtime folder for a long path), once the secret in
//! `hold/app.json` (the user's alone, written at each start and removed at the end) is shown.
//! It goes as a restart for an update goes (`go`): its tabs' holders take the hand-over and run
//! on (`Core::hand_over_sessions`), what
//! is open is written down for the next start (`Core::save_restore`), and the Pitwall that asked
//! takes them back as it starts (`Core::reattach_holders`, `Core::restore`). Files the Files
//! window holds unsaved are asked about first (`unsaved::hand_over`); a Cancel there keeps it
//! running, and the one that asked then goes to it as a second start always did.
//!
//! Only another binary asks, the installed app for a dev build or the other way round: the same
//! one started again goes to the running one as it always did. macOS and Linux only.

use std::path::{Path, PathBuf};

#[cfg(unix)]
use serde::{Deserialize, Serialize};
use tauri::AppHandle;
#[cfg(unix)]
use tauri::{Manager, Runtime};

#[cfg(unix)]
use crate::{AppState, MAIN};

/// The record's version for a hand-over: no update's, so that no "updated" notification says
/// what was put back.
#[cfg(unix)]
const HANDED_OVER: &str = "handover";
/// The app's identifier (`tauri.conf.json`): its settings folder's name.
const IDENTIFIER: &str = "com.aenzenith.pitwall";

/// The running Pitwall, as it writes itself down for another one to ask.
#[cfg(unix)]
#[derive(Serialize, Deserialize)]
struct Running {
    pid: u32,
    /// Its process's identity (`pitwall_hold::meta::stamp`): a pid used again is no Pitwall.
    stamp: String,
    /// Its executable, links followed.
    exe: String,
    socket: String,
    /// 64 hex digits, shown by whoever asks.
    token: String,
}

/// The settings' folder, as Tauri's `app_config_dir` names it, before there is an app to ask.
pub fn config_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|config| config.join(IDENTIFIER))
}

/// Hands the sessions over and goes: as a restart for an update, its tabs' holders run on and
/// what is open is written down for the Pitwall that starts.
#[cfg(unix)]
pub fn go<R: Runtime>(app: &AppHandle<R>) {
    if let Some(state) = app.try_state::<AppState>() {
        state.core.hand_over_sessions();
        let window = app.get_webview_window(MAIN).is_some_and(|main| main.is_visible().unwrap_or(false));
        if let Err(error) = state.core.save_restore(HANDED_OVER, window) {
            eprintln!("[pitwall] handover: nothing will be restored: {error}");
        }
    }
    app.exit(0);
}

#[cfg(unix)]
mod unix {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::Path;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use tauri::AppHandle;

    use super::Running;

    const FILE: &str = "app.json";
    /// Setup may not have published the endpoint yet after acquiring the singleton.
    const STARTING: Duration = Duration::from_secs(3);
    /// A Pitwall younger than this may still be starting (its holders reattached and what was
    /// open put back before it listens): it is waited for until it is this old. One older that
    /// doesn't listen never will (a Pitwall from before hand-overs).
    const STARTED_WITHIN: Duration = Duration::from_secs(30);
    /// How long either end waits for the other to speak.
    const TALK: Duration = Duration::from_secs(2);
    /// How long a runner that said bye is given to be gone (`wait_gone`): its quit lets the
    /// holders go and stops its servers, seconds at most.
    const GONE_WAIT: Duration = Duration::from_secs(60);

    fn own_exe() -> Option<String> {
        std::env::current_exe().ok()?.canonicalize().ok()?.into_os_string().into_string().ok()
    }

    fn alive(running: &Running) -> bool {
        pitwall_hold::meta::stamp(running.pid).map_or(true, |stamp| stamp.as_deref() == Some(running.stamp.as_str()))
    }

    /// Keep the reader across replies because one read may contain both the prompt and refusal.
    fn line(reader: &mut impl BufRead) -> Option<String> {
        let mut line = String::new();
        match reader.take(256).read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) if line.ends_with('\n') => Some(line.trim().to_string()),
            Ok(_) => None,
        }
    }

    /// Once committed, leaving before the old process ends could strand its sessions. One whose
    /// exit hangs, or that can't be told gone, is waited for `GONE_WAIT` at most: this one goes on
    /// then, and the single instance's rule hands its start to that one, as before a handover.
    fn wait_gone(running: &Running) {
        let until = Instant::now() + GONE_WAIT;
        while alive(running) {
            if Instant::now() >= until {
                eprintln!("[pitwall] the Pitwall handing over didn't end in time");
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// How long the youngest Pitwall of another binary has run, if one runs.
    fn starting_elsewhere() -> Option<Duration> {
        let exe = own_exe()?;
        let name = Path::new(&exe).file_name().and_then(|name| name.to_str())?;
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

        let mut system = System::new();
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_exe(UpdateKind::Always).without_tasks());
        system
            .processes()
            .iter()
            .filter(|(pid, process)| {
                pid.as_u32() != std::process::id() && process.exe().is_some_and(|path| {
                    path.file_name().and_then(|name| name.to_str()).is_some_and(|other| other.eq_ignore_ascii_case(name))
                        && path.canonicalize().is_ok_and(|path| path != Path::new(&exe))
                })
            })
            .map(|(_, process)| Duration::from_secs(process.run_time()))
            .min()
    }

    fn connect(dir: &Path) -> Option<(Running, UnixStream)> {
        let bytes = std::fs::read(dir.join(FILE)).ok()?;
        let running = serde_json::from_slice::<Running>(&bytes).ok()?;
        if running.pid == std::process::id() || !alive(&running) || own_exe().as_deref() == Some(running.exe.as_str()) {
            return None;
        }
        // Validate the actual endpoint against the holder's private short-path rule.
        if running.socket != pitwall_hold::launch::endpoint_for(dir, "app").ok()? {
            return None;
        }
        let stream = UnixStream::connect(&running.socket).ok()?;
        Some((running, stream))
    }

    pub fn ask(config: &Path) {
        let dir = config.join("hold");
        let mut connected = connect(&dir);
        if let Some(age) = connected.is_none().then(starting_elsewhere).flatten() {
            let until = Instant::now() + STARTING.max(STARTED_WITHIN.saturating_sub(age));
            while connected.is_none() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(100));
                connected = connect(&dir);
            }
        }
        let Some((running, mut stream)) = connected else {
            return;
        };
        let _ = stream.set_read_timeout(Some(TALK));
        let _ = stream.set_write_timeout(Some(TALK));
        if stream.write_all(format!("{}\n", running.token).as_bytes()).is_err() {
            return;
        }
        let mut reader = BufReader::new(stream);
        let mut reply = line(&mut reader);
        if reply.as_deref() == Some("ask") {
            // A user's prompt has no deadline; the runner still needs confirmation to quit.
            if reader.get_ref().set_read_timeout(None).is_err() {
                return;
            }
            reply = line(&mut reader);
        }
        if reply.as_deref() == Some("ok") {
            // The runner says it took the go before it goes, and only then is it waited for. Its
            // answer is waited for as long as it takes: a bye (it took the go and goes) or the line
            // closing (it heard no go, or couldn't say bye, and runs on). A deadline would leave
            // that unknown, and a runner still on its way out would send this one away too.
            if reader.get_ref().set_read_timeout(None).is_err() || reader.get_mut().write_all(b"go\n").is_err() {
                return;
            }
            if line(&mut reader).as_deref() == Some("bye") {
                wait_gone(&running);
            }
        }
    }

    /// The asker's go, within `TALK` of the ok (a user's answer came before it, not within it);
    /// once taken, the runner says so and goes, only once its bye went.
    fn confirmed(reader: &mut BufReader<UnixStream>) -> bool {
        let go = reader.get_ref().set_read_timeout(Some(TALK)).is_ok()
            && reader.get_mut().write_all(b"ok\n").is_ok() && line(reader).as_deref() == Some("go");
        // A bye that can't go means the asker left: it would start before this one is gone and be
        // sent away by it, so this one stays.
        go && reader.get_mut().write_all(b"bye\n").is_ok()
    }

    pub fn listen(app: &AppHandle, config: &Path) {
        let dir = config.join("hold");
        if pitwall_hold::meta::ensure_dir(&dir).is_err() {
            return;
        }
        let Ok(endpoint) = pitwall_hold::launch::endpoint_for(&dir, "app") else {
            return;
        };
        let socket = Path::new(&endpoint);
        // One a Pitwall that ended without its clean-up left: this one runs alone now.
        let _ = std::fs::remove_file(socket);
        let Ok(listener) = UnixListener::bind(socket) else {
            return;
        };
        let _ = std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600));
        let (Some(exe), Ok(Some(stamp)), Some(path)) = (own_exe(), pitwall_hold::meta::stamp(std::process::id()), socket.to_str()) else {
            return;
        };
        let token = pitwall_hold::auth::hex(&pitwall_hold::auth::random(32));
        let running = Running { pid: std::process::id(), stamp, exe, socket: path.to_string(), token: token.clone() };
        let Ok(json) = serde_json::to_string(&running) else {
            return;
        };
        if crate::core::write_private(&dir.join(FILE), &json).is_err() {
            return;
        }
        let app = app.clone();
        let _ = std::thread::Builder::new().name("handover".into()).spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else {
                    continue;
                };
                let _ = stream.set_read_timeout(Some(TALK));
                let _ = stream.set_write_timeout(Some(TALK));
                let mut reader = BufReader::new(stream);
                // A wrong secret is answered with nothing.
                if !line(&mut reader).is_some_and(|secret| pitwall_hold::auth::same(secret.as_bytes(), token.as_bytes())) {
                    continue;
                }
                let (asked, answer) = mpsc::channel();
                let go = if crate::unsaved::hand_over(&app, asked) {
                    true
                } else {
                    let _ = reader.get_mut().write_all(b"ask\n");
                    answer.recv().unwrap_or(false)
                };
                if go {
                    if confirmed(&mut reader) {
                        super::go(&app);
                        return;
                    }
                } else {
                    let _ = reader.get_mut().write_all(b"no\n");
                }
            }
        });
    }

    pub fn forget(config: &Path) {
        let dir = config.join("hold");
        let running = std::fs::read(dir.join(FILE)).ok().and_then(|bytes| serde_json::from_slice::<Running>(&bytes).ok());
        if let Some(running) = running.filter(|running| running.pid == std::process::id()) {
            let _ = std::fs::remove_file(dir.join(FILE));
            if pitwall_hold::launch::endpoint_for(&dir, "app").is_ok_and(|socket| socket == running.socket) {
                let _ = std::fs::remove_file(&running.socket);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// A late approval must never close the runner after the asker has left.
        #[test]
        fn handover_requires_the_askers_confirmation() {
            let (runner, asker) = UnixStream::pair().unwrap();
            drop(asker);
            assert!(!confirmed(&mut BufReader::new(runner)));

            for confirmation in [None, Some(b"go".as_slice()), Some(b"go\n".as_slice())] {
                let (runner, asker) = UnixStream::pair().unwrap();
                let runner = std::thread::spawn(move || confirmed(&mut BufReader::new(runner)));
                let mut asker = BufReader::new(asker);
                assert_eq!(line(&mut asker).as_deref(), Some("ok"));
                if let Some(bytes) = confirmation {
                    asker.get_mut().write_all(bytes).unwrap();
                }
                let go = confirmation == Some(b"go\n".as_slice());
                if go {
                    // The runner goes only once its bye reached the asker, which waits for it.
                    assert_eq!(line(&mut asker).as_deref(), Some("bye"));
                }
                drop(asker);
                assert_eq!(runner.join().unwrap(), go);
            }
        }
    }
}

/// At a start, before anything of the app: another binary's Pitwall that runs is asked to hand
/// its sessions over and go, and waited for. Nothing happens when none runs, it is this very
/// binary, or it doesn't answer as one.
pub fn ask(config: &Path) {
    #[cfg(unix)]
    unix::ask(config);
    #[cfg(not(unix))]
    let _ = config;
}

/// Listens for another Pitwall's ask (`ask`), and writes down how to reach this one.
pub fn listen(app: &AppHandle, config: &Path) {
    #[cfg(unix)]
    unix::listen(app, config);
    #[cfg(not(unix))]
    let _ = (app, config);
}

/// At the end: this Pitwall's note and socket go, while they are still its own.
pub fn forget(config: &Path) {
    #[cfg(unix)]
    unix::forget(config);
    #[cfg(not(unix))]
    let _ = config;
}
