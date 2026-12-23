//! The holder on a real Windows (CONTRACT.md §14), no Pitwall around it: a detached holder, its
//! ConPTY, its pipe and access lists, a kept session, a crash, a job around Pitwall, and that
//! nothing is left at the end. The twin of `hold.rs`, which is unix's. It is a program of its own
//! (`harness = false`), since it starts itself again as the Pitwall that goes and as a chat's
//! process. Every wait looks until it sees what it waits for, up to a bound, and a watchdog ends
//! the whole of it. What starts the tests may keep them in a job no process leaves (a CI runner's):
//! what needs a holder on its own is then left out, and said so.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    probe::main();
}

#[cfg(windows)]
mod probe {
    use std::ffi::c_void;
    use std::io::{BufRead, Write};
    use std::os::windows::io::AsRawHandle;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::ptr::{null, null_mut};
    use std::sync::mpsc::Receiver;
    use std::time::{Duration, Instant};

    use pitwall_hold::auth;
    use pitwall_hold::child::Spawn;
    use pitwall_hold::client::{self, Client, ConnectError, Event, Hello};
    use pitwall_hold::launch::{self, Boot, Ready};
    use pitwall_hold::link_win::user_sid;
    use pitwall_hold::meta::{self, Life, Meta};
    use pitwall_hold::proto::{Ctl, ExitInfo, Intent, Kind, State};
    use pitwall_hold::wire::Dir;
    use serde_json::{json, Value};
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Security::Authorization::{ConvertStringSidToSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{
        EqualSid, GetAce, ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    };

    const WAIT: Duration = Duration::from_secs(60);
    /// The whole of it, whatever hangs.
    const LIMIT: Duration = Duration::from_secs(15 * 60);
    const TURKISH: &str = "ÇĞİÖŞÜ-çğıöşü";
    type Outcome = Result<(), String>;

    /// The folder of the tests that run, for what the watchdog has to end.
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

    pub fn main() {
        std::thread::spawn(|| {
            std::thread::sleep(LIMIT);
            eprintln!("the holder's tests didn't end in time");
            // The holders outlive this process; each takes its child's whole job with it.
            for meta in DIR.get().map(|dir| meta::list(&dir.join("hold"))).unwrap_or_default() {
                end_process(meta.pid, &meta.stamp);
            }
            std::process::exit(1);
        });
        let args: Vec<String> = std::env::args().skip(1).collect();
        match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
            ["pipe-child", dir] => pipe_child(Path::new(dir)),
            ["step", dir, what] => step(Path::new(dir), what),
            _ => all(),
        }
    }

    /// Looks until `look` has it, up to `WAIT`.
    fn until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> Result<T, String> {
        let end = Instant::now() + WAIT;
        loop {
            if let Some(found) = look() {
                return Ok(found);
            }
            if Instant::now() >= end {
                return Err(format!("never seen: {what}"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    // ---- The stand-in for Pitwall, a process of its own that starts a holder and goes ----

    struct Held {
        client: Client,
        events: Receiver<Event>,
        ready: Ready,
        id: String,
        child: u32,
    }

    fn files() -> (PathBuf, Vec<PathBuf>) {
        let conpty = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("windows").join("conpty");
        (PathBuf::from(env!("CARGO_BIN_EXE_pitwall-hold")), vec![conpty.join("conpty.dll"), conpty.join("OpenConsole.exe")])
    }

    fn text(error: impl std::fmt::Display) -> String {
        error.to_string()
    }

    /// Launches a holder as Pitwall would and starts `argv` in it.
    fn open(dir: &Path, kind: Kind, argv: &[&str]) -> Result<Held, String> {
        let (binary, beside) = files();
        let (bin, sha) = launch::install(&binary, &beside, dir).map_err(|e| format!("copy: {e}"))?;
        let token = auth::random(32);
        let boot = Boot {
            v: 1,
            id: format!("{}-{}", auth::hex(&auth::random(8)), auth::hex(&auth::random(8))),
            dir: dir.join("hold"),
            token: auth::hex(&token),
            kind,
            spawn: Spawn {
                argv: argv.iter().map(|a| a.to_string()).collect(),
                env: std::env::vars().collect(),
                cwd: std::env::var("SystemRoot").ok(),
                cols: 80,
                rows: 24,
                login: false,
            },
            intent: Intent::End,
            tab: json!({ "project": "test" }),
            bin: sha,
            tied: false,
            model: true,
        };
        let ready = launch::launch(&bin, &boot).map_err(|e| format!("launch: {e}"))?;
        if !ready.ok {
            return Err(format!("launch: {:?}", ready.error));
        }
        let endpoint = ready.endpoint.clone().ok_or("no endpoint")?;
        let hello = Hello { id: &boot.id, token: &token, cid: auth::random_u64() >> 1, take: false, intent: Intent::End };
        let (client, events) = client::connect(&endpoint, &hello).map_err(|e| format!("connect: {e:?}"))?;
        let started = client.call(|op| Ctl::Start { op }, WAIT).map_err(|e| format!("Start: {e:?} {}", trace(&client)))?;
        let child = started.get("child").and_then(Value::as_u64).unwrap_or(0) as u32;
        Ok(Held { client, events, ready, id: boot.id, child })
    }

    fn trace(client: &Client) -> String {
        client.call(|op| Ctl::Trace { op }, WAIT).map(|v| v.to_string()).unwrap_or_default()
    }

    fn found(dir: &Path, id: &str) -> Option<Meta> {
        meta::list(&dir.join("hold")).into_iter().find(|meta| meta.id == id)
    }

    /// Takes a holder back; one whose Pitwall just went may still count it as connected.
    fn attach(meta: &Meta) -> Result<Held, String> {
        let token = auth::unhex(&meta.token).ok_or("no secret")?;
        let hello = Hello { id: &meta.id, token: &token, cid: auth::random_u64() >> 1, take: false, intent: Intent::End };
        let (client, events) = until("the holder free to take", || client::connect(&meta.endpoint, &hello).ok())?;
        let child = client.welcome.child.unwrap_or(0);
        let ready = Ready { v: 1, ok: true, pid: Some(meta.pid), endpoint: Some(meta.endpoint.clone()), tied: meta.tied, scope: false, error: None };
        Ok(Held { client, events, ready, id: meta.id.clone(), child })
    }

    impl Held {
        fn holder(&self) -> u32 {
            self.ready.pid.unwrap_or(0)
        }

        fn write(&self, what: &str) -> Result<(), String> {
            self.client.input(what.as_bytes(), None, WAIT).map(|_| ()).map_err(|e| format!("write: {e:?}"))
        }

        /// The screen as text, its escape sequences dropped, and the lines above it.
        fn screen(&self) -> Result<String, String> {
            let shot = self.client.call(|op| Ctl::Snapshot { op }, WAIT).map_err(|e| format!("screen: {e:?}"))?;
            let data = shot.get("data").and_then(Value::as_str).unwrap_or_default();
            Ok(plain(data))
        }

        fn shows(&self, want: &str) -> Result<(), String> {
            let until = Instant::now() + WAIT;
            loop {
                let screen = self.screen()?;
                if screen.contains(want) {
                    return Ok(());
                }
                if Instant::now() >= until {
                    return Err(format!("{want:?} never came on screen: {:?}", tail(&screen)));
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }

        /// Ctrl+C stops the command under way and the shell takes what is typed after it.
        fn interrupt(&self, sum: u32) -> Result<(), String> {
            let end = Instant::now() + WAIT;
            loop {
                self.write("\u{3}")?;
                std::thread::sleep(Duration::from_millis(500));
                self.write(&format!("set /a {}+1\r", sum - 1))?;
                std::thread::sleep(Duration::from_millis(500));
                let screen = self.screen()?;
                if screen.contains(&sum.to_string()) {
                    return Ok(());
                }
                if Instant::now() >= end {
                    return Err(format!("Ctrl+C stopped nothing: {:?}", tail(&screen)));
                }
            }
        }

        /// Ends the session as a quit does and looks that nothing of it runs on.
        fn end(self, dir: &Path) -> Result<(), String> {
            let watched = self.tree();
            let id = self.id.clone();
            self.client.call(|op| Ctl::Kill { op, grace_ms: 600 }, WAIT).map_err(|e| format!("Kill: {e:?}"))?;
            drop(self);
            gone(&watched)?;
            until("the meta gone", || found(dir, &id).is_none().then_some(()))
        }

        /// The holder, its child and everything either started.
        fn tree(&self) -> Vec<(u32, String, String)> {
            let all = processes();
            let mut pids = vec![self.holder(), self.child];
            // Windows keeps the number of a parent long gone, which one of these may have now: a
            // child began after its parent.
            let began = |pid: u32| meta::stamp(pid).ok().flatten().and_then(|stamp| stamp.parse::<u64>().ok());
            let after = |p: &Process| began(p.pid).zip(began(p.parent)).is_some_and(|(child, parent)| child >= parent);
            loop {
                let more: Vec<u32> = all.iter().filter(|p| pids.contains(&p.parent) && !pids.contains(&p.pid) && after(p)).map(|p| p.pid).collect();
                if more.is_empty() {
                    break;
                }
                pids.extend(more);
            }
            all.into_iter()
                .filter(|p| pids.contains(&p.pid))
                .filter_map(|p| meta::stamp(p.pid).ok().flatten().map(|stamp| (p.pid, stamp, p.name)))
                .collect()
        }
    }

    fn tail(text: &str) -> String {
        let chars: Vec<char> = text.trim_end().chars().collect();
        chars[chars.len().saturating_sub(300)..].iter().collect()
    }

    fn plain(data: &str) -> String {
        let mut out = String::new();
        let mut chars = data.chars().peekable();
        while let Some(c) = chars.next() {
            if c != '\u{1b}' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            // A jump of the cursor parts what stands beside it.
                            if matches!(c, 'H' | 'f' | 'C' | 'G' | 'd') {
                                out.push(' ');
                            }
                            break;
                        }
                    }
                }
                Some(']' | 'P') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' {
                            break;
                        }
                        if c == '\u{1b}' {
                            chars.next();
                            break;
                        }
                    }
                }
                Some('(' | ')' | '*' | '+') => {
                    chars.next();
                }
                _ => {}
            }
        }
        out
    }

    /// Every one of these processes ends within a few seconds.
    fn gone(watched: &[(u32, String, String)]) -> Result<(), String> {
        let until = Instant::now() + WAIT;
        loop {
            let left: Vec<&str> = watched
                .iter()
                .filter(|(pid, stamp, _)| meta::stamp(*pid).ok().flatten().as_ref() == Some(stamp))
                .map(|(_, _, name)| name.as_str())
                .collect();
            if left.is_empty() {
                return Ok(());
            }
            if Instant::now() >= until {
                return Err(format!("still running: {}", left.join(", ")));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    struct Process {
        pid: u32,
        parent: u32,
        name: String,
    }

    fn processes() -> Vec<Process> {
        let mut out = Vec::new();
        // SAFETY: a snapshot of the process table, walked with a struct of the size it says.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return out;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut more = Process32FirstW(snapshot, &mut entry);
            while more != 0 {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                out.push(Process {
                    pid: entry.th32ProcessID,
                    parent: entry.th32ParentProcessID,
                    name: String::from_utf16_lossy(&entry.szExeFile[..len]),
                });
                more = Process32NextW(snapshot, &mut entry);
            }
            CloseHandle(snapshot);
        }
        out
    }

    fn image(pid: u32) -> Option<PathBuf> {
        // SAFETY: asks for a process's own path into a buffer of the size given.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return None;
            }
            let mut buf = vec![0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut len);
            CloseHandle(process);
            (ok != 0).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
        }
    }

    /// Ends one process of the probe's own, by force, only while its stamp holds.
    fn end_process(pid: u32, stamp: &str) {
        // SAFETY: the handle pins the process; its stamp is checked while it is held.
        unsafe {
            let process = OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return;
            }
            if meta::stamp(pid).ok().flatten().as_deref() == Some(stamp) {
                TerminateProcess(process, 1);
            }
            CloseHandle(process);
        }
    }

    const PING: &str = "ping -t 127.0.0.1\r";

    /// One start of the stand-in: waits for "go" on its stdin (its job is set by then), starts a
    /// session, says its id and how it is tied, then goes as `what` says.
    fn step(dir: &Path, what: &str) {
        let mut line = String::new();
        let _ = std::io::stdin().lock().read_line(&mut line);
        let result = (|| -> Result<Held, String> {
            if what == "chat" {
                let own = std::env::current_exe().map_err(text)?;
                let held = open(dir, Kind::Pipe, &[&own.to_string_lossy(), "pipe-child", &dir.to_string_lossy()])?;
                held.client.input(format!("first {TURKISH}").as_bytes(), None, WAIT).map_err(|e| format!("write: {e:?}"))?;
                return Ok(held);
            }
            let held = open(dir, Kind::Pty, &["cmd.exe"])?;
            held.write(PING)?;
            held.shows("TTL=")?;
            Ok(held)
        })();
        let held = match result {
            Ok(held) => held,
            Err(error) => {
                println!("ERROR {error}");
                std::process::exit(1);
            }
        };
        println!("{} {}", held.id, held.ready.tied);
        let _ = std::io::stdout().flush();
        if matches!(what, "keep" | "chat") {
            let _ = held.client.call(|op| Ctl::SetIntent { op, intent: Intent::Keep }, WAIT);
            let _ = held.client.call(|op| Ctl::Detach { op, intent: Intent::Keep }, WAIT);
            std::process::exit(0);
        }
        // Ended by force, as a crash ends it.
        std::thread::sleep(Duration::from_secs(120));
    }

    struct Standin {
        process: Child,
        id: String,
        tied: bool,
    }

    /// `job`: the limits of a job the stand-in is put in before it does anything.
    fn stand_in(dir: &Path, what: &str, job: Option<u32>) -> Result<(Standin, Option<HANDLE>), String> {
        let cwd = dir.join("cwd");
        std::fs::create_dir_all(&cwd).map_err(text)?;
        let own = std::env::current_exe().map_err(text)?;
        let mut process = Command::new(own)
            .args(["step".as_ref(), dir.as_os_str(), what.as_ref()])
            .current_dir(&cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(text)?;
        let job = match job {
            Some(flags) => Some(put_in_job(&process, flags)?),
            None => None,
        };
        writeln!(process.stdin.take().ok_or("stdin")?, "go").map_err(text)?;
        let mut line = String::new();
        std::io::BufReader::new(process.stdout.take().ok_or("stdout")?).read_line(&mut line).map_err(text)?;
        let line = line.trim();
        match line.split_once(' ') {
            Some((id, tied)) if id != "ERROR" => Ok((Standin { process, id: id.into(), tied: tied == "true" }, job)),
            _ => Err(format!("the stand-in: {line}")),
        }
    }

    fn put_in_job(process: &Child, flags: u32) -> Result<HANDLE, String> {
        // SAFETY: a job of the probe's own, its limits set from a struct of the size given.
        unsafe {
            let job = CreateJobObjectW(null(), null());
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = flags;
            let size = std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
            let limits = (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast();
            if job.is_null()
                || SetInformationJobObject(job, JobObjectExtendedLimitInformation, limits, size) == 0
                || AssignProcessToJobObject(job, process.as_raw_handle() as HANDLE) == 0
            {
                return Err(format!("job: {}", std::io::Error::last_os_error()));
            }
            Ok(job)
        }
    }

    /// The chat's stand-in: answers each line, and says one of its own once the test asks for it
    /// (a file), while nobody listens.
    fn pipe_child(dir: &Path) {
        let (ask, said) = (dir.join("ask"), dir.join("said"));
        std::thread::spawn(move || {
            while !ask.exists() {
                std::thread::sleep(Duration::from_millis(50));
            }
            println!("on its own {TURKISH}");
            let _ = std::fs::write(said, "");
        });
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            println!("answer {line}");
        }
        std::process::exit(7);
    }

    /// The access list grants the user alone: one entry, theirs.
    fn alone(path: &str) -> Result<(), String> {
        let sid: Vec<u16> = user_sid().map_err(text)?.encode_utf16().chain(Some(0)).collect();
        let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        // SAFETY: reads an access list and compares its one entry's SID; both are freed here.
        unsafe {
            let mut user: PSID = null_mut();
            if ConvertStringSidToSidW(sid.as_ptr(), &mut user) == 0 {
                return Err("the user's SID can't be read".into());
            }
            let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
            let mut list: *mut ACL = null_mut();
            let read = GetNamedSecurityInfoW(wide.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), &mut list, null_mut(), &mut descriptor);
            let answer = if read != 0 {
                Err(format!("its access list can't be read ({read})"))
            } else if list.is_null() {
                Err("open to everyone".into())
            } else {
                let count = (*list).AceCount;
                let mut entry: *mut c_void = null_mut();
                if count != 1 || GetAce(list, 0, &mut entry) == 0 {
                    Err(format!("{count} entries"))
                } else {
                    let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
                    let theirs = EqualSid((&raw mut (*entry).SidStart).cast(), user) != 0;
                    // ACCESS_ALLOWED_ACE_TYPE is 0.
                    if (*entry).Header.AceType == 0 && theirs { Ok(()) } else { Err("someone else's entry".into()) }
                }
            };
            LocalFree(descriptor);
            LocalFree(user);
            answer
        }
    }

    // ---- The checks ----

    #[derive(Default)]
    struct Report {
        failed: Vec<String>,
    }

    impl Report {
        fn check(&mut self, name: &str, run: impl FnOnce() -> Outcome) {
            let at = Instant::now();
            match run() {
                Ok(()) => println!("ok      {name} ({} ms)", at.elapsed().as_millis()),
                Err(error) => {
                    println!("FAILED  {name}: {error}");
                    self.failed.push(name.into());
                }
            }
        }
    }

    fn all() {
        let base = std::env::temp_dir().join(format!("pitwall-hold-test-{}", std::process::id()));
        let dir = base.as_path();
        std::fs::create_dir_all(dir).expect("a folder for the test");
        let _ = DIR.set(base.clone());
        let mut report = Report::default();

        let mut first = None;
        report.check("a copied holder starts as a process of its own", || {
            let held = open(dir, Kind::Pty, &["cmd.exe"])?;
            let own = image(held.holder()).ok_or("the holder's path can't be read")?;
            if !own.starts_with(dir.join("hold").join("bin")) {
                return Err(format!("it runs from {}", own.display()));
            }
            first = Some(held);
            Ok(())
        });
        // In a job this test can't leave, every holder is tied.
        let tied = first.as_ref().is_some_and(|held| held.ready.tied);
        if let Some(held) = first.take() {
            report.check("a shell takes what is typed and its output comes", || {
                held.write("set /a 123456+1\r")?;
                held.shows("123457")
            });
            report.check("letters beyond ASCII go and come whole", || {
                held.write(&format!("set \"TR={TURKISH}\"\r"))?;
                held.write("cls & echo [%TR%]\r")?;
                held.shows(&format!("[{TURKISH}]"))
            });
            report.check("the bundled ConPTY is the one used, from the copy's folder", || {
                let console = processes().into_iter().find(|p| p.parent == held.holder() && p.name.eq_ignore_ascii_case("OpenConsole.exe"));
                match console.and_then(|p| image(p.pid)) {
                    Some(path) if path.starts_with(dir.join("hold").join("bin")) => Ok(()),
                    Some(path) => Err(format!("OpenConsole runs from {}", path.display())),
                    None => Err("no OpenConsole.exe: Windows' own ConPTY was taken".into()),
                }
            });
            report.check("a new size reaches the shell", || {
                held.client.call(|op| Ctl::Resize { op, cols: 101, rows: 30 }, WAIT).map_err(|e| format!("{e:?}"))?;
                until("101 columns", || {
                    held.write("cls & mode con\r").ok()?;
                    std::thread::sleep(Duration::from_millis(500));
                    held.screen().ok()?.contains(" 101").then_some(())
                })
            });
            report.check("Ctrl+C stops the command under way", || {
                held.write(PING)?;
                held.shows("TTL=")?;
                held.interrupt(222222)
            });
            report.check("a wrong secret and a second client are refused", || {
                let meta = found(dir, &held.id).ok_or("no meta")?;
                for (token, want) in [(auth::random(32), "auth"), (auth::unhex(&meta.token).ok_or("no secret")?, "busy")] {
                    let hello = Hello { id: &meta.id, token: &token, cid: auth::random_u64() >> 1, take: false, intent: Intent::End };
                    match client::connect(&meta.endpoint, &hello) {
                        Err(ConnectError::Refused(reason)) if reason == want => {}
                        Err(other) => return Err(format!("{want} expected, {other:?} came")),
                        Ok(_) => return Err(format!("{want} expected, it connected")),
                    }
                }
                Ok(())
            });
            report.check("the folder, the meta and the pipe are the user's alone", || {
                let meta = found(dir, &held.id).ok_or("no meta")?;
                alone(&dir.join("hold").to_string_lossy()).map_err(|e| format!("folder: {e}"))?;
                alone(&meta::path_of(&dir.join("hold"), &meta.id).to_string_lossy()).map_err(|e| format!("meta: {e}"))?;
                // Looking at a pipe takes one of its places for a moment.
                let mut said = String::new();
                until("the pipe's access list", || alone(&meta.endpoint).map_err(|e| said = e).ok()).map_err(|e| format!("{e}: {said}"))
            });
            report.check("an ended session leaves no process", || held.end(dir));
        }

        report.check("a holder in a job it can't leave says so and ends with it", || {
            let (mut standin, job) = stand_in(dir, "crash", Some(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE))?;
            let meta = found(dir, &standin.id);
            close(job);
            let _ = standin.process.wait();
            let meta = meta.ok_or("no meta")?;
            gone(&[(meta.pid, meta.stamp.clone(), "pitwall-hold.exe".into())])?;
            meta::remove(&dir.join("hold"), &meta.id);
            if standin.tied { Ok(()) } else { Err("it didn't say so".into()) }
        });
        report.check("a holder ended by force takes its shell and what that started with it", || {
            let held = open(dir, Kind::Pty, &["cmd.exe"])?;
            held.write(PING)?;
            held.shows("TTL=")?;
            let watched = held.tree();
            if watched.len() < 3 {
                return Err(format!("only {} processes seen", watched.len()));
            }
            let meta = found(dir, &held.id).ok_or("no meta")?;
            end_process(meta.pid, &meta.stamp);
            gone(&watched)?;
            if meta::life(&meta) != Life::Dead {
                return Err("it still counts as alive".into());
            }
            meta::remove(&dir.join("hold"), &meta.id);
            Ok(())
        });
        report.check("a shell that ended while nobody was there is found ended", || {
            let held = open(dir, Kind::Pty, &["cmd.exe"])?;
            let (id, leave) = (held.id.clone(), dir.join("leave"));
            held.write(&format!("for /l %i in (0,0,1) do @if exist \"{}\" exit 5\r", leave.display()))?;
            held.client.call(|op| Ctl::Detach { op, intent: Intent::Keep }, WAIT).map_err(|e| format!("{e:?}"))?;
            drop(held);
            std::fs::write(&leave, "").map_err(text)?;
            let meta = until("the end in the meta", || found(dir, &id).filter(|meta| meta.state == State::Exited))?;
            let held = attach(&meta)?;
            let code = held.client.welcome.exited.as_ref().and_then(|e| e.code);
            if held.client.welcome.state != State::Exited || code != Some(5) {
                return Err(format!("{:?}, {:?}", held.client.welcome.state, held.client.welcome.exited));
            }
            let watched = held.tree();
            held.client.call(|op| Ctl::Release { op }, WAIT).map_err(|e| format!("{e:?}"))?;
            drop(held);
            gone(&watched)
        });

        if tied {
            println!("LEFT OUT: these tests run in a job no process leaves, so no holder here outlives what started it");
        } else {
            report.check("a session runs on after what started it went, and is taken back", || {
                let (mut standin, _) = stand_in(dir, "keep", None)?;
                let _ = standin.process.wait();
                // The holder keeps no hold on the folder what started it ran in.
                until("that folder free", || std::fs::remove_dir(dir.join("cwd")).ok())?;
                take_back(dir, &standin.id)
            });
            report.check("a session runs on after a crash, and is taken back", || {
                let (mut standin, _) = stand_in(dir, "crash", None)?;
                standin.process.kill().map_err(text)?;
                let _ = standin.process.wait();
                take_back(dir, &standin.id)
            });
            report.check("a job that lets processes leave doesn't end the session", || {
                let (mut standin, job) = stand_in(dir, "crash", Some(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK))?;
                close(job);
                let _ = standin.process.wait();
                take_back(dir, &standin.id)
            });
            report.check("a chat's process runs on, and the lines missed come back", || chat(dir));
        }

        report.check("nothing is left, and the folder goes", || {
            let hold = dir.join("hold");
            let mut left = 0;
            for meta in meta::list(&hold).iter().filter(|meta| meta::life(meta) == Life::Alive) {
                left += 1;
                end_process(meta.pid, &meta.stamp);
            }
            until("the folder gone", || (std::fs::remove_dir_all(dir).is_ok() || !dir.exists()).then_some(()))?;
            if left > 0 { Err(format!("{left} holders ran on")) } else { Ok(()) }
        });
        if !report.failed.is_empty() {
            eprintln!("{} of the holder's Windows checks failed: {}", report.failed.len(), report.failed.join("; "));
            std::process::exit(1);
        }
    }

    fn close(job: Option<HANDLE>) {
        if let Some(job) = job {
            // SAFETY: closes our own job, which ends what is in it.
            unsafe { CloseHandle(job) };
        }
    }

    /// A session left running is taken back: its screen is there, its command runs on, it takes
    /// what is typed; then it ends whole.
    fn take_back(dir: &Path, id: &str) -> Outcome {
        let meta = found(dir, id).ok_or("no meta")?;
        if meta::life(&meta) != Life::Alive {
            return Err("the holder is gone".into());
        }
        let held = attach(&meta)?;
        let screen = held.screen()?;
        if !screen.contains("TTL=") {
            return Err(format!("its screen didn't come back: {:?}", tail(&screen)));
        }
        while held.events.try_recv().is_ok() {}
        until("its command's output going on", || matches!(held.events.try_recv(), Ok(Event::Output { .. })).then_some(()))?;
        held.interrupt(333333)?;
        held.end(dir)
    }

    fn chat(dir: &Path) -> Outcome {
        let (mut standin, _) = stand_in(dir, "chat", None)?;
        let _ = standin.process.wait();
        std::fs::write(dir.join("ask"), "").map_err(text)?;
        until("the line said while nobody listened", || dir.join("said").exists().then_some(()))?;
        let held = attach(&found(dir, &standin.id).ok_or("no meta")?)?;
        held.client.input(b"second", None, WAIT).map_err(|e| format!("write: {e:?}"))?;
        let mut left = vec![format!("answer first {TURKISH}"), format!("on its own {TURKISH}"), "answer second".to_string()];
        let mut closed = false;
        let mut exit: Option<ExitInfo> = None;
        let until = Instant::now() + WAIT;
        while Instant::now() < until && exit.is_none() {
            match held.events.recv_timeout(Duration::from_millis(200)) {
                Ok(Event::Line(line)) if line.dir == Dir::Stdout => {
                    let line = String::from_utf8_lossy(&line.bytes).trim_end().to_string();
                    left.retain(|want| *want != line);
                }
                Ok(Event::Ctl(Ctl::Exited { code, signal, .. })) => exit = Some(ExitInfo { code, signal }),
                _ => {}
            }
            if left.is_empty() && !closed {
                closed = true;
                held.client.call(|op| Ctl::CloseInput { op }, WAIT).map_err(|e| format!("CloseInput: {e:?}"))?;
            }
        }
        if !left.is_empty() {
            return Err(format!("lines that never came: {left:?}"));
        }
        if exit.as_ref().and_then(|e| e.code) != Some(7) {
            return Err(format!("exit: {exit:?}"));
        }
        let watched = held.tree();
        held.client.call(|op| Ctl::Release { op }, WAIT).map_err(|e| format!("Release: {e:?}"))?;
        drop(held);
        gone(&watched)
    }
}
