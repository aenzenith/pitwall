//! Pictures of a project's own pages, for "Önce / Sonra": what the pages the user listed look like
//! as a card is given and once it is done (`core/captures.rs` says when, and keeps them).
//!
//! The page is the project's, so it is trusted with nothing. It is drawn in a web view made here
//! from the system's own engine, never in one of Tauri's windows: there is no message channel, no
//! script and no key of Pitwall's in it, so it has no way to call a command. The view is held to
//! one origin, the project's local address: it goes nowhere else (a redirect out is told, never
//! followed), opens no window, downloads nothing and gets no camera, microphone or place. It is on
//! no screen, one at a time, and gone after the pictures are taken.
//!
//! Only an address of this computer or its private network is opened. Its name is looked up right
//! before each page is asked for, and again before and after each picture, which goes when that look
//! fails: the engine makes its own connection, so the address is checked, never pinned. A certificate
//! that isn't valid is taken from this computer alone. A page that turned out to be a sign-in, an
//! error or another page is told as that (`Why`), never shown as the page asked for.
//!
//! The steps run on a thread of their own (`Lens::take`); what touches the view runs on the app's main
//! thread (`Main`), which each system's part expects (`platform`).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs, UdpSocket};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::Url;

pub mod diff;

#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod platform;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod platform;

/// Runs a step on the app's main thread, soon.
pub type Main = Arc<dyn Fn(Box<dyn FnOnce() + Send>) + Send + Sync>;

/// How tall the view stands before a page is measured, by its width.
fn view_height(width: u32) -> u32 {
    if width < 600 {
        844
    } else {
        800
    }
}

/// The picture's pixels for one of the page's: a phone's width is drawn as sharp as a phone does.
fn density(width: u32) -> u32 {
    if width < 600 {
        2
    } else {
        1
    }
}

/// The tallest part of a page that is taken.
pub const TALLEST: u32 = 6000;
/// The longest a page is waited for once it was asked for.
const LOAD_WITHIN: Duration = Duration::from_secs(20);
/// How long a page's pictures and fonts are waited for once it stands at its whole height.
const DRAWN_WITHIN: Duration = Duration::from_millis(1500);
/// The longest a question to the page or a picture takes.
const ANSWER_WITHIN: Duration = Duration::from_secs(5);
/// The longest a name is looked up.
const LOOK_UP_WITHIN: Duration = Duration::from_secs(3);

/// How often the address of an open sign-in window is looked up again.
const LOOK_AGAIN: Duration = Duration::from_secs(5);

/// Why a page has no picture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "why")]
pub enum Why {
    /// The project's dev server isn't running.
    Stopped,
    /// The project has no address to open.
    NoAddress,
    /// Its address is neither this computer's nor its private network's.
    NotLocal { host: String },
    /// Another computer answers there, with a certificate that isn't valid.
    Certificate { host: String },
    /// Another project's server answers at its address.
    OtherServer { project: String },
    /// Pitwall's own pages.
    Own,
    /// Nothing answers there.
    Closed,
    /// The page answered with an error.
    Status { code: u16 },
    /// It asks to sign in.
    SignIn,
    /// It went to another page (`to`: its path, or the other address).
    Elsewhere { to: String },
    /// It didn't come in the time there was.
    Slow,
    /// Anything else.
    Failed,
}

/// One page at one width, in PNG.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub png: Vec<u8>,
    /// What the server answered with.
    pub status: u16,
}

pub struct Shot {
    pub page: String,
    pub width: u32,
    pub taken: Result<Picture, Why>,
}

/// What to take.
#[derive(Debug, Clone)]
pub struct Job {
    /// The project's address: its origin is the only one the view may show.
    pub address: Url,
    pub pages: Vec<String>,
    pub widths: Vec<u32>,
    /// How long a page is left to settle once it loaded.
    pub wait: Duration,
    /// Where the project's own sign-in is kept, when it has one (`SignIn`).
    pub sign_in: Option<SignIn>,
    /// Nothing is taken after it.
    pub until: Instant,
}

impl Job {
    /// Every shot of it missed, for the same reason.
    pub fn miss(&self, why: &Why, sink: &dyn Sink) {
        self.pages.iter().for_each(|page| self.miss_page(page, why, sink));
    }

    fn miss_page(&self, page: &str, why: &Why, sink: &dyn Sink) {
        self.widths.iter().for_each(|width| sink.took(Shot { page: page.to_string(), width: *width, taken: Err(why.clone()) }));
    }
}

/// A project's own sign-in: a store of the engine's that only its captures use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignIn {
    /// 32 hexadecimal digits told from the project's folder: the store's name on macOS.
    pub id: String,
    /// Its folder beside the settings: the store itself, but on macOS, where WebKit keeps it.
    pub folder: PathBuf,
}

impl SignIn {
    /// Beside the folder while the sign-in is being deleted, and until it is sure to be gone.
    pub fn marker(&self) -> PathBuf {
        self.folder.with_extension("forget")
    }

    /// There is one, and it isn't to be deleted.
    pub fn stands(&self) -> bool {
        self.folder.is_dir() && !self.marker().exists()
    }
}

/// What the view is opened with.
struct View {
    pub origin: Url,
    pub width: u32,
    pub height: u32,
    pub sign_in: Option<SignIn>,
    /// The origin is this computer's: its server's certificate is taken as it is.
    pub any_certificate: bool,
    /// The title of the window the user signs in at; none: a view on no screen.
    pub shown: Option<String>,
}

/// What the view says as a page loads.
#[derive(Debug, PartialEq, Eq)]
enum Word {
    /// The view stands and can be given a page.
    Ready,
    /// The page itself answered with this.
    Status(u16),
    /// It wanted to go to another origin, and wasn't let.
    Away(String),
    Loaded,
    /// Nothing answers at the address.
    Closed,
    /// Its certificate isn't valid, and wasn't taken.
    Certificate,
    Failed,
    /// The user closed the sign-in window.
    Shut,
}

/// Who a job's pictures are for.
pub trait Sink: Sync {
    /// Whether `page` is still to be taken: asked right before it is opened. One that isn't is left
    /// out.
    fn wants(&self, page: &str) -> bool;
    /// Each shot as it is there.
    fn took(&self, shot: Shot);
}

/// What the core takes pictures with: the app's own (`Eye`), or a test's.
pub trait Lens: Send + Sync {
    fn take(&self, job: &Job, sink: &dyn Sink);
    fn sign_in(&self, address: &Url, store: SignIn, title: &str) -> Result<(), Why>;
    /// False: it isn't sure to be gone.
    fn forget(&self, store: &SignIn) -> bool;
}

/// The system's own engine, its views on the app's main thread.
pub struct Eye {
    pub main: Main,
    /// Where Pitwall's own pages come from in a dev build, which no capture opens.
    pub own: Option<Url>,
}

impl Lens for Eye {
    fn take(&self, job: &Job, sink: &dyn Sink) {
        if self.own.as_ref().is_some_and(|own| same_origin(own, &job.address)) {
            return job.miss(&Why::Own, sink);
        }
        take(&self.main, job, sink);
    }

    fn sign_in(&self, address: &Url, store: SignIn, title: &str) -> Result<(), Why> {
        if self.own.as_ref().is_some_and(|own| same_origin(own, address)) {
            return Err(Why::Own);
        }
        sign_in(&self.main, address, store, title)
    }

    fn forget(&self, store: &SignIn) -> bool {
        forget(&self.main, store)
    }
}

/// Whether this system can take a page's picture.
pub fn supported() -> bool {
    platform::supported()
}

/// Whether a project's sign-in can be kept for its captures here.
pub fn signs_in() -> bool {
    platform::signs_in()
}

/// Only one page is up at a time, whoever asks.
static TURN: Mutex<()> = Mutex::new(());

/// Takes `job`'s pictures, each page at each width in the order given. Blocking, for a thread of
/// its own; what isn't there by `job.until` is told as `Why::Slow`.
fn take(main: &Main, job: &Job, sink: &dyn Sink) {
    let _turn = loop {
        match TURN.try_lock() {
            Ok(turn) => break turn,
            Err(TryLockError::Poisoned(poisoned)) => break poisoned.into_inner(),
            Err(TryLockError::WouldBlock) if Instant::now() >= job.until => return job.miss(&Why::Slow, sink),
            Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(100)),
        }
    };

    let any_certificate = match addresses(&job.address) {
        Ok(found) => own_certificate(&job.address, &found),
        Err(why) => return job.miss(&why, sink),
    };
    let Some(first) = job.widths.first() else {
        return;
    };
    // One forgotten while this waited for its turn would be made anew.
    let store = job.sign_in.clone().filter(SignIn::stands);
    // A view of its own, the one before it closed.
    let open_view = || {
        let (words, heard) = channel();
        let view = View { origin: job.address.clone(), width: *first, height: view_height(*first), sign_in: store.clone(), any_certificate, shown: None };
        main(Box::new(move || {
            platform::close();
            platform::open(view, words);
        }));
        match heard.recv_timeout(left(job.until, ANSWER_WITHIN)) {
            Ok(Word::Ready) => Ok(heard),
            _ if Instant::now() >= job.until => Err(Why::Slow),
            _ => Err(Why::Failed),
        }
    };
    let _shut = Shut(main);
    let mut heard = match open_view() {
        Ok(heard) => heard,
        Err(why) => return job.miss(&why, sink),
    };
    let mut used = false;

    for page in &job.pages {
        if Instant::now() >= job.until {
            job.miss_page(page, &Why::Slow, sink);
            continue;
        }
        if !sink.wants(page) {
            continue;
        }
        // Where only what follows `#` differs, the engine loads nothing and tells nothing: such a
        // page starts in a view that showed none.
        if used && page.contains('#') {
            match open_view() {
                Ok(anew) => heard = anew,
                Err(why) => {
                    job.miss_page(page, &why, sink);
                    continue;
                }
            }
        }
        used = true;
        match open_page(main, &heard, job, page, any_certificate) {
            Err(why) => job.miss_page(page, &why, sink),
            Ok(mut open) => {
                for width in &job.widths {
                    let taken = picture(main, *width, job.until, &mut open).map(|png| Picture { png, status: open.status });
                    sink.took(Shot { page: page.clone(), width: *width, taken });
                }
            }
        }
    }
}

/// Closes the view, however `take` ends.
struct Shut<'a>(&'a Main);

impl Drop for Shut<'_> {
    fn drop(&mut self) {
        (self.0)(Box::new(platform::close));
    }
}

/// How much of `most` is left before `until`.
fn left(until: Instant, most: Duration) -> Duration {
    until.saturating_duration_since(Instant::now()).min(most)
}

/// `page`'s address at the project's origin. None: one that leads off it.
fn address_of(origin: &Url, page: &str) -> Option<Url> {
    let url = origin.join(page).ok()?;
    same_origin(origin, &url).then_some(url)
}

pub(crate) fn same_origin(a: &Url, b: &Url) -> bool {
    matches!(a.scheme(), "http" | "https") && a.scheme() == b.scheme() && a.host() == b.host() && a.port_or_known_default() == b.port_or_known_default()
}

/// Whether the view may go to `url`: the project's own origin, or a frame's own empty page.
fn may_go(origin: &Url, url: &str, main_frame: bool) -> bool {
    if !main_frame && (url == "about:blank" || url == "about:srcdoc") {
        return true;
    }
    Url::parse(url).is_ok_and(|url| same_origin(origin, &url))
}

/// The page that is up.
struct Open<'a> {
    main: &'a Main,
    heard: &'a Receiver<Word>,
    /// What was asked for.
    url: Url,
    any_certificate: bool,
    /// What the server answered with last.
    status: u16,
}

impl Open<'_> {
    /// Whether it is still the page asked for, at an address that may be shown: a page can move, or
    /// its name lead elsewhere, at any moment.
    fn stands(&mut self) -> Result<(), Why> {
        let seen = ask(self.main, SEEN).and_then(|said| serde_json::from_str::<Value>(&said).ok()).ok_or(Why::Failed)?;
        while let Ok(word) = self.heard.try_recv() {
            match word {
                Word::Status(code) => self.status = code,
                Word::Away(to) => return Err(Why::Elsewhere { to: other_address(&to) }),
                Word::Closed => return Err(Why::Closed),
                Word::Certificate => return Err(self.certificate()),
                Word::Failed => return Err(Why::Failed),
                Word::Ready | Word::Loaded | Word::Shut => {}
            }
        }
        let now = seen["href"].as_str().and_then(|href| Url::parse(href).ok()).ok_or(Why::Failed)?;
        judge(&self.url, &now, self.status, seen["passwords"].as_u64().unwrap_or(0))?;
        near(&now, self.any_certificate)
    }

    fn certificate(&self) -> Why {
        Why::Certificate { host: self.url.host_str().unwrap_or_default().to_string() }
    }
}

/// Loads `page` and leaves it settled, or tells why there is nothing of it to show.
fn open_page<'a>(main: &'a Main, heard: &'a Receiver<Word>, job: &Job, page: &str, any_certificate: bool) -> Result<Open<'a>, Why> {
    let url = address_of(&job.address, page).ok_or_else(|| Why::Elsewhere { to: page.to_string() })?;
    near(&url, any_certificate)?;
    // What the page before still had to say.
    while heard.try_recv().is_ok() {}
    let asked = url.to_string();
    main(Box::new(move || platform::load(&asked)));

    let until = job.until.min(Instant::now() + LOAD_WITHIN);
    let mut open = Open { main, heard, url, any_certificate, status: 0 };
    loop {
        match heard.recv_timeout(left(until, LOAD_WITHIN)) {
            Ok(Word::Status(code)) => open.status = code,
            Ok(Word::Away(to)) => return Err(Why::Elsewhere { to: other_address(&to) }),
            Ok(Word::Loaded) => break,
            Ok(Word::Closed) => return Err(Why::Closed),
            Ok(Word::Certificate) => return Err(open.certificate()),
            Ok(Word::Failed) => return Err(Why::Failed),
            Ok(Word::Ready | Word::Shut) => {}
            Err(_) => return Err(Why::Slow),
        }
    }
    thread::sleep(left(job.until, job.wait));

    // A page that sent itself elsewhere from a script is judged where it ended.
    let settled = Instant::now() + left(job.until, Duration::from_secs(3));
    until_so(main, "String(document.readyState === 'complete')", settled.saturating_duration_since(Instant::now()));
    open.stands()?;
    Ok(open)
}

/// Another origin as it is told: its host, never what its address carries.
fn other_address(url: &str) -> String {
    Url::parse(url).ok().and_then(|url| url.host_str().map(str::to_string)).unwrap_or_default()
}

/// Whether what came for `asked` is the page itself, and not an error, a sign-in or another page.
/// `passwords`: the password fields that show.
fn judge(asked: &Url, now: &Url, status: u16, passwords: u64) -> Result<(), Why> {
    if status >= 400 {
        return Err(Why::Status { code: status });
    }
    if !same_origin(asked, now) {
        return Err(Why::Elsewhere { to: now.host_str().unwrap_or_default().to_string() });
    }
    let path = |url: &Url| url.path().trim_end_matches('/').to_string();
    let moved = path(asked) != path(now);
    // A page of an app that keeps its pages after `#` (`/#/orders`).
    let (wanted, stands) = (after_hash(asked), after_hash(now));
    let turned = wanted != stands;
    // Two of them are a new password being picked, not a sign-in.
    let asks = passwords == 1 || ((moved || turned) && passwords > 0);
    let to_sign_in = (moved && sign_in_path(now.path())) || (turned && hash_route(stands).is_some_and(sign_in_path));
    let was_asked = sign_in_path(asked.path()) || hash_route(wanted).is_some_and(sign_in_path);
    if to_sign_in || (asks && !was_asked) {
        return Err(Why::SignIn);
    }
    // Another query is another page (`?tab=2`), and so is another place after `#`; one the page wrote
    // itself where none was asked isn't.
    if moved || (asked.query().is_some() && asked.query() != now.query()) || (wanted.is_some() && turned) {
        let route = hash_route(stands).map(|route| format!("#{route}")).unwrap_or_default();
        return Err(Why::Elsewhere { to: format!("{}{route}", now.path()) });
    }
    Ok(())
}

/// What follows `#` in an address; none when nothing does.
fn after_hash(url: &Url) -> Option<&str> {
    url.fragment().filter(|text| !text.is_empty())
}

/// The page a `#` names in an app that keeps its pages there (`/orders`, `!/orders`), without what
/// it is given (`?…`); none for a place in a page.
fn hash_route(text: Option<&str>) -> Option<&str> {
    text.filter(|text| text.starts_with('/') || text.starts_with("!/")).and_then(|text| text.split(['?', '&']).next())
}

/// Whether a path is a sign-in page's by its name.
fn sign_in_path(path: &str) -> bool {
    const NAMES: &[&str] = &["login", "log-in", "signin", "sign-in", "auth", "sso", "giris", "giris-yap", "oturum-ac", "anmelden", "acceder", "iniciar-sesion", "authenticate", "wp-login.php"];
    path.split('/').any(|part| NAMES.contains(&part.to_ascii_lowercase().as_str()))
}

/// Whether `ip` is this computer's or its private network's.
pub fn local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4 == Ipv4Addr::UNSPECIFIED || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => local_ip(IpAddr::V4(v4)),
            None => v6.is_loopback() || v6.is_unspecified() || (v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80,
        },
    }
}

/// Whether `ip` is this computer's own: loopback, or an address of one of its interfaces, which the
/// system then picks to reach it from. Nothing is sent.
fn own_ip(ip: IpAddr) -> bool {
    let ip = ip.to_canonical();
    if ip.is_loopback() || ip.is_unspecified() {
        return true;
    }
    let any: IpAddr = if ip.is_ipv4() { Ipv4Addr::UNSPECIFIED.into() } else { Ipv6Addr::UNSPECIFIED.into() };
    UdpSocket::bind((any, 0))
        .and_then(|socket| {
            socket.connect((ip, 9))?;
            socket.local_addr()
        })
        .is_ok_and(|from| from.ip() == ip)
}

/// Whether `url` is served by this computer, by any of its name's addresses.
pub fn this_computers(url: &Url) -> bool {
    addresses(url).is_ok_and(|found| found.into_iter().any(own_ip))
}

/// Whether a certificate that isn't valid is taken at `url`, whose name's addresses are `found`:
/// only where nobody else can answer for this computer.
fn own_certificate(url: &Url, found: &[IpAddr]) -> bool {
    url.scheme() == "https" && found.iter().copied().all(own_ip)
}

/// Whether `url` may be shown now: every address of its name is a local one, and this computer's
/// own when any certificate of its is taken.
fn near(url: &Url, any_certificate: bool) -> Result<(), Why> {
    let found = addresses(url)?;
    if any_certificate && !own_certificate(url, &found) {
        return Err(Why::Certificate { host: url.host_str().unwrap_or_default().to_string() });
    }
    Ok(())
}

/// The addresses of `url`'s name, refused when any of them is out on the internet.
fn addresses(url: &Url) -> Result<Vec<IpAddr>, Why> {
    let host = url.host_str().unwrap_or_default().to_string();
    if !matches!(url.scheme(), "http" | "https") || host.is_empty() {
        return Err(Why::NoAddress);
    }
    let bare = host.trim_start_matches('[').trim_end_matches(']').to_string();
    let port = url.port_or_known_default().unwrap_or(80);
    let (tell, told) = channel();
    thread::spawn(move || {
        let _ = tell.send((bare.as_str(), port).to_socket_addrs().map(|all| all.map(|at| at.ip()).collect::<Vec<_>>()));
    });
    match told.recv_timeout(LOOK_UP_WITHIN) {
        Ok(Ok(all)) if !all.is_empty() && all.iter().copied().all(local_ip) => Ok(all),
        Ok(Ok(all)) if !all.is_empty() => Err(Why::NotLocal { host }),
        _ => Err(Why::Closed),
    }
}

/// Asks the page something, `script` being an expression that gives a string.
fn ask(main: &Main, script: &str) -> Option<String> {
    let (tell, told) = channel();
    let script = script.to_string();
    main(Box::new(move || platform::eval(&script, tell)));
    told.recv_timeout(ANSWER_WITHIN).ok().flatten()
}

/// Asks until the page says yes, or `within` is over.
fn until_so(main: &Main, script: &str, within: Duration) {
    let until = Instant::now() + within;
    while Instant::now() < until {
        if ask(main, script).as_deref() == Some("true") {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// The page that is up, at `width` and its whole height.
fn picture(main: &Main, width: u32, until: Instant, open: &mut Open) -> Result<Vec<u8>, Why> {
    if Instant::now() >= until {
        return Err(Why::Slow);
    }
    let tall = view_height(width);
    let size = move |height: u32| -> Box<dyn FnOnce() + Send> { Box::new(move || platform::size(width, height, density(width))) };
    ask(main, UNPIN);
    main(size(tall));
    until_so(main, &format!("String(innerWidth === {width} && innerHeight === {tall})"), DRAWN_WITHIN);

    let whole = ask(main, MEASURE).and_then(|said| said.parse::<f64>().ok()).ok_or(Why::Failed)?;
    let height = (whole.ceil().max(0.0) as u32).clamp(tall, TALLEST);
    if height > tall {
        main(size(height));
        until_so(main, &format!("String(innerHeight === {height})"), DRAWN_WITHIN);
    }
    until_so(main, DRAWN, left(until, DRAWN_WITHIN));
    open.stands()?;

    let (tell, told) = channel();
    main(Box::new(move || platform::snap(width, height, density(width), tell)));
    let raw = told.recv_timeout(ANSWER_WITHIN).ok().flatten().ok_or(Why::Failed)?;
    near(&open.url, open.any_certificate)?;
    // Off the main thread: a tall page takes a while to pack.
    let png = raw.png().ok_or(Why::Failed)?;
    if Instant::now() > until + ANSWER_WITHIN {
        return Err(Why::Slow);
    }
    Ok(png)
}

/// Shows the window the user signs in at, for the project's own origin alone, with its own store.
/// Blocking until it is closed: by the user, or here once its address may no longer be shown. An
/// error: it couldn't be opened, one is open already, or why it was closed.
fn sign_in(main: &Main, address: &Url, store: SignIn, title: &str) -> Result<(), Why> {
    static OPEN: Mutex<()> = Mutex::new(());
    let Ok(_open) = OPEN.try_lock() else {
        main(Box::new(platform::front));
        return Err(Why::Failed);
    };
    let any_certificate = own_certificate(address, &addresses(address)?);
    let (words, heard) = channel();
    let view = View { origin: address.clone(), width: 1000, height: 760, sign_in: Some(store), any_certificate, shown: Some(title.to_string()) };
    main(Box::new(move || platform::open(view, words)));
    if !matches!(heard.recv_timeout(ANSWER_WITHIN), Ok(Word::Ready)) {
        main(Box::new(platform::close_shown));
        return Err(Why::Failed);
    }
    let url = address.to_string();
    main(Box::new(move || platform::load_shown(&url)));
    loop {
        let left = match heard.recv_timeout(LOOK_AGAIN) {
            Ok(Word::Shut) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Ok(Word::Certificate) => Err(Why::Certificate { host: address.host_str().unwrap_or_default().to_string() }),
            // A name that can't be looked up for a moment leads nowhere.
            Ok(Word::Loaded) | Err(RecvTimeoutError::Timeout) => near(address, any_certificate).or_else(|why| if why == Why::Closed { Ok(()) } else { Err(why) }),
            Ok(_) => Ok(()),
        };
        if left.is_err() {
            main(Box::new(platform::close_shown));
            return left;
        }
    }
}

/// Deletes a project's sign-in, its folder last. Blocking. False: the system didn't say it is gone,
/// or something of it is still there.
fn forget(main: &Main, store: &SignIn) -> bool {
    let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    main(Box::new(|| {
        platform::close();
        platform::close_shown();
    }));
    // The store is in use until the view is let go of, a moment after it closed.
    let mut tries = 0;
    loop {
        let (tell, told) = channel();
        let id = store.id.clone();
        main(Box::new(move || platform::forget(&id, tell)));
        match told.recv_timeout(ANSWER_WITHIN) {
            Ok(true) => break,
            Ok(false) if tries < 10 => thread::sleep(Duration::from_millis(300)),
            _ => return false,
        }
        tries += 1;
    }
    // The engine lets go of its files a moment after its view.
    for _ in 0..25 {
        match std::fs::remove_dir_all(&store.folder) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => thread::sleep(Duration::from_millis(200)),
            _ => return true,
        }
    }
    false
}

/// A word to a waiting step; it may have left.
fn tell<T>(to: &Sender<T>, word: T) {
    let _ = to.send(word);
}

/// Run in the page before its own scripts: it holds still (what moves ends at once, and it is told
/// the user wants less motion), so that two pictures differ only in what changed. A sheet of the
/// page's own script goes past a policy that forbids style elements.
const STILL: &str = r#"(() => {
  const own = { pins: [], settled: false, still() {} };
  Object.defineProperty(window, '__pitwallStill', { value: own });
  try {
    const sheet = new CSSStyleSheet();
    sheet.replaceSync('*,*::before,*::after{animation-duration:1ms!important;animation-delay:0s!important;animation-iteration-count:1!important;transition:none!important;caret-color:transparent!important;scroll-behavior:auto!important}');
    own.still = () => {
      if (!document.adoptedStyleSheets.includes(sheet)) document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
    };
    own.still();
  } catch {}
  const asked = window.matchMedia.bind(window);
  window.matchMedia = (query) => {
    const motion = /prefers-reduced-motion\s*(:\s*([a-z-]+))?/.exec(query);
    return motion ? asked(motion[2] === 'no-preference' ? 'not all' : 'all') : asked(query);
  };
})();"#;

const SEEN: &str = r#"JSON.stringify({
  href: location.href,
  passwords: [...document.querySelectorAll('input[type="password"]')].filter((field) => field.getClientRects().length && getComputedStyle(field).visibility !== 'hidden').length,
})"#;

/// Gives the elements `MEASURE` held back their own heights.
const UNPIN: &str = r#"(() => {
  const own = window.__pitwallStill;
  if (own) for (const [element, style] of own.pins.splice(0)) element.style.cssText = style;
  return 'true';
})()"#;

/// The page's whole height. The view then grows to it, and what is as tall as the view (`100vh`)
/// would grow along: each such element is held to the height it has now, as the view grows.
const MEASURE: &str = r#"(() => {
  const own = window.__pitwallStill;
  own?.still();
  scrollTo(0, 0);
  const root = document.documentElement;
  const whole = Math.max(root.scrollHeight, document.body?.scrollHeight ?? 0);
  const settle = () => requestAnimationFrame(() => requestAnimationFrame(() => {
    if (own) own.settled = true;
  }));
  if (own) own.settled = false;
  if (!own || whole <= innerHeight) {
    settle();
  } else {
    const stood = [...document.querySelectorAll('body, body *')].slice(0, 8000).filter((element) => element instanceof HTMLElement).map((element) => [element, element.getBoundingClientRect().height]);
    const stands = innerHeight;
    addEventListener('resize', function grew() {
      // One of the change of width before it may still be on its way.
      if (innerHeight === stands) return;
      removeEventListener('resize', grew);
      const grown = stood.filter(([element, height]) => element.getBoundingClientRect().height > height + 1);
      for (const [element, height] of grown) {
        own.pins.push([element, element.style.cssText]);
        element.style.setProperty('box-sizing', 'border-box', 'important');
        element.style.setProperty('min-height', '0', 'important');
        element.style.setProperty('height', height + 'px', 'important');
      }
      settle();
    });
  }
  return String(whole);
})()"#;

const DRAWN: &str = r#"String((window.__pitwallStill?.settled ?? true) && [...document.images].every((image) => image.complete) && document.fonts.status === 'loaded')"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    /// The view goes nowhere but the project's own origin, whatever a page or a listed path asks
    /// for: a page of the web in it would be drawn, and its picture sent to an agent, unseen.
    #[test]
    fn the_view_stays_at_the_projects_origin() {
        let own = url("http://paddock.test:8000/");
        for (to, main_frame, goes) in [
            ("http://paddock.test:8000/laps?x=1", true, true),
            ("http://paddock.test/", true, false),
            ("https://paddock.test:8000/", true, false),
            ("http://paddock.test.evil.com:8000/", true, false),
            ("http://paddock.test:8000@evil.com/", true, false),
            ("http://example.com/", false, false),
            ("about:blank", true, false),
            ("about:srcdoc", false, true),
            ("file:///etc/passwd", true, false),
            ("pitwall-canvas://localhost/x/", true, false),
            ("tauri://localhost/", true, false),
            ("ipc://localhost/start", false, false),
            ("javascript:alert(1)", true, false),
        ] {
            assert_eq!(may_go(&own, to, main_frame), goes, "{to}");
        }
        for page in ["//evil.com/", "https://evil.com/", "\\\\evil.com", "file:///etc/passwd", "javascript:1"] {
            assert_eq!(address_of(&own, page), None, "{page}");
        }
        assert_eq!(address_of(&own, "/laps?x=1").as_ref().map(Url::as_str), Some("http://paddock.test:8000/laps?x=1"));
    }

    /// Only this computer's and its private network's addresses are opened, whatever the name.
    #[test]
    fn an_address_on_the_internet_is_not_taken() {
        for (ip, local) in [
            ("127.0.0.1", true),
            ("192.168.1.4", true),
            ("100.90.1.2", true),
            ("::1", true),
            ("fd7a::1", true),
            ("::ffff:10.0.0.1", true),
            ("8.8.8.8", false),
            ("172.32.0.1", false),
            ("100.128.0.1", false),
            ("::ffff:8.8.8.8", false),
            ("2606:4700::1111", false),
        ] {
            assert_eq!(local_ip(ip.parse().unwrap()), local, "{ip}");
        }
        assert_eq!(near(&url("https://8.8.8.8/"), false), Err(Why::NotLocal { host: "8.8.8.8".into() }));
        assert_eq!(near(&url("http://[2606:4700::1111]/"), false), Err(Why::NotLocal { host: "[2606:4700::1111]".into() }));
        assert_eq!(near(&url("http://127.0.0.1:3000/"), false), Ok(()));
        assert_eq!(near(&url("file:///etc/passwd"), false), Err(Why::NoAddress));
        // Any certificate is taken from this computer alone. 192.0.2.1 is nobody's.
        assert_eq!([own_ip("127.0.0.1".parse().unwrap()), own_ip("::1".parse().unwrap()), own_ip("192.0.2.1".parse().unwrap())], [true, true, false]);
        for (text, taken) in [("https://127.0.0.1/", true), ("http://127.0.0.1/", false)] {
            assert_eq!(own_certificate(&url(text), &addresses(&url(text)).unwrap()), taken, "{text}");
        }
        assert!(!own_certificate(&url("https://paddock.test/"), &["127.0.0.1".parse().unwrap(), "192.0.2.1".parse().unwrap()]));
    }

    /// A sign-in, an error or another page is never told as the page asked for.
    #[test]
    fn only_the_page_asked_for_is_taken() {
        let at = |path: &str| url(&format!("http://localhost:3000{path}"));
        let elsewhere = |to: &str| Err(Why::Elsewhere { to: to.into() });
        for (asked, now, status, passwords, said) in [
            ("/laps", at("/laps"), 200, 0, Ok(())),
            ("/laps", at("/laps/"), 200, 0, Ok(())),
            ("/laps", at("/laps?page=1"), 200, 0, Ok(())),
            ("/laps?tab=2", at("/laps?tab=2"), 200, 0, Ok(())),
            ("/laps?tab=2", at("/laps?tab=1"), 200, 0, elsewhere("/laps")),
            ("/laps?tab=2", at("/laps"), 200, 0, elsewhere("/laps")),
            ("/#/laps", at("/#/laps"), 200, 0, Ok(())),
            ("/#/laps", at("/#/login?next=/laps"), 200, 1, Err(Why::SignIn)),
            ("/#/laps", at("/#/login"), 200, 0, Err(Why::SignIn)),
            ("/", at("/#/login"), 200, 0, Err(Why::SignIn)),
            ("/#/login", at("/#/login"), 200, 1, Ok(())),
            ("/#/laps", at("/#/home?token=1"), 200, 0, elsewhere("/#/home")),
            ("/#/laps", at("/"), 200, 0, elsewhere("/")),
            ("/", at("/#/home"), 200, 0, Ok(())),
            ("/laps#top", at("/laps#login"), 200, 0, elsewhere("/laps")),
            ("/laps", at("/laps"), 500, 0, Err(Why::Status { code: 500 })),
            ("/laps", at("/login?next=/laps"), 200, 1, Err(Why::SignIn)),
            ("/laps", at("/login"), 200, 0, Err(Why::SignIn)),
            ("/laps", at("/laps"), 200, 1, Err(Why::SignIn)),
            ("/login", at("/login"), 200, 1, Ok(())),
            ("/laps", at("/laps"), 200, 2, Ok(())),
            ("/laps", at("/home"), 200, 0, elsewhere("/home")),
            ("/laps", url("https://example.com/laps"), 200, 0, elsewhere("example.com")),
        ] {
            assert_eq!(judge(&at(asked), &now, status, passwords), said, "{asked} {now} {status} {passwords}");
        }
    }
}
