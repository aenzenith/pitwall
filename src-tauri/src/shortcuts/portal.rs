//! The global shortcuts under Wayland, where no app hears a key meant for another: the desktop
//! hears them and tells Pitwall, through its portal (`org.freedesktop.portal.GlobalShortcuts`,
//! which GNOME 48 and later, KDE Plasma 6 and others have). The keys are the desktop's to give:
//! Pitwall's are a suggestion, the user says yes, no or other keys in the desktop's own dialog, and
//! changes them later in the desktop's settings. Settings shows what the desktop gave (`view`).
//!
//! One thread talks to the portal, over a D-Bus line of its own, from the first time a shortcut is
//! asked for. A portal gives a session's shortcuts once, so a change (one turned on or off) is a
//! new session with those that are on; the desktop asks the user only about one it doesn't know. A
//! no turns that one's switch off in Settings, so it is asked once and not at every start. Where
//! there is no such portal, or it turns Pitwall away without asking (an app it can't name), the
//! shortcuts go the way they did before (`super::System`, XWayland's).

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, Runtime};
use zbus::blocking::{Connection, MessageIterator, Proxy};
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
use zbus::{MatchRule, Message};

use super::{resume_with, wanted, System, Which, ALL, HELD};
use crate::core::Core;
use crate::desk::Shortcuts;
use crate::i18n::t;
use crate::AppState;

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";
const SESSION: &str = "org.freedesktop.portal.Session";

/// Switches flipped together, and a switch the core stores right after it asked, are one change.
const SETTLE: Duration = Duration::from_millis(200);
/// A session is made without asking the user: an answer that takes longer never comes.
const PROMPT: Duration = Duration::from_secs(20);
/// No one answers a dialog sooner than this.
const ANSWERED: Duration = Duration::from_millis(700);

/// The name the portal knows `which` by, kept by the desktop with the keys it gave (never to be
/// changed), and what it is for, as the desktop's dialog says it.
fn named(which: Which) -> (&'static str, String) {
    match which {
        Which::Switcher => ("quick-switcher", t!("shortcut.portal.switcher")),
        Which::Tower => ("mini-tower", t!("shortcut.portal.tower")),
        Which::Waiting => ("open-waiting", t!("shortcut.portal.waiting")),
    }
}

/// The desktop said no to `which`: its switch goes off.
fn turn_off(core: &Core, which: Which) {
    match which {
        Which::Switcher => core.shortcut_off(),
        Which::Tower => drop(core.set_tower_option("shortcut", false)),
        Which::Waiting => core.set_waiting_shortcut(false, None),
    }
}

/// The keys suggested for each that is on, by its place in `ALL`.
type Wants = [Option<String>; ALL.len()];

/// What the thread hears.
enum Word {
    /// What is wanted changed (`WANTS`).
    Wants,
    /// A signal of the portal's.
    Signal(Message),
    /// The portal went, or came back: whatever it gave is gone.
    Gone,
}

/// Everything wanted now.
static WANTS: Mutex<Wants> = Mutex::new([const { None }; ALL.len()]);
/// The thread's ear, once it runs.
static EAR: Mutex<Option<Sender<Word>>> = Mutex::new(None);
/// There is no portal to ask (known once the thread asked).
static NONE: AtomicBool = AtomicBool::new(false);
static VIEW: Mutex<Option<Shortcuts>> = Mutex::new(None);

fn locked<T>(of: &'static Mutex<T>) -> MutexGuard<'static, T> {
    of.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The shortcuts are the portal's: under Wayland, until it is known to have none.
pub fn has_them() -> bool {
    crate::desk::wayland() && !NONE.load(Ordering::Relaxed)
}

/// How they stand, for Settings.
pub fn view() -> Shortcuts {
    locked(&VIEW).clone().unwrap_or(Shortcuts { portal: has_them(), ..Shortcuts::default() })
}

fn show<R: Runtime>(app: &AppHandle<R>, view: Shortcuts) {
    let mut shown = locked(&VIEW);
    if shown.as_ref() != Some(&view) {
        *shown = Some(view);
        drop(shown);
        let _ = app.emit("desk", ());
    }
}

/// `which` is wanted, with these keys suggested, or no more. The desktop may ask the user.
pub fn want<R: Runtime>(app: &AppHandle<R>, which: Which, keys: Option<String>) {
    locked(&WANTS)[which as usize] = keys;
    wake(app);
}

/// All as Settings has them. None before the first run's steps are over: the desktop's dialog would
/// come up over them, for a switch the user hasn't seen yet. The thread starts all the same, so that
/// those steps know whether there is a portal: with nothing wanted, `bind` asks for nothing.
pub fn resume<R: Runtime>(app: &AppHandle<R>, core: &Core) {
    let settings = core.settings();
    if settings.onboarded {
        let mut wants = locked(&WANTS);
        for which in ALL {
            let (on, keys) = wanted(&settings, which);
            wants[which as usize] = on.then(|| keys.to_string());
        }
    }
    wake(app);
}

fn wake<R: Runtime>(app: &AppHandle<R>) {
    let mut ear = locked(&EAR);
    if ear.as_ref().is_some_and(|ear| ear.send(Word::Wants).is_ok()) {
        return;
    }
    let (say, words) = channel();
    let _ = say.send(Word::Wants);
    *ear = Some(say.clone());
    drop(ear);
    let app = app.clone();
    thread::spawn(move || {
        if let Err(_error) = Line::open(&app, say, words).and_then(|mut line| line.follow()) {
            #[cfg(debug_assertions)]
            eprintln!("[pitwall] no shortcuts from the portal: {_error:?}");
        }
        // None to ask: they go XWayland's way, as they did before there was a portal.
        NONE.store(true, Ordering::Relaxed);
        show(&app, Shortcuts::default());
        if let Some(state) = app.try_state::<AppState>() {
            resume_with(&System(&app), &HELD, &state.core);
        }
    });
}

/// Why nothing more is asked of the portal.
#[derive(Debug)]
enum Lost {
    Bus(#[allow(dead_code)] zbus::Error),
    /// It turned Pitwall away without asking anyone.
    Refused,
    /// The app is on its way out.
    Over,
}

impl From<zbus::Error> for Lost {
    fn from(error: zbus::Error) -> Self {
        Self::Bus(error)
    }
}

/// What came of a request.
enum Answer {
    Yes(HashMap<String, OwnedValue>),
    /// The user closed the dialog or said no.
    No,
    /// It ended some other way, or no answer came in time.
    Failed,
    /// The portal went meanwhile.
    Gone,
}

/// The thread's line to the portal.
struct Line<'a, R: Runtime> {
    app: &'a AppHandle<R>,
    bus: Connection,
    portal: Proxy<'static>,
    words: Receiver<Word>,
    /// The session whose shortcuts are heard, and those it has.
    session: Option<OwnedObjectPath>,
    bound: [bool; ALL.len()],
}

impl<'a, R: Runtime> Line<'a, R> {
    fn open(app: &'a AppHandle<R>, say: Sender<Word>, words: Receiver<Word>) -> Result<Self, Lost> {
        let bus = Connection::session()?;
        name_the_app(&bus);
        let portal = Proxy::new(&bus, PORTAL, PATH, SHORTCUTS)?;
        // A property only a portal with a desktop behind it answers; it starts the portal, too.
        let _version: u32 = portal.get_property("version")?;

        let signals = MatchRule::builder().msg_type(zbus::message::Type::Signal).sender(PORTAL)?.build();
        let gone = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender("org.freedesktop.DBus")?
            .member("NameOwnerChanged")?
            .add_arg(PORTAL)?
            .build();
        for (rule, all) in [(signals, true), (gone, false)] {
            let heard = MessageIterator::for_match_rule(rule, &bus, None)?;
            let say = say.clone();
            thread::spawn(move || {
                for message in heard.flatten() {
                    if say.send(if all { Word::Signal(message) } else { Word::Gone }).is_err() {
                        return;
                    }
                }
            });
        }
        Ok(Self { app, bus, portal, words, session: None, bound: [false; ALL.len()] })
    }

    fn core(&self) -> Option<tauri::State<'_, AppState>> {
        self.app.try_state::<AppState>()
    }

    fn follow(&mut self) -> Result<(), Lost> {
        let mut changed = false;
        loop {
            let word = if changed {
                match self.words.recv_timeout(SETTLE) {
                    Ok(word) => Some(word),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return Err(Lost::Over),
                }
            } else {
                Some(self.words.recv().map_err(|_| Lost::Over)?)
            };
            match word {
                Some(Word::Wants) => changed = true,
                Some(Word::Gone) => {
                    self.forget();
                    changed = true;
                }
                Some(Word::Signal(message)) => self.heard(&message),
                None => {
                    changed = false;
                    self.bind()?;
                }
            }
        }
    }

    /// The session is no more: nothing of it is heard.
    fn forget(&mut self) {
        self.session = None;
        self.bound = [false; ALL.len()];
    }

    /// Asks for exactly those wanted, when that isn't what the session has.
    fn bind(&mut self) -> Result<(), Lost> {
        let wants = locked(&WANTS).clone();
        if wants.each_ref().map(Option::is_some) == self.bound {
            return Ok(());
        }
        let before = self.bound;
        if let Some(session) = self.session.take() {
            let _ = Proxy::new(&self.bus, PORTAL, session, SESSION).and_then(|session| session.call_method("Close", &()));
        }
        self.forget();
        if wants.iter().all(Option::is_none) {
            show(self.app, Shortcuts { portal: true, ..Shortcuts::default() });
            return Ok(());
        }

        let session = match self.request(Some(PROMPT), |portal, options| {
            let mut options = options;
            options.insert("session_handle_token", Value::from(token()));
            portal.call("CreateSession", &(options,))
        })? {
            Answer::Yes(mut results) => results.remove("session_handle").and_then(|handle| path(&handle)).ok_or(Lost::Refused)?,
            // It will be asked again once it is back (`Word::Gone` came with it).
            Answer::Gone => return Ok(()),
            Answer::No | Answer::Failed => return Err(Lost::Refused),
        };

        let asked: Vec<(&str, HashMap<&str, Value<'_>>)> = ALL
            .into_iter()
            .filter_map(|which| {
                let keys = wants[which as usize].as_deref()?;
                let (id, what) = named(which);
                let mut about = HashMap::from([("description", Value::from(what))]);
                if let Some(trigger) = trigger(keys) {
                    about.insert("preferred_trigger", Value::from(trigger));
                }
                Some((id, about))
            })
            .collect();
        show(self.app, Shortcuts { portal: true, asking: true, keys: BTreeMap::new() });
        // The user's to answer: waited for as long as it takes.
        let asked_at = Instant::now();
        let answer = match self.request(None, |portal, options| portal.call("BindShortcuts", &(&session, &asked, "", options)))? {
            // GNOME says of a dialog the user cancelled that it "ended some other way".
            Answer::Failed if asked_at.elapsed() >= ANSWERED => Answer::No,
            answer => answer,
        };
        #[cfg(debug_assertions)]
        eprintln!("[pitwall] shortcuts asked of the portal: {}", match &answer {
            Answer::Yes(results) => format!("{results:?}"),
            Answer::No => "no".into(),
            Answer::Failed => "failed".into(),
            Answer::Gone => "gone".into(),
        });
        self.session = Some(session);
        let given = match answer {
            Answer::Yes(results) => results.get("shortcuts").map(given).unwrap_or_default(),
            Answer::No => BTreeMap::new(),
            Answer::Failed => return Err(Lost::Refused),
            Answer::Gone => {
                self.forget();
                return Ok(());
            }
        };

        for which in ALL {
            self.bound[which as usize] = given.contains_key(named(which).0);
        }
        show(self.app, Shortcuts { portal: true, asking: false, keys: given });
        // A no to a dialog about a new one says nothing of those the session before had.
        let new = ALL.into_iter().any(|which| wants[which as usize].is_some() && !before[which as usize]);
        for which in ALL {
            let at = which as usize;
            if wants[at].is_none() || self.bound[at] || (before[at] && new) {
                continue;
            }
            locked(&WANTS)[at] = None;
            if let Some(state) = self.core() {
                turn_off(&state.core, which);
            }
        }
        // Whatever is wanted still and wasn't given is asked for again, now without the others.
        self.again();
        Ok(())
    }

    fn again(&self) {
        if let Some(ear) = locked(&EAR).as_ref() {
            let _ = ear.send(Word::Wants);
        }
    }

    /// Calls a method that answers through a request of its own, and waits for that answer.
    /// Shortcuts pressed meanwhile are heard.
    fn request(&mut self, within: Option<Duration>, call: impl FnOnce(&Proxy<'static>, HashMap<&'static str, Value<'static>>) -> zbus::Result<OwnedObjectPath>) -> Result<Answer, Lost> {
        let request = call(&self.portal, HashMap::from([("handle_token", Value::from(token()))]))?;
        let mut later = false;
        let answer = loop {
            let word = match within {
                Some(within) => match self.words.recv_timeout(within) {
                    Ok(word) => word,
                    Err(RecvTimeoutError::Timeout) => break Answer::Failed,
                    Err(RecvTimeoutError::Disconnected) => return Err(Lost::Over),
                },
                None => self.words.recv().map_err(|_| Lost::Over)?,
            };
            match word {
                Word::Wants => later = true,
                Word::Gone => {
                    later = true;
                    break Answer::Gone;
                }
                Word::Signal(message) => {
                    let header = message.header();
                    let own = header.member().is_some_and(|member| member == "Response") && header.path().is_some_and(|path| *path == request.as_ref());
                    if !own {
                        self.heard(&message);
                        continue;
                    }
                    break match message.body().deserialize::<(u32, HashMap<String, OwnedValue>)>() {
                        Ok((0, results)) => Answer::Yes(results),
                        Ok((1, _)) => Answer::No,
                        _ => Answer::Failed,
                    };
                }
            }
        };
        if later {
            self.again();
        }
        Ok(answer)
    }

    /// A signal of the portal's: a shortcut pressed, or its keys changed in the desktop's settings.
    fn heard(&mut self, message: &Message) {
        let header = message.header();
        if header.interface().is_none_or(|interface| interface != SHORTCUTS) {
            return;
        }
        let body = message.body();
        let ours = |session: &ObjectPath<'_>| self.session.as_ref().is_some_and(|own| own.as_ref() == *session);
        match header.member().map(|member| member.as_str()) {
            Some("Activated") => {
                let Ok((session, id, _at, options)) = body.deserialize::<(ObjectPath<'_>, &str, u64, HashMap<String, OwnedValue>)>() else {
                    return;
                };
                let Some(which) = ALL.into_iter().find(|which| named(*which).0 == id).filter(|_| ours(&session)) else {
                    return;
                };
                #[cfg(debug_assertions)]
                eprintln!("[pitwall] shortcut {which:?} from the portal {options:?}");
                crate::desk::activated(options.get("activation_token").and_then(|token| <&str>::try_from(token).ok()));
                super::run(self.app, which);
            }
            Some("ShortcutsChanged") => {
                let Ok((session, shortcuts)) = body.deserialize::<(ObjectPath<'_>, Vec<(String, HashMap<String, OwnedValue>)>)>() else {
                    return;
                };
                if ours(&session) {
                    show(self.app, Shortcuts { portal: true, asking: false, keys: keys_of(shortcuts) });
                }
            }
            _ => {}
        }
    }
}

/// Tells the portal which app this is, by its `.desktop` file: without a sandbox it can only guess
/// from how the app was started, and a desktop gives an app it can't name no shortcuts. Asked first
/// on the line; a portal older than this call goes on with its guess.
fn name_the_app(bus: &Connection) {
    let Some(id) = desktop_id() else {
        return;
    };
    let named = Proxy::new(bus, PORTAL, PATH, "org.freedesktop.host.portal.Registry").and_then(|registry| registry.call_method("Register", &(id, HashMap::<&str, Value<'_>>::new())));
    #[cfg(debug_assertions)]
    eprintln!("[pitwall] named {id} to the portal: {:?}", named.as_ref().map(|_| ()));
    let _ = named;
}

/// The name of Pitwall's `.desktop` file, of those it may have: the package's (named for the
/// product), or one an AppImage's helper or the user made for it. Only whether it is there is asked.
fn desktop_id() -> Option<&'static str> {
    let home = dirs::data_dir();
    let shared = std::env::var("XDG_DATA_DIRS").ok().filter(|dirs| !dirs.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let folders: Vec<PathBuf> = home.into_iter().chain(shared.split(':').map(PathBuf::from)).map(|dir| dir.join("applications")).collect();
    ["Pitwall", "pitwall", "com.aenzenith.pitwall"].into_iter().find(|id| folders.iter().any(|dir| dir.join(format!("{id}.desktop")).is_file()))
}

/// A word no other request on this line had.
fn token() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!("pitwall{}_{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

/// A path, whether it came as one or as text (portals do both for a session's).
fn path(value: &OwnedValue) -> Option<OwnedObjectPath> {
    match &**value {
        Value::Str(text) => OwnedObjectPath::try_from(text.as_str()).ok(),
        Value::ObjectPath(path) => Some(path.clone().into()),
        _ => None,
    }
}

/// The shortcuts of an answer, each with the keys the desktop gave it.
fn given(value: &OwnedValue) -> BTreeMap<&'static str, String> {
    value.try_clone().ok().and_then(|value| Vec::<(String, HashMap<String, OwnedValue>)>::try_from(value).ok()).map(keys_of).unwrap_or_default()
}

fn keys_of(shortcuts: Vec<(String, HashMap<String, OwnedValue>)>) -> BTreeMap<&'static str, String> {
    let known = |id: &str| ALL.into_iter().map(|which| named(which).0).find(|own| *own == id);
    let keys = |about: &HashMap<String, OwnedValue>| about.get("trigger_description").and_then(|keys| <&str>::try_from(keys).ok()).map(plain).unwrap_or_default();
    shortcuts.iter().filter_map(|(id, about)| Some((known(id)?, keys(about)))).collect()
}

/// The keys a desktop gave, as a person reads them: GNOME writes them GTK's way, in a sentence
/// (`Press <Control><Alt>p`), KDE as they are (`Ctrl+Alt+P`).
fn plain(keys: &str) -> String {
    let Some(mut rest) = keys.find('<').map(|at| &keys[at..]) else {
        return keys.trim().to_string();
    };
    let mut parts = Vec::new();
    while let Some((name, after)) = rest.strip_prefix('<').and_then(|rest| rest.split_once('>')) {
        parts.push(match name {
            "Control" | "Primary" => "Ctrl".to_string(),
            name => name.to_string(),
        });
        rest = after;
    }
    let key = rest.split_whitespace().next().unwrap_or_default();
    if !key.is_empty() {
        parts.push(if key.chars().count() == 1 { key.to_uppercase() } else { key.to_string() });
    }
    parts.join("+")
}

/// Settings' keys (`Ctrl+Alt+KeyP`) as the portal reads them (`CTRL+ALT+p`, the shortcuts
/// specification: a key by its xkb name); none for a key it has no plain name for.
fn trigger(keys: &str) -> Option<String> {
    let mut parts: Vec<&str> = keys.split('+').map(str::trim).filter(|part| !part.is_empty()).collect();
    let key = parts.pop()?;
    let mods = parts.into_iter().map(|part| match part.to_ascii_uppercase().as_str() {
        "CTRL" | "CONTROL" | "CMDORCTRL" | "COMMANDORCONTROL" => Some("CTRL"),
        "ALT" | "OPTION" => Some("ALT"),
        "SHIFT" => Some("SHIFT"),
        "SUPER" | "META" | "CMD" | "COMMAND" => Some("LOGO"),
        _ => None,
    });
    let mods: Vec<&str> = mods.collect::<Option<_>>()?;
    let named = match key {
        "Space" => "space",
        "Enter" => "Return",
        "Tab" => "Tab",
        "Escape" => "Escape",
        "Backspace" => "BackSpace",
        "Delete" => "Delete",
        "Insert" => "Insert",
        "Home" => "Home",
        "End" => "End",
        "PageUp" => "Page_Up",
        "PageDown" => "Page_Down",
        "ArrowUp" => "Up",
        "ArrowDown" => "Down",
        "ArrowLeft" => "Left",
        "ArrowRight" => "Right",
        "Minus" => "minus",
        "Equal" => "equal",
        "Comma" => "comma",
        "Period" => "period",
        "Slash" => "slash",
        "Backslash" => "backslash",
        "Semicolon" => "semicolon",
        "Quote" => "apostrophe",
        "Backquote" => "grave",
        "BracketLeft" => "bracketleft",
        "BracketRight" => "bracketright",
        _ => {
            let letter = key.strip_prefix("Key").filter(|rest| rest.len() == 1 && rest.as_bytes()[0].is_ascii_alphabetic());
            let digit = key.strip_prefix("Digit").filter(|rest| rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit());
            let function = key.strip_prefix('F').filter(|rest| rest.parse::<u8>().is_ok_and(|n| (1..=24).contains(&n))).map(|_| key);
            return letter.map(str::to_ascii_lowercase).or(digit.map(str::to_string)).or(function.map(str::to_string)).map(|key| mods.iter().map(|part| part.to_string()).chain([key]).collect::<Vec<_>>().join("+"));
        }
    };
    Some(mods.into_iter().chain([named]).collect::<Vec<_>>().join("+"))
}

#[cfg(test)]
mod tests {
    use super::{plain, trigger};

    /// Keys written wrong would be dropped by the desktop without a word.
    #[test]
    fn settings_keys_are_written_as_the_portal_reads_them() {
        for (ours, theirs) in [
            ("Ctrl+Alt+KeyP", Some("CTRL+ALT+p")),
            ("Shift+Super+Digit4", Some("SHIFT+LOGO+4")),
            ("Alt+Space", Some("ALT+space")),
            ("Ctrl+F12", Some("CTRL+F12")),
            ("Ctrl+BracketLeft", Some("CTRL+bracketleft")),
            ("Ctrl+NumpadAdd", None),
            ("Ctrl+Keyß", None),
            ("", None),
        ] {
            assert_eq!(trigger(ours).as_deref(), theirs, "{ours}");
        }
        for (theirs, shown) in [("Press <Control><Alt>p", "Ctrl+Alt+P"), ("<Shift><Super>F5", "Shift+Super+F5"), ("Ctrl+Alt+P", "Ctrl+Alt+P"), ("", "")] {
            assert_eq!(plain(theirs), shown);
        }
    }
}
