//! The phone door (Settings › Telefon; the user's word, 19 Dec 2026): Pitwall's Android app talks
//! to this Mac over the local network or Tailscale, never through a server of anyone's. Every
//! connection is a Noise handshake with a key the user paired by a QR and six digits compared on
//! both screens (`pitwall_link::noise`); every act that changes something carries a signature of
//! the phone's Keystore key, made behind its biometric prompt (`pitwall_link::act`); what a phone
//! may do is its level and its terminal right, set here and nowhere else (`pitwall_link::rights`).
//!
//! The door holds, in memory only, the connections and what each watches; on disk, beside the
//! settings and readable by the user alone, its own static key (`phone-door.json`) and the paired
//! phones (`phone-devices.json`: a name, the two public keys, the level, the terminal right, the
//! voice switch and when it was paired and last seen). Neither is in a backup. Nothing a phone
//! sees, types or says is written down or logged.

mod canvas;
mod conn;
mod notice;
#[cfg(windows)]
mod private_win;
mod push;
mod screen;
mod store;
mod verbs;
mod view;
mod voice;

pub(super) use screen::rows_of;

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, TcpListener};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::thread;
use std::time::{Duration, Instant};

use pitwall_link::rights::{Level, Terminal};
use serde::Serialize;

use super::send::KeysFor;
use super::{Core, CoreEvent};
pub use store::DeviceView;

/// How long a pairing's QR is good for.
const PAIR_SECS: u64 = pitwall_link::qr::VALID_SECS;
/// How often the phones' views are looked at again, at most.
const VIEW_EVERY: Duration = Duration::from_millis(250);
/// How long an agent's tab just opened may take to start its agent, for a phone that may see no
/// shell (`phone_agent_guard`).
const AGENT_GRACE: Duration = Duration::from_secs(30);
/// Connections served at once, handshakes and phones together.
const SERVING_MAX: usize = 16;

/// A pairing under way: the QR shown in Settings, then the six digits once a phone came.
pub(super) struct Pairing {
    id: String,
    psk: [u8; 32],
    /// When the QR stops being good (ms).
    until: u64,
    level: Level,
    terminal: Terminal,
    stage: Stage,
    /// A phone with the QR's id came and is shaking hands: no second one may.
    claimed: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Stage {
    /// The QR waits for a phone.
    Waiting,
    /// A phone with the secret came: the user compares `sas` and says yes or no.
    Confirm { sas: String, name: String, answer: Option<bool> },
    /// Over: paired, or why not.
    Done { paired: bool, why: Option<&'static str> },
}

/// The door's part of the core.
pub struct Door {
    pub(super) shared: Arc<Shared>,
}

pub(super) struct Shared {
    store: Mutex<store::Store>,
    conns: Mutex<Vec<Arc<conn::Conn>>>,
    /// A phone is connected: the core's events are looked at for it.
    live: AtomicBool,
    pairing: Mutex<Option<Pairing>>,
    /// Woken when the user answers a pairing.
    answered: Condvar,
    /// The listener's generation: a new one (another port, the door off) makes the old one stop.
    generation: AtomicU64,
    /// The port the door listens on now, so that a change of another setting keeps the listener.
    listening: Mutex<Option<u16>>,
    /// Why the door doesn't listen though it is on (a port taken), for Settings.
    problem: Mutex<Option<String>>,
    /// The view is to be built again.
    dirty: AtomicBool,
    /// Tabs a phone opened (`tab.new`): such a tab takes the phone's size (`tab.fit`).
    phone_tabs: Mutex<HashSet<u64>>,
    /// The Mac's own size of a tab a phone fitted to itself, to put back when it lets go.
    fitted: Mutex<HashMap<u64, (u16, u16)>>,
    /// The fuel as the Fuel page has it (`fuel.rs` lives beside the core): handed in by the app.
    fuel: Mutex<Option<FuelFn>>,
    /// The dialogs answered from a phone lately: the tab, the print and when.
    given: Mutex<HashMap<u64, (String, Instant)>>,
    /// The connections served now, handshakes too (`SERVING_MAX` at most).
    serving: std::sync::atomic::AtomicUsize,
    /// A phone's take is being written down (`voice.rs`): one at a time, whichever line it came on.
    voice_writing: AtomicBool,
    /// A watch ended as its output came (its agent ended under a guard): the marks follow at the
    /// next tick, since the tap takes no lock but the door's own.
    marks_stale: AtomicBool,
    /// The view's loop runs (`phone_loop_once`).
    looping: AtomicBool,
    /// The lines a run's start writes into an output (its command line and folder), by the
    /// output's key: a phone is never shown them, live or in a tail (`verbs::phone_lines`).
    launch: Mutex<HashMap<String, Vec<String>>>,
    /// What writes a phone's voice take down (`crate::voice` lives beside the core): handed in by
    /// the app.
    ear: Mutex<Option<Arc<dyn voice::Ear>>>,
    /// The phones' wakes under way (`push.rs`).
    wakes: push::Wakes,
    /// What the lock screen may name of the last wakes (`notice.rs`).
    notices: notice::Notices,
}

impl Shared {
    /// The launch lines of output `key` that a phone is never shown.
    pub(super) fn launch_lines(&self, key: &str) -> Vec<String> {
        self.launch.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(key).cloned().unwrap_or_default()
    }

    /// Whether the answer to the dialog of `print` in `tab` may go: once, by whichever phone.
    /// A dialog that comes again just as it was, after a few seconds, may be answered again.
    pub(super) fn answer_once(&self, tab: u64, print: &str) -> bool {
        let mut given = self.given.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        given.retain(|_, (_, at)| at.elapsed() < Duration::from_secs(5));
        if given.get(&tab).is_some_and(|(was, _)| was == print) {
            return false;
        }
        given.insert(tab, (print.to_string(), Instant::now()));
        true
    }

    /// The dialog of `print` answered in `tab` left the screen: one that comes just like it is
    /// another, and may be answered at once.
    pub(super) fn answered_gone(&self, tab: u64, print: &str) {
        let mut given = self.given.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if given.get(&tab).is_some_and(|(was, _)| was == print) {
            given.remove(&tab);
        }
    }
}

pub type FuelFn = Box<dyn Fn() -> serde_json::Value + Send + Sync>;

/// What Settings › Telefon shows.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneStatus {
    pub on: bool,
    pub listening: bool,
    pub port: u16,
    pub problem: Option<String>,
    /// The Mac's addresses a phone may use: LAN ones and its Tailscale one.
    pub hosts: Vec<HostView>,
    pub pairing: Option<PairingView>,
    pub devices: Vec<DeviceView>,
    /// The Mac's key's fingerprint (its first bytes, as hex), for the user to tell keys apart.
    pub key: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostView {
    pub address: String,
    /// `lan` | `tailscale`
    pub path: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingView {
    /// The QR's text, drawn by the window (`uqr`); none once a phone came.
    pub qr: Option<String>,
    pub until: u64,
    /// `waiting` | `confirm` | `paired` | `refused` | `expired` | `failed`
    pub stage: &'static str,
    pub sas: Option<String>,
    pub name: Option<String>,
}

/// A tab a phone watches or writes in, for the window's marks (`Snapshot::phone_tabs`).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PhoneMark {
    pub tab: u64,
    pub writing: bool,
    pub device: String,
}

impl Door {
    pub fn new(dir: PathBuf) -> Door {
        let store = store::Store::load(&dir);
        Door {
            shared: Arc::new(Shared {
                store: Mutex::new(store),
                conns: Mutex::new(Vec::new()),
                live: AtomicBool::new(false),
                pairing: Mutex::new(None),
                answered: Condvar::new(),
                generation: AtomicU64::new(0),
                listening: Mutex::new(None),
                problem: Mutex::new(None),
                dirty: AtomicBool::new(true),
                phone_tabs: Mutex::new(HashSet::new()),
                fitted: Mutex::new(HashMap::new()),
                fuel: Mutex::new(None),
                given: Mutex::new(HashMap::new()),
                serving: std::sync::atomic::AtomicUsize::new(0),
                voice_writing: AtomicBool::new(false),
                marks_stale: AtomicBool::new(false),
                looping: AtomicBool::new(false),
                launch: Mutex::new(HashMap::new()),
                ear: Mutex::new(None),
                wakes: push::Wakes::new(),
                notices: notice::Notices::new(),
            }),
        }
    }

    /// The core's sink with the door's tap before it (`Core::new`).
    pub(super) fn tapping(&self, sink: super::Sink) -> super::Sink {
        let door = Door { shared: Arc::clone(&self.shared) };
        Arc::new(move |event| {
            door.tap(&event);
            sink(event);
        })
    }

    /// An event of the core, as it goes to the windows: the phones that watch what it is about get
    /// it too. Called on whatever thread emits it, maybe with a lock of the core's held: it takes
    /// only the door's own leaf locks.
    pub(super) fn tap(&self, event: &CoreEvent) {
        if !self.shared.live.load(Ordering::Relaxed) {
            return;
        }
        match event {
            CoreEvent::State => {
                self.shared.dirty.store(true, Ordering::Relaxed);
                // A dialog may have opened: what was judged of the tabs before stands no more.
                for conn in self.shared.conns().iter() {
                    conn.forget_judged();
                }
            }
            CoreEvent::Board(_) | CoreEvent::Laps(_) => self.shared.dirty.store(true, Ordering::Relaxed),
            CoreEvent::Terminal { id, seq, data, .. } => {
                for conn in self.shared.conns().iter() {
                    if conn.tab_output(*id, *seq, data) {
                        self.shared.marks_stale.store(true, Ordering::Relaxed);
                    }
                }
            }
            CoreEvent::TerminalExit { id } => {
                for conn in self.shared.conns().iter() {
                    conn.tab_exit(*id);
                }
            }
            CoreEvent::Chat { id, seq, frames } => {
                for conn in self.shared.conns().iter() {
                    conn.chat_frames(*id, *seq, frames);
                }
            }
            CoreEvent::ChatExit { id, .. } => {
                for conn in self.shared.conns().iter() {
                    conn.chat_exit(*id);
                }
            }
            CoreEvent::Output { path, job, lines } => {
                let key = job.as_deref().map_or_else(|| path.clone(), |id| super::jobs::job_key(path, id));
                let launch = self.shared.launch_lines(&key);
                for conn in self.shared.conns().iter() {
                    conn.output(path, job.as_deref(), lines, &launch);
                }
            }
            _ => {}
        }
    }

    pub fn set_fuel(&self, fuel: FuelFn) {
        *self.shared.fuel.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(fuel);
    }
}

impl Shared {
    fn conns(&self) -> MutexGuard<'_, Vec<Arc<conn::Conn>>> {
        self.conns.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn store(&self) -> MutexGuard<'_, store::Store> {
        self.store.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn pairing(&self) -> MutexGuard<'_, Option<Pairing>> {
        self.pairing.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn fuel(&self) -> serde_json::Value {
        self.fuel.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref().map(|fuel| fuel()).unwrap_or(serde_json::Value::Null)
    }
}

/// Milliseconds since the epoch.
fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or(0)
}

/// A project's key for the phone: its folder never leaves the Mac.
pub(super) fn project_key(path: &str) -> String {
    use sha2::{Digest, Sha256};
    pitwall_link::hex(&Sha256::digest(path.as_bytes())[..8])
}

/// Which path an address of the Mac's, or a phone's, is on: the local network or Tailscale.
fn path_of(ip: IpAddr) -> Option<&'static str> {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            if a == 100 && (64..128).contains(&b) {
                Some("tailscale")
            } else if v4.is_private() || v4.is_link_local() {
                Some("lan")
            } else {
                None
            }
        }
        IpAddr::V6(v6) => {
            let segments = v6.segments();
            if segments[0] == 0xfd7a && segments[1] == 0x115c && segments[2] == 0xa1e0 {
                Some("tailscale")
            } else if (segments[0] & 0xfe00) == 0xfc00 || (segments[0] & 0xffc0) == 0xfe80 {
                Some("lan")
            } else {
                None
            }
        }
    }
}

/// Whether a phone at `ip` may come in, by the paths the user left on. The loopback only in a
/// debug build told so (`PITWALL_PHONE_LOOPBACK=1`: the Android emulator's host).
fn let_in(ip: IpAddr, lan: bool, tailscale: bool) -> bool {
    if ip.is_loopback() {
        return cfg!(test) || (cfg!(debug_assertions) && std::env::var("PITWALL_PHONE_LOOPBACK").as_deref() == Ok("1"));
    }
    match path_of(ip) {
        Some("lan") => lan,
        Some("tailscale") => tailscale,
        _ => false,
    }
}

/// The Mac's own addresses on the paths that are on, IPv4 only (what a phone's QR carries).
fn hosts(lan: bool, tailscale: bool) -> Vec<HostView> {
    let mut found: Vec<HostView> = Vec::new();
    #[cfg(windows)]
    for ip in windows_hosts() {
        if let Some(path) = path_of(IpAddr::V4(ip)).filter(|path| (*path == "lan" && lan && !ip.is_link_local()) || (*path == "tailscale" && tailscale)) {
            found.push(HostView { address: ip.to_string(), path });
        }
    }
    #[cfg(unix)]
    unsafe {
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut list) == 0 {
            let mut at = list;
            while !at.is_null() {
                let entry = &*at;
                let up = entry.ifa_flags & (libc::IFF_UP as u32) != 0 && entry.ifa_flags & (libc::IFF_LOOPBACK as u32) == 0;
                if up && !entry.ifa_addr.is_null() && (*entry.ifa_addr).sa_family as i32 == libc::AF_INET {
                    let addr = &*(entry.ifa_addr as *const libc::sockaddr_in);
                    let ip = std::net::Ipv4Addr::from(u32::from_be(addr.sin_addr.s_addr));
                    if let Some(path) = path_of(IpAddr::V4(ip)).filter(|path| (*path == "lan" && lan && !ip.is_link_local()) || (*path == "tailscale" && tailscale)) {
                        let address = ip.to_string();
                        if !found.iter().any(|host: &HostView| host.address == address) {
                            found.push(HostView { address, path });
                        }
                    }
                }
                at = entry.ifa_next;
            }
            libc::freeifaddrs(list);
        }
    }
    // The local network first: it is the shorter way.
    found.sort_by_key(|host| host.path != "lan");
    found
}

/// This computer's IPv4 addresses on Windows, on the adapters that are up. On the local network only
/// those of an adapter with a gateway, while one has any: WSL, Hyper-V and other virtual machines
/// add adapters with private addresses of their own, which no phone reaches.
#[cfg(windows)]
fn windows_hosts() -> Vec<std::net::Ipv4Addr> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, IF_TYPE_SOFTWARE_LOOPBACK, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 32 * 1024u32;
    let mut buffer: Vec<u64> = Vec::new();
    // The list may grow between the two asks: three tries at most.
    let read = (0..3).any(|_| {
        buffer = vec![0; (size as usize).div_ceil(8)];
        // SAFETY: `buffer` holds `size` bytes, aligned for the structure written into it.
        unsafe { GetAdaptersAddresses(u32::from(AF_INET), flags, std::ptr::null(), buffer.as_mut_ptr().cast(), &mut size) == 0 }
    });
    if !read {
        return Vec::new();
    }
    let mut found: Vec<(std::net::Ipv4Addr, bool)> = Vec::new();
    let mut at = buffer.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    // SAFETY: walks the lists the call wrote, whose pointers lead into `buffer`, which outlives it.
    unsafe {
        while !at.is_null() {
            let adapter = &*at;
            if adapter.OperStatus == IfOperStatusUp && adapter.IfType != IF_TYPE_SOFTWARE_LOOPBACK {
                let routed = !adapter.FirstGatewayAddress.is_null();
                let mut unicast = adapter.FirstUnicastAddress;
                while !unicast.is_null() {
                    let socket = (*unicast).Address.lpSockaddr;
                    if !socket.is_null() && (*socket).sa_family == AF_INET {
                        let ip = std::net::Ipv4Addr::from(u32::from_be((*socket.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_addr));
                        if !found.iter().any(|(had, _)| *had == ip) {
                            found.push((ip, routed));
                        }
                    }
                    unicast = (*unicast).Next;
                }
            }
            at = adapter.Next;
        }
    }
    reachable(found)
}

/// Of a computer's addresses, each with whether its adapter has a gateway: the local network's
/// without one go while another has one; Tailscale's stay as they are.
#[cfg(any(windows, test))]
fn reachable(found: Vec<(std::net::Ipv4Addr, bool)>) -> Vec<std::net::Ipv4Addr> {
    let lan = |ip: std::net::Ipv4Addr| path_of(IpAddr::V4(ip)) == Some("lan");
    let routed = found.iter().any(|(ip, routed)| *routed && lan(*ip));
    found.into_iter().filter(|(ip, has)| *has || !routed || !lan(*ip)).map(|(ip, _)| ip).collect()
}

/// The addresses a phone is told, the ones on now first, then the Mac's own name on the local
/// network (`….local`, which macOS and Windows answer to by themselves): it still finds the Mac once the router
/// gave it another address. Eight at most, as a QR holds.
fn reach(lan: bool, tailscale: bool) -> Vec<String> {
    let mut found: Vec<String> = hosts(lan, tailscale).into_iter().map(|host| host.address).take(7).collect();
    found.extend(local_name().filter(|_| lan));
    found
}

/// One of the names macOS holds, kept for a minute: each view of a phone asks for both.
#[cfg(target_os = "macos")]
fn told_name(which: &'static str) -> Option<String> {
    static TOLD: Mutex<Vec<(&'static str, Instant, String)>> = Mutex::new(Vec::new());
    let known = |told: &[(&str, Instant, String)]| told.iter().find(|(name, at, _)| *name == which && at.elapsed() < Duration::from_secs(60)).map(|(_, _, name)| name.clone());
    if let Some(name) = known(&TOLD.lock().unwrap_or_else(|poisoned| poisoned.into_inner())) {
        return Some(name);
    }
    let out = std::process::Command::new("/usr/sbin/scutil").args(["--get", which]).output().ok()?;
    let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let mut told = TOLD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    told.retain(|(name, _, _)| *name != which);
    told.push((which, Instant::now(), name.clone()));
    Some(name)
}

/// The Mac's Bonjour name, as another device on its network looks it up.
fn local_name() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let name = told_name("LocalHostName")?;
        let plain = !name.is_empty() && name.len() <= 63 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        plain.then(|| format!("{name}.local"))
    }
    #[cfg(windows)]
    {
        let name = sysinfo::System::host_name()?;
        let plain = !name.is_empty() && name.len() <= 63 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        plain.then(|| format!("{name}.local"))
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    None
}

/// This Mac's name, as a phone shows it.
fn mac_name() -> String {
    #[cfg(target_os = "macos")]
    {
        if let Some(name) = told_name("ComputerName").filter(|name| !name.is_empty()) {
            return name;
        }
    }
    sysinfo::System::host_name().unwrap_or_else(|| "Mac".into())
}

/// The port is another's. Windows also keeps ranges of ports for itself (Hyper-V's), and says no
/// permission for one of those.
fn port_taken(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::AddrInUse || (cfg!(windows) && error.kind() == std::io::ErrorKind::PermissionDenied)
}

/// The process Windows' shell waits for while its tab's agent runs, and when that began: of the
/// processes `shell` started itself, the first that began as Pitwall started an agent there (within
/// `AGENT_GRACE` of one of `starts`, ms: the shell's own beginning, or the agent's line typed again)
/// and is the agent (`own`) or runs it (npm's `node`). Both are told by the system's own times, so a
/// tab its holder kept while Pitwall was closed is judged as before.
///
/// Pitwall starts an agent by `cmd /K <agent>`, or by that line typed at the prompt, and `cmd` says
/// and reads nothing until that process ended, so it stands for the foreground group Windows
/// hasn't. One the user started there by hand later is never taken for it: `start /b` would give it
/// the same tree with the shell at its prompt.
#[cfg(any(windows, test))]
fn started_agent(
    table: &HashMap<u32, crate::process::ProcessInfo>,
    shell: u32,
    starts: &[u64],
    own: impl Fn(&crate::process::ProcessInfo) -> bool,
    began: impl Fn(u32) -> Option<u64>,
) -> Option<(u32, u64)> {
    // Our clock and the system's times are read a moment apart.
    let as_started = |at: u64| starts.iter().any(|start| (start.saturating_sub(1000)..=start + AGENT_GRACE.as_millis() as u64).contains(&at));
    table
        .iter()
        .filter(|(pid, process)| process.parent == shell && **pid != shell)
        .filter_map(|(pid, _)| Some((*pid, began(*pid)?)))
        .filter(|(pid, at)| as_started(*at) && table.iter().any(|(under, process)| own(process) && super::sessions::lineage(table, *under).contains(pid) && (under == pid || began(*under).is_some_and(|under| under >= *at))))
        .min_by_key(|(pid, at)| (*at, *pid))
}

impl Core {
    /// How the door reads the fuel as the Fuel page has it (`fuel.rs` lives beside the core).
    pub fn phone_set_fuel(&self, fuel: FuelFn) {
        self.door.set_fuel(fuel);
    }

    /// Opens or closes the door as the settings say, and starts the view's loop once. Called at a
    /// start and whenever Settings › Telefon changes.
    pub fn phone_door_follow(self: &Arc<Self>) {
        let settings = self.lock().settings.phone_door.clone();
        let shared = Arc::clone(&self.door.shared);
        let mut listening = shared.listening.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if !settings.on {
            if listening.take().is_some() {
                shared.generation.fetch_add(1, Ordering::SeqCst);
            }
            *shared.problem.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
            shared.store().shut();
            drop(listening);
            self.phone_cut_all("off");
            // A closed door keeps nothing a lock screen could read once it opens again.
            shared.notices.forget();
            return;
        }
        // The key is written once the door is first on, never while it stays off.
        if !shared.store().keep() {
            // Its files can't be made the user's alone: no phone is let in.
            if listening.take().is_some() {
                shared.generation.fetch_add(1, Ordering::SeqCst);
            }
            *shared.problem.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some("files".into());
            drop(listening);
            self.phone_cut_all("off");
            return;
        }
        // Connections from a path just turned off are cut.
        for conn in shared.conns().iter() {
            if !let_in(conn.peer, settings.lan, settings.tailscale) {
                conn.close();
            }
        }
        if *listening == Some(settings.port) {
            return;
        }
        let had = listening.take().is_some();
        let generation = shared.generation.fetch_add(1, Ordering::SeqCst) + 1;
        // The old loop lets its socket go within its next look (200 ms): a moment is waited for it.
        let mut tries = if had { 10 } else { 1 };
        let listener = loop {
            tries -= 1;
            match TcpListener::bind(("0.0.0.0", settings.port)) {
                Ok(listener) => break listener,
                Err(error) if tries > 0 && error.kind() == std::io::ErrorKind::AddrInUse => thread::sleep(Duration::from_millis(100)),
                Err(error) => {
                    *shared.problem.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(if port_taken(&error) { "port".into() } else { "listen".into() });
                    return;
                }
            }
        };
        // One that blocked would hold its socket after the door is shut: it isn't listened on then.
        let core = Arc::downgrade(self);
        let listens = listener.set_nonblocking(true).and_then(|()| thread::Builder::new().name("phone-door".into()).spawn(move || accept(core, listener, generation)));
        *listening = listens.is_ok().then_some(settings.port);
        drop(listening);
        *shared.problem.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = listens.is_err().then(|| "listen".into());
        self.phone_loop_once();
    }

    /// The view's and the grants' loop, started once.
    fn phone_loop_once(self: &Arc<Self>) {
        if self.door.shared.looping.swap(true, Ordering::SeqCst) {
            return;
        }
        let core = Arc::downgrade(self);
        let looping = thread::Builder::new().name("phone-view".into()).spawn(move || loop {
            thread::sleep(VIEW_EVERY);
            let Some(core) = core.upgrade() else {
                return;
            };
            core.phone_tick();
        });
        if looping.is_err() {
            // Tried again the next time the door is followed.
            self.door.shared.looping.store(false, Ordering::SeqCst);
        }
    }

    /// Every quarter second: the grants that ran out end, the views that changed go out.
    fn phone_tick(self: &Arc<Self>) {
        let shared = &self.door.shared;
        let conns: Vec<Arc<conn::Conn>> = shared.conns().clone();
        shared.live.store(!conns.is_empty(), Ordering::Relaxed);
        if conns.is_empty() {
            return;
        }
        let (idle, max) = {
            let settings = &self.lock().settings.phone_door;
            (settings.grant_idle, settings.grant_max)
        };
        let mut marks_changed = false;
        for conn in &conns {
            if let Some(why) = conn.grant_over(idle, max) {
                marks_changed = true;
                conn.end_grant(why);
            }
            // An agent's tab watched before its agent was up: found now, its output goes on only
            // while it holds the terminal; gone or never come, the watch ends.
            for tab in conn.waiting_guards() {
                let kind = self.lock().terminal_list.iter().find(|view| view.id == tab).map(|view| view.kind.clone());
                match kind.map(|kind| self.phone_agent_guard(tab, &kind)) {
                    Some(Ok(guard)) if guard.group.is_some() => conn.pin_guard(tab, guard),
                    Some(Ok(_)) => {}
                    _ => {
                        conn.tab_exit(tab);
                        shared.marks_stale.store(true, Ordering::Relaxed);
                    }
                }
            }
            if conn.is_closed() {
                marks_changed = true;
            }
            voice::sweep(conn);
        }
        // Closed ones leave; their tabs stop counting as shown, as do those a guard let go.
        let before = conns.len();
        shared.conns().retain(|conn| !conn.is_closed());
        if shared.conns().len() != before || shared.marks_stale.swap(false, Ordering::Relaxed) {
            self.phone_shown();
            marks_changed = true;
        }
        if marks_changed {
            self.phone_marks();
        }
        // Each look: a grant may have ended, or the dialog a tab's size was held for was answered.
        self.phone_unfit_all();
        // A tab the Mac resized: its phones are told its new size.
        let live: Vec<Arc<conn::Conn>> = shared.conns().clone();
        for conn in live {
            conn.check_sizes(|tab| self.terminal_facts(tab).and_then(|facts| facts.size));
        }
        if shared.dirty.swap(false, Ordering::Relaxed) {
            let all: Vec<Arc<conn::Conn>> = shared.conns().clone();
            if all.iter().any(|conn| conn.wants_view() || !conn.watched_tabs().is_empty()) {
                let base = self.phone_view_base();
                for conn in all {
                    let Some((level, terminal)) = self.phone_rights(&conn.device) else {
                        conn.close();
                        continue;
                    };
                    // A tab it watches that it may see no more (an agent's tab now a shell while
                    // shells don't go to the phone, one gone apart): its watch and grant end.
                    let seen: HashSet<u64> = if terminal >= Terminal::Watch {
                        base.tabs.iter().filter(|(_, shell)| !*shell || base.shells).map(|(row, _)| row.id).collect()
                    } else {
                        HashSet::new()
                    };
                    for tab in conn.watched_tabs() {
                        if !seen.contains(&tab) {
                            conn.tab_exit(tab);
                            conn.chat_exit(tab);
                            marks_changed = true;
                        }
                    }
                    if conn.wants_view() {
                        let view = self.phone_view_for(&base, &conn, level, terminal);
                        conn.send_view(view);
                    }
                }
                if marks_changed {
                    self.phone_shown();
                    self.phone_marks();
                }
            }
        }
    }

    /// The level and terminal right of paired phone `device` as they stand now; none once it was
    /// removed.
    fn phone_rights(&self, device: &str) -> Option<(Level, Terminal)> {
        let store = self.door.shared.store();
        let found = store.device(device)?;
        let level = Level::parse(&found.level).unwrap_or_default();
        Some((level, Terminal::parse(&found.terminal).unwrap_or_default().under(level)))
    }

    /// The tabs the phones watch count as shown, so that what is held for them goes out.
    fn phone_shown(self: &Arc<Self>) {
        let ids: Vec<u64> = {
            let conns = self.door.shared.conns();
            conns.iter().flat_map(|conn| conn.watched_tabs()).collect::<HashSet<u64>>().into_iter().collect()
        };
        self.set_tabs_shown("phone", ids);
    }

    /// The window's marks of the tabs phones watch or write in.
    fn phone_marks(&self) {
        let marks: Vec<PhoneMark> = {
            let conns = self.door.shared.conns();
            let mut marks: Vec<PhoneMark> = Vec::new();
            for conn in conns.iter().filter(|conn| !conn.is_closed()) {
                let writing = conn.grant_tab();
                for tab in conn.watched_tabs().into_iter().chain(writing) {
                    match marks.iter_mut().find(|mark| mark.tab == tab) {
                        Some(mark) => mark.writing |= writing == Some(tab),
                        None => marks.push(PhoneMark { tab, writing: writing == Some(tab), device: conn.name.clone() }),
                    }
                }
            }
            marks.sort_by_key(|mark| mark.tab);
            marks
        };
        let changed = {
            let mut inner = self.lock();
            let changed = inner.phone_marks != marks;
            inner.phone_marks = marks;
            changed
        };
        if changed {
            self.notify();
        }
    }

    /// Cuts every connection (the door closed, or Telefonu çıkar for all).
    pub(super) fn phone_cut_all(self: &Arc<Self>, why: &'static str) {
        let conns: Vec<Arc<conn::Conn>> = self.door.shared.conns().drain(..).collect();
        for conn in &conns {
            conn.end_grant(why);
            conn.close();
        }
        if !conns.is_empty() {
            self.phone_unfit_all();
            self.phone_shown();
            self.phone_marks();
        }
        self.door.shared.live.store(false, Ordering::Relaxed);
    }

    /// A run's start is about to write `lines` (its command line, its folder) into output `key`
    /// (a project's path, or a command's `job_key`): the phone never sees them. The last 16 of a
    /// key are kept, in memory only.
    pub(super) fn phone_launch(&self, key: &str, lines: &[&str]) {
        let mut launch = self.door.shared.launch.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let kept = launch.entry(key.to_string()).or_default();
        for line in lines {
            if !kept.iter().any(|was| was == line) {
                kept.push((*line).to_string());
            }
        }
        let over = kept.len().saturating_sub(16);
        kept.drain(..over);
    }

    /// Telefonu çıkar: the phone `device` (every phone when none) is cut off now; it may come back
    /// by itself, and the user keeps it from that by removing it.
    pub fn phone_cut(self: &Arc<Self>, device: Option<&str>) {
        self.phone_cut_as(device, "cut");
    }

    /// As `phone_cut`, its grant ended for `why` (`rules`: the phone's rights or the door's switches
    /// changed on the Mac).
    fn phone_cut_as(self: &Arc<Self>, device: Option<&str>, why: &'static str) {
        match device {
            None => self.phone_cut_all(why),
            Some(device) => {
                // Taken out under one lock: a connection the phone makes meanwhile is either among
                // these, and closed, or listed after them, never dropped from the list unclosed.
                let conns: Vec<Arc<conn::Conn>> = {
                    let mut listed = self.door.shared.conns();
                    let (cut, kept): (Vec<_>, Vec<_>) = listed.drain(..).partition(|conn| conn.device == device);
                    *listed = kept;
                    cut
                };
                for conn in &conns {
                    conn.end_grant(why);
                    conn.close();
                }
                self.phone_unfit_all();
                self.phone_shown();
                self.phone_marks();
            }
        }
    }

    /// The window's own resize of tab `id`. While a phone has the tab fitted to itself, this is
    /// the size to put back when it lets go: the page tells a size once, so an older one put back
    /// would stand until its next change.
    pub fn resize_terminal_here(&self, id: u64, cols: u16, rows: u16) {
        if cols > 0 && rows > 0 {
            if let Some(size) = self.door.shared.fitted.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get_mut(&id) {
                *size = (cols, rows);
            }
        }
        self.resize_terminal(id, cols, rows);
    }

    /// Puts back the Mac's own size of tab `tab`, when a phone fitted it to itself.
    fn phone_unfit(&self, tab: u64) {
        let size = self.door.shared.fitted.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(&tab);
        if let Some((cols, rows)) = size {
            self.resize_terminal(tab, cols, rows);
        }
    }

    /// What a phone's older connection watched, fitted and wrote in is let go.
    fn phone_let_go(self: &Arc<Self>) {
        self.phone_shown();
        self.phone_unfit_all();
        self.phone_marks();
    }

    /// Whether the agent of tab `tab` shows a dialog now.
    fn phone_dialog_up(self: &Arc<Self>, tab: u64) -> bool {
        let path = self.lock().terminal_list.iter().find(|view| view.id == tab).map(|view| view.path.clone());
        path.is_some_and(|path| self.tabs_now(&path, &[tab]).iter().any(|now| now.dialog))
    }

    /// Puts back the Mac's own size of every tab a phone fitted to itself and no longer writes in
    /// (a tab is fitted under the write grant alone). One whose agent shows a dialog waits for its
    /// answer while a phone is connected: the phone left the tab to answer it, and the dialog drawn
    /// again at another width would make that answer stale.
    fn phone_unfit_all(self: &Arc<Self>) {
        if self.door.shared.fitted.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).is_empty() {
            return;
        }
        let (mut watched, connected): (HashSet<u64>, bool) = {
            let conns = self.door.shared.conns();
            (conns.iter().filter(|conn| !conn.is_closed()).filter_map(|conn| conn.grant_tab()).collect(), conns.iter().any(|conn| !conn.is_closed()))
        };
        if connected {
            let let_go: Vec<u64> = self.door.shared.fitted.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).keys().filter(|tab| !watched.contains(tab)).copied().collect();
            watched.extend(let_go.into_iter().filter(|tab| self.phone_dialog_up(*tab)));
        }
        let back: Vec<(u64, (u16, u16))> = {
            let mut fitted = self.door.shared.fitted.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let gone: Vec<u64> = fitted.keys().filter(|tab| !watched.contains(tab)).copied().collect();
            gone.into_iter().filter_map(|tab| fitted.remove(&tab).map(|size| (tab, size))).collect()
        };
        for (tab, (cols, rows)) in back {
            self.resize_terminal(tab, cols, rows);
        }
    }

    /// What Settings › Telefon shows.
    pub fn phone_status(&self) -> PhoneStatus {
        let settings = self.lock().settings.phone_door.clone();
        let shared = &self.door.shared;
        let problem = shared.problem.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        let connected: HashMap<String, Vec<u64>> = {
            let mut connected: HashMap<String, Vec<u64>> = HashMap::new();
            for conn in shared.conns().iter().filter(|conn| !conn.is_closed()) {
                connected.entry(conn.device.clone()).or_default().extend(conn.watched_tabs());
            }
            connected
        };
        let pairing = {
            let mut pairing = shared.pairing();
            if let Some(found) = pairing.as_mut() {
                if found.stage == Stage::Waiting && now_ms() > found.until {
                    found.stage = Stage::Done { paired: false, why: Some("expired") };
                }
            }
            pairing.as_ref().map(|pairing| self.pairing_view(pairing, &settings))
        };
        let store = shared.store();
        PhoneStatus {
            on: settings.on,
            listening: settings.on && problem.is_none(),
            port: settings.port,
            problem,
            hosts: hosts(settings.lan, settings.tailscale),
            pairing,
            devices: store.views(&connected),
            key: pitwall_link::hex(&store.key().public[..6]),
        }
    }

    fn pairing_view(&self, pairing: &Pairing, settings: &crate::settings::PhoneDoorSettings) -> PairingView {
        let (stage, sas, name) = match &pairing.stage {
            Stage::Waiting => ("waiting", None, None),
            Stage::Confirm { sas, name, .. } => ("confirm", Some(sas.clone()), Some(name.clone())),
            Stage::Done { paired: true, .. } => ("paired", None, None),
            Stage::Done { why: Some("expired"), .. } => ("expired", None, None),
            Stage::Done { why: Some("refused"), .. } => ("refused", None, None),
            Stage::Done { .. } => ("failed", None, None),
        };
        let qr = (stage == "waiting").then(|| {
            let store = self.door.shared.store();
            pitwall_link::qr::Qr {
                v: 1,
                mac: mac_name(),
                key: pitwall_link::b64(&store.key().public),
                psk: pitwall_link::b64(&pairing.psk),
                pair: pairing.id.clone(),
                port: settings.port,
                hosts: reach(settings.lan, settings.tailscale),
                exp: pairing.until / 1000,
            }
            .encode()
        });
        PairingView { qr, until: pairing.until, stage, sas, name }
    }

    /// Starts a pairing: a new one-time secret and a QR good for two minutes, the phone to get
    /// `level` and `terminal` once the user says yes. Any pairing under way before ends.
    pub fn phone_pair_start(&self, level: &str, terminal: &str) -> Result<PhoneStatus, String> {
        let level = Level::parse(level).ok_or("level")?;
        let terminal = Terminal::parse(terminal).ok_or("terminal")?.under(level);
        if !self.lock().settings.phone_door.on {
            return Err("off".into());
        }
        {
            let mut pairing = self.door.shared.pairing();
            if let Some(Pairing { stage: Stage::Confirm { answer, .. }, .. }) = pairing.as_mut() {
                *answer = Some(false);
            }
            *pairing = Some(Pairing { id: pitwall_link::hex(&pitwall_link::random32()[..8]), psk: pitwall_link::random32(), until: now_ms() + PAIR_SECS * 1000, level, terminal, stage: Stage::Waiting, claimed: false });
        }
        self.door.shared.answered.notify_all();
        Ok(self.phone_status())
    }

    /// The user's yes or no to the six digits.
    pub fn phone_pair_answer(&self, yes: bool) {
        if let Some(Pairing { stage: Stage::Confirm { answer, .. }, .. }) = self.door.shared.pairing().as_mut() {
            *answer = Some(yes);
        }
        self.door.shared.answered.notify_all();
    }

    /// The pairing's dialog closed: whatever was under way ends.
    pub fn phone_pair_cancel(&self) {
        {
            let mut pairing = self.door.shared.pairing();
            if let Some(Pairing { stage: Stage::Confirm { answer, .. }, .. }) = pairing.as_mut() {
                *answer = Some(false);
            }
            *pairing = None;
        }
        self.door.shared.answered.notify_all();
    }

    /// A paired phone's level, terminal right or name, changed in Settings; it takes them at its
    /// next request. Lowering the level lowers the terminal right with it.
    pub fn phone_device_set(self: &Arc<Self>, id: &str, level: Option<&str>, terminal: Option<&str>, name: Option<&str>) -> Result<(), String> {
        let level = level.map(|level| Level::parse(level).ok_or("level")).transpose()?;
        let terminal = terminal.map(|terminal| Terminal::parse(terminal).ok_or("terminal")).transpose()?;
        let before = self.phone_rights(id);
        self.door.shared.store().set(id, level, terminal, name)?;
        // A new right cuts the phone's connections: what it watched, its grant and what it was told
        // it may do go with them, and it comes back with its new right in its hello.
        if self.phone_rights(id) != before {
            self.phone_cut_as(Some(id), "rules");
        }
        self.door.shared.dirty.store(true, Ordering::Relaxed);
        self.phone_marks();
        Ok(())
    }

    /// A session got a name, or another: the phones' views go out again, though no window's
    /// snapshot changed (the names are in none).
    pub(in crate::core) fn phone_names_moved(&self) {
        self.door.shared.dirty.store(true, Ordering::Relaxed);
    }

    /// Settings › Telefon's "Kilit ekranında proje adı" for paired phone `id`: whether its news key
    /// may ask what the last wakes were about. Off, its news line answers nothing from the next
    /// request on.
    pub fn phone_device_names(&self, id: &str, on: bool) -> Result<(), String> {
        self.door.shared.store().set_names(id, on)?;
        self.phone_notices_kept();
        self.door.shared.dirty.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// The guard of an agent's tab for a phone that may see no shell (`conn::Guard`): its shell
    /// and the process group of its agent, which must hold the terminal's foreground now, or, while
    /// its agent isn't up (a session resting, a tab opened in the last `AGENT_GRACE`), none yet.
    /// `Err` when neither holds (its agent ended, a command the shell runs holds the terminal):
    /// the tab is a shell's, not this phone's to see. Windows has no foreground group: there the
    /// process its shell started for the agent stands for it (`started_agent`), so an agent the user
    /// started again by hand in that tab isn't seen.
    fn phone_agent_guard(&self, tab: u64, kind: &str) -> Result<conn::Guard, ()> {
        let agent = crate::agent::Agent::of_tab(kind).ok_or(())?;
        let shells = self.terminal_shells();
        let shell = shells.iter().find(|(_, id, _)| *id == tab).map(|(shell, _, _)| *shell).ok_or(())?;
        let opened = self.terminal_opened(tab).ok_or(())?;
        #[cfg(unix)]
        if let Some(group) = crate::process::terminal_group(shell).filter(|group| *group > 1 && *group != shell) {
            if self.phone_agent_owns(agent, tab, shell, &shells, group) {
                return Ok(conn::Guard { shell, group: Some(group), began: None, until: None });
            }
        }
        #[cfg(windows)]
        {
            let starts: Vec<u64> = crate::process::started_at(shell).into_iter().chain(self.terminal_woken(tab)).collect();
            // One that began after the table was asked for has the number of one in it, not its place.
            let asked = now_ms();
            let table = crate::process::process_table().ok_or(())?;
            let began = |pid| crate::process::started_at(pid).filter(|at| *at <= asked);
            if let Some((pid, began)) = started_agent(&table, shell, &starts, |process| agent.module().is_own(process), began) {
                return Ok(conn::Guard { shell, group: Some(pid), began: Some(began), until: None });
            }
        }
        // Its agent isn't up: a session resting (whose keys wake it and never reach the shell)
        // or one just opened, still starting, waits for it; one that ended doesn't.
        if self.lock().terminal_list.iter().any(|view| view.id == tab && view.rest.is_some()) {
            return Ok(conn::Guard { shell, group: None, began: None, until: None });
        }
        let until = opened + AGENT_GRACE;
        if Instant::now() < until {
            return Ok(conn::Guard { shell, group: None, began: None, until: Some(until) });
        }
        Err(())
    }

    /// Whether process group `group`, which holds tab `tab`'s terminal, is its agent's: its
    /// session's process is in it, or, a session not written down yet, a process under the tab's
    /// shell that names the agent (as `agent_may_run_with` tells one). Command lines are only
    /// tested.
    #[cfg(unix)]
    fn phone_agent_owns(&self, agent: crate::agent::Agent, tab: u64, shell: u32, shells: &[(u32, u64, String)], group: u32) -> bool {
        // SAFETY: getpgid only reads the process table.
        let in_group = |pid: u32| u32::try_from(unsafe { libc::getpgid(pid as libc::pid_t) }).ok() == Some(group);
        if let Some(running) = self.running_afresh(agent) {
            let sessions = super::terminal::tab_sessions(&running, shells, &[tab]);
            if sessions.get(&tab).and_then(|(session, _)| running.get(*session)).is_some_and(|run| in_group(run.pid)) {
                return true;
            }
        }
        let Some(table) = crate::process::process_table() else {
            return false;
        };
        let word = agent.profile().program;
        table.iter().any(|(&pid, process)| pid != shell && process.line.to_lowercase().contains(word) && super::sessions::lineage(&table, pid).contains(&shell) && in_group(pid))
    }

    /// What the news line holds goes once no phone may ask for it.
    /// Whether a phone watches tab `id` or may write into it: such a tab is on a screen, as one in
    /// a window is, and its session never rests (`rest.rs`).
    pub(in crate::core) fn phone_keeps(&self, id: u64) -> bool {
        self.door.shared.conns().iter().any(|conn| conn.watches(id) || conn.grant_tab() == Some(id))
    }

    /// A phone's keys into tab `id`, written only while its session doesn't rest, under the rests'
    /// lock, so no rest begins between the look and the write and nothing is held for an agent
    /// woken later, past a grant that may end meanwhile (Codex's final review, H3). False, and the
    /// session woken, when it rests.
    ///
    /// `keys` says whom they were judged for: an agent's are dropped, not its shell's, when it ends
    /// while they wait.
    pub(super) fn phone_write(&self, id: u64, data: &str, keys: KeysFor) -> bool {
        if !self.write_unrested(id, data, keys.owner()) {
            self.wake_rest(id);
            return false;
        }
        true
    }

    pub(super) fn phone_notices_kept(&self) {
        let shared = &self.door.shared;
        // Under the store's lock, as `phone_wake` notes: no note slips in once they are forgotten.
        let store = shared.store();
        if !store.devices().iter().any(|device| device.names && device.news.is_some()) {
            shared.notices.forget();
        }
    }

    /// Forgets a paired phone: its key is let in no more, and its connections are cut.
    pub fn phone_device_remove(self: &Arc<Self>, id: &str) -> Result<(), String> {
        for conn in self.door.shared.conns().iter().filter(|conn| conn.device == id) {
            conn.send_event("revoked", serde_json::Value::Null);
        }
        thread::sleep(Duration::from_millis(150));
        self.phone_cut(Some(id));
        let removed = self.door.shared.store().remove(id);
        self.phone_notices_kept();
        removed
    }

    /// A new key for the Mac: every paired phone is forgotten with the old one and pairs again.
    pub fn phone_rekey(self: &Arc<Self>) -> Result<(), String> {
        self.phone_cut_all("cut");
        self.door.shared.notices.forget();
        self.door.shared.store().rekey()
    }

    /// Settings › Telefon's switches.
    pub fn phone_door_set(self: &Arc<Self>, door: crate::settings::PhoneDoorSettings) -> Result<(), String> {
        let ok = |minutes: Option<u32>| minutes.is_none_or(|minutes| crate::settings::PHONE_GRANT_MINUTES.contains(&minutes));
        if !ok(door.grant_idle) || !ok(door.grant_max) || door.port < 1024 {
            return Err("bad".into());
        }
        let before = std::mem::replace(&mut self.lock().settings.phone_door, door.clone());
        // Shells or a grant's limits changed: every phone is let go and comes back to a hello that
        // says so (none keeps watching a shell hidden now, none offers one or a grant it can't have).
        if before.shells != door.shells || before.grant_idle != door.grant_idle || before.grant_max != door.grant_max {
            self.phone_cut_as(None, "rules");
        }
        // Before the settings are written: nothing goes on under the old ones meanwhile.
        if !door.on {
            self.phone_cut_all("off");
        }
        for conn in self.door.shared.conns().iter() {
            if !let_in(conn.peer, door.lan, door.tailscale) {
                conn.close();
            }
        }
        self.save_settings();
        self.notify();
        self.phone_door_follow();
        Ok(())
    }
}

impl Core {
    /// A paired phone's signed act went through: the Mac says so, always (the user's word, 19 Dec:
    /// a phone's act is never silent on the Mac).
    fn phone_acted(&self, conn: &conn::Conn, verb: &str, args: &serde_json::Value) {
        let what = match verb {
            "wait.answer" | "question.answer" | "chat.answer" => "answer",
            "session.reply" => "reply",
            "session.seen" => "seen",
            "server.start" => "serverStart",
            "server.stop" => "serverStop",
            "server.restart" => "serverRestart",
            "command.run" => "commandRun",
            "command.stop" => "commandStop",
            "card.add" => "cardAdd",
            "card.give" | "run.give" => "cardGive",
            "card.done" => "cardDone",
            "lap.pause" if args.get("paused").and_then(serde_json::Value::as_bool) == Some(false) => "lapResume",
            "lap.pause" => "lapPause",
            "lap.resume" => "lapResume",
            "lap.run" => "lapRun",
            "quiet.set" => "quiet",
            "canvas.send" => "canvasSend",
            "canvas.takeBack" => "canvasBack",
            "canvas.resume" => "canvasResume",
            "delta.send" => "delta",
            "delta.answer" => "deltaAnswer",
            "tab.write" => "write",
            "tab.new" | "tab.resume" => "tabNew",
            "tab.close" => "tabClose",
            "tab.rename" | "tab.pin" => "tab",
            // Where its notices go, and its news key, are the phone's own settings, not an act on
            // the Mac's work.
            "push.set" | "news.set" => return,
            "unpair" => "unpair",
            _ => "other",
        };
        let path = args.get("project").and_then(serde_json::Value::as_str).and_then(|key| self.phone_project(key));
        let path = path.or_else(|| args.get("id").and_then(serde_json::Value::as_str).filter(|_| verb.starts_with("canvas.")).and_then(|id| self.phone_canvas_project(id))).unwrap_or_default();
        let name = if path.is_empty() { "Pitwall".to_string() } else { signals_name(self, &path) };
        let body = crate::i18n::t!(&format!("core.phone.acted.{what}"), device = conn.name.as_str(), project = name.as_str());
        let signal = super::signals::Signal { kind: super::signals::SignalKind::PhoneActed, path, name: name.clone(), detail: Some(conn.name.clone()), agent: crate::agent::Agent::default() };
        self.signal_phone(signal, name, body);
    }
}

fn signals_name(core: &Core, path: &str) -> String {
    super::signals::name_of(&core.lock(), path)
}

/// The door's accept loop, until the settings make a new one (`generation`) or the core goes.
fn accept(core: Weak<Core>, listener: TcpListener, generation: u64) {
    loop {
        let Some(strong) = core.upgrade() else {
            return;
        };
        if strong.door.shared.generation.load(Ordering::SeqCst) != generation {
            return;
        }
        match listener.accept() {
            Ok((stream, peer)) => {
                let (lan, tailscale) = {
                    let settings = &strong.lock().settings.phone_door;
                    (settings.lan, settings.tailscale)
                };
                if !let_in(peer.ip(), lan, tailscale) {
                    drop(stream);
                    continue;
                }
                // So many at once at most, handshakes and phones together.
                let shared = Arc::clone(&strong.door.shared);
                if shared.serving.fetch_add(1, Ordering::SeqCst) >= SERVING_MAX {
                    shared.serving.fetch_sub(1, Ordering::SeqCst);
                    drop(stream);
                    continue;
                }
                let core = Arc::downgrade(&strong);
                let spawned = thread::Builder::new().name("phone-conn".into()).spawn({
                    let shared = Arc::clone(&shared);
                    move || {
                        conn::serve(core, stream, peer.ip(), generation);
                        shared.serving.fetch_sub(1, Ordering::SeqCst);
                    }
                });
                if spawned.is_err() {
                    shared.serving.fetch_sub(1, Ordering::SeqCst);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                drop(strong);
                thread::sleep(Duration::from_millis(200));
            }
            Err(_) => {
                drop(strong);
                thread::sleep(Duration::from_millis(500));
            }
        }
    }
}

#[cfg(test)]
mod door_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// One answer a dialog, whoever taps twice; the next one drawn just like it is another.
    #[test]
    fn a_dialog_is_answered_once_until_it_left_the_screen() {
        let dir = tempfile::tempdir().unwrap();
        let door = Door::new(dir.path().to_path_buf());
        assert!(door.shared.answer_once(1, "p"));
        assert!(!door.shared.answer_once(1, "p"));
        // Another dialog, or another tab, going takes nothing from it.
        door.shared.answered_gone(1, "q");
        door.shared.answered_gone(2, "p");
        assert!(!door.shared.answer_once(1, "p"));
        door.shared.answered_gone(1, "p");
        assert!(door.shared.answer_once(1, "p"));
    }

    #[test]
    fn paths_and_who_comes_in() {
        assert_eq!(path_of("192.168.1.4".parse().unwrap()), Some("lan"));
        assert_eq!(path_of("10.0.0.2".parse().unwrap()), Some("lan"));
        assert_eq!(path_of("100.101.1.2".parse().unwrap()), Some("tailscale"));
        assert_eq!(path_of("100.200.1.2".parse().unwrap()), None);
        assert_eq!(path_of("8.8.8.8".parse().unwrap()), None);
        assert_eq!(path_of("fd7a:115c:a1e0::1".parse().unwrap()), Some("tailscale"));
        assert!(!let_in("8.8.8.8".parse().unwrap(), true, true));
        assert!(!let_in("192.168.1.4".parse().unwrap(), false, true));
        assert!(let_in("100.101.1.2".parse().unwrap(), false, true));
        assert!(!let_in("100.101.1.2".parse().unwrap(), true, false));
    }

    /// Windows: the process the shell waits for stands for the agent, and nothing started there
    /// later does, though the tree looks the same (`start /b claude` at the prompt).
    #[test]
    fn on_windows_only_what_pitwall_started_stands_for_the_agent() {
        let process = |parent: u32, line: &str| crate::process::ProcessInfo { parent, line: line.into(), name: String::new(), program: String::new() };
        let own = |process: &crate::process::ProcessInfo| process.line.contains("codex.exe");
        let opened = 1_000_000;
        // npm's shim: `cmd /K codex` waits for `node`, which runs Codex.
        let mut table = HashMap::from([(10, process(1, "cmd.exe /K codex")), (11, process(10, "node codex.js")), (12, process(11, "codex.exe"))]);
        let began = |pid: u32| Some(if pid == 30 { opened + 600_000 } else { opened + 400 });
        assert_eq!(started_agent(&table, 10, &[opened], own, began), Some((11, opened + 400)));
        // Only started by its launcher so far, or its launcher gone: not found.
        table.remove(&12);
        assert_eq!(started_agent(&table, 10, &[opened], own, began), None);
        table.remove(&11);
        table.insert(12, process(11, "codex.exe"));
        assert_eq!(started_agent(&table, 10, &[opened], own, began), None);
        // Started by hand after the first one ended: the shell may be at its prompt.
        table.insert(30, process(10, "codex.exe"));
        assert_eq!(started_agent(&table, 10, &[opened], own, began), None);
        // Started again there by Pitwall, its line typed at the prompt.
        assert_eq!(started_agent(&table, 10, &[opened, opened + 599_800], own, began), Some((30, opened + 600_000)));
        // One whose start can't be told is none; nor is one of another tab.
        assert_eq!(started_agent(&table, 10, &[opened, opened + 599_800], own, |_| None), None);
        assert_eq!(started_agent(&table, 99, &[opened, opened + 599_800], own, began), None);
    }

    /// The guard's own look on Windows: the agent's process, by when it began, until it ends.
    #[cfg(windows)]
    #[test]
    fn a_guard_is_lost_with_its_process() {
        let mut child = crate::process::command("ping").args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let began = crate::process::started_at(child.id());
        assert!(began.is_some());
        let guard = conn::Guard { shell: 1, group: Some(child.id()), began, until: None };
        assert!(!guard.lost());
        assert!(conn::Guard { began: Some(1), ..guard }.lost(), "another process with its pid stood for it");
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(guard.lost());
    }

    #[test]
    fn a_virtual_adapters_address_is_told_only_without_a_routed_one() {
        let ip = |text: &str| text.parse::<std::net::Ipv4Addr>().unwrap();
        let (home, wsl, tail) = (ip("192.168.1.4"), ip("172.24.0.1"), ip("100.101.1.2"));
        assert_eq!(reachable(vec![(wsl, false), (home, true), (tail, false)]), vec![home, tail]);
        assert_eq!(reachable(vec![(wsl, false), (tail, false)]), vec![wsl, tail]);
    }

    /// A phone that may see no shell watches an agent's tab while its agent is up, or about to
    /// be: a tab just opened and a session resting wait for it (Codex's fifth review found both
    /// refused), its agent is found by its group before its session is written down, and a tab
    /// whose agent ended is refused.
    #[cfg(unix)]
    #[test]
    fn an_agents_tab_waits_for_its_agent_and_is_refused_once_it_ended() {
        let wait_for = |mut done: Box<dyn FnMut() -> bool + '_>| {
            let end = Instant::now() + Duration::from_secs(20);
            while Instant::now() < end {
                if done() {
                    return true;
                }
                thread::sleep(Duration::from_millis(50));
            }
            false
        };
        let tmp = tempfile::tempdir().unwrap();
        let core = Core::new(
            crate::core::CoreConfig {
                registry_dir: tmp.path().join("registry"),
                claude_dir: tmp.path().join("claude").join("projects"),
                codex_home: tmp.path().join("codex"),
                antigravity_home: tmp.path().join("antigravity"),
                settings_file: tmp.path().join("config").join("settings.json"),
                claude_settings: tmp.path().join("claude").join("settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            Arc::new(|_| {}),
        );
        let alpha = tmp.path().join("alpha");
        std::fs::create_dir_all(&alpha).unwrap();
        let alpha = std::fs::canonicalize(alpha).unwrap().to_string_lossy().into_owned();
        core.add_project(&alpha).unwrap();
        let tab = core.open_terminal(&alpha, false, Some((80, 24))).unwrap().id;
        core.lock().terminal_list.iter_mut().find(|view| view.id == tab).unwrap().kind = "claude".into();
        assert!(wait_for(Box::new(|| !core.terminal_buffer(tab).data.is_empty() && !core.terminal_busy(tab, &mut None))), "the shell never came up");
        let shell = core.terminal_shells().into_iter().find(|(_, id, _)| *id == tab).map(|(shell, ..)| shell).unwrap();

        let guard = core.phone_agent_guard(tab, "claude").expect("a tab just opened was refused");
        assert_eq!((guard.shell, guard.group), (shell, None));
        assert!(guard.until.is_some());

        core.write_terminal(tab, "sh -c 'while :; do sleep 1; done' claude\r");
        let mut agent = None;
        assert!(
            wait_for(Box::new(|| {
                agent = crate::process::process_table().and_then(|table| table.iter().find(|(_, info)| info.parent == shell && info.line.starts_with("sh -c ") && info.line.ends_with(" claude")).map(|(pid, _)| *pid));
                agent.is_some()
            })),
            "the stand-in never ran"
        );
        let agent = agent.unwrap();
        // SAFETY: getpgid only reads the process table.
        let group = u32::try_from(unsafe { libc::getpgid(agent as libc::pid_t) }).unwrap();
        assert!(wait_for(Box::new(|| core.phone_agent_guard(tab, "claude").is_ok_and(|guard| guard.group == Some(group)))), "its agent was never found");
        assert_eq!(conn::tests::held_until_pinned(core.phone_agent_guard(tab, "claude").unwrap()), (0, 2, true));

        // SAFETY: a signal to the stand-in this test started.
        unsafe { libc::kill(agent as libc::pid_t, libc::SIGKILL) };
        assert!(wait_for(Box::new(|| crate::process::terminal_group(shell) == Some(shell))), "the shell never took the terminal back");
        core.age_terminal(tab, AGENT_GRACE);
        assert!(core.phone_agent_guard(tab, "claude").is_err(), "a tab whose agent ended was watched");

        core.lock().terminal_list.iter_mut().find(|view| view.id == tab).unwrap().rest = Some(crate::core::RestState::Resting);
        let resting = core.phone_agent_guard(tab, "claude").expect("a resting session was refused");
        assert_eq!((resting.group, resting.until), (None, None));
        core.close_terminal(tab);
    }

    /// Keys judged for an agent never reach its shell: they waited in a full input queue, the
    /// agent ended, and what was left of them is dropped, its commands never run.
    #[cfg(unix)]
    #[test]
    fn keys_for_an_agent_that_ended_never_reach_its_shell() {
        let wait_for = |done: &mut dyn FnMut() -> bool| {
            let until = Instant::now() + Duration::from_secs(20);
            while Instant::now() < until {
                if done() {
                    return true;
                }
                thread::sleep(Duration::from_millis(20));
            }
            false
        };
        let tmp = tempfile::tempdir().unwrap();
        let core = Core::new(
            crate::core::CoreConfig {
                registry_dir: tmp.path().join("registry"),
                claude_dir: tmp.path().join("claude").join("projects"),
                codex_home: tmp.path().join("codex"),
                antigravity_home: tmp.path().join("antigravity"),
                settings_file: tmp.path().join("config").join("settings.json"),
                claude_settings: tmp.path().join("claude").join("settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            Arc::new(|_| {}),
        );
        let alpha = tmp.path().join("alpha");
        std::fs::create_dir_all(&alpha).unwrap();
        let alpha = std::fs::canonicalize(alpha).unwrap();
        core.add_project(&alpha.to_string_lossy()).unwrap();
        let tab = core.open_terminal(&alpha.to_string_lossy(), false, Some((80, 24))).unwrap().id;
        assert!(wait_for(&mut || !core.terminal_buffer(tab).data.is_empty() && !core.terminal_busy(tab, &mut None)), "the shell never came up");
        let shell = core.terminal_shells().into_iter().find(|(_, id, _)| *id == tab).map(|(shell, ..)| shell).unwrap();

        // An agent that reads nothing, as one hung or starting does, and then ends.
        core.write_terminal(tab, "sh -c 'stty raw -echo; echo up-$((40+2)); sleep 2; stty sane'\r");
        assert!(wait_for(&mut || core.terminal_buffer(tab).data.contains("up-42")), "the stand-in never ran");
        let keys = format!("{}\rtouch leaked\r", ":\r".repeat(3000));
        let group = crate::process::terminal_group(shell).filter(|group| *group != shell).expect("the stand-in isn't in front");
        assert!(core.phone_write(tab, &keys, KeysFor::Agent(pitwall_hold::proto::Owner { pid: group, stamp: None })));
        assert!(wait_for(&mut || crate::process::terminal_group(shell) == Some(shell)), "the stand-in never ended");
        thread::sleep(Duration::from_secs(2));
        // The user's own next command: the shell reads on.
        core.write_terminal(tab, "\rtouch mine\r");
        assert!(wait_for(&mut || alpha.join("mine").exists()), "the shell takes no more input");
        assert!(!alpha.join("leaked").exists(), "keys meant for the agent ran in its shell");
        core.close_terminal(tab);
    }
}
