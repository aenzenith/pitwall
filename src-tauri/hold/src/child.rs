//! The child: started in a PTY (ConPTY on Windows) or with three pipes, held in its own session
//! or job, waited for and ended as a whole (CONTRACT.md §9).

use std::io::{self, Read, Write};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::proto::ExitInfo;

/// How to start the child; it comes in the boot and is never written down.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Spawn {
    pub argv: Vec<String>,
    /// The child's whole environment, in order.
    pub env: Vec<(String, String)>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default = "default_cols")]
    pub cols: u16,
    #[serde(default = "default_rows")]
    pub rows: u16,
    /// The user's own shell as a login shell (`argv` unused), as a terminal opens it.
    #[serde(default)]
    pub login: bool,
}

fn default_cols() -> u16 {
    80
}

fn default_rows() -> u16 {
    24
}

pub struct PtyChild {
    pub pid: u32,
    pub reader: Box<dyn Read + Send>,
    pub writer: Box<dyn Write + Send>,
    pub control: Box<dyn PtyControl>,
    pub tree: Tree,
}

pub trait PtyControl: Send + Sync {
    fn resize(&self, cols: u16, rows: u16) -> io::Result<()>;
    /// The terminal's foreground process group (unix).
    fn foreground(&self) -> Option<i32>;
    /// Waits up to `wait` for room in the terminal's input queue; true too where that can't be
    /// told, and the write then waits as any does.
    fn room(&self, _wait: Duration) -> bool {
        true
    }
    /// Drops what the terminal's programs haven't read of its input.
    fn drop_unread(&self) {}
}

pub struct PipeChild {
    pub pid: u32,
    pub stdin: Box<dyn Write + Send>,
    pub stdout: Box<dyn Read + Send>,
    pub stderr: Box<dyn Read + Send>,
    pub tree: Tree,
}

fn bad_spawn(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, what.to_string())
}

#[cfg(unix)]
mod imp {
    use super::*;
    #[cfg(target_os = "linux")]
    use std::os::fd::AsRawFd;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    use portable_pty::{native_pty_system, CommandBuilder, MasterPty, PtySize};

    /// The child's session: it and whatever it started that didn't leave it. The child's own
    /// number (its group's) is signalled only under `gate` and before it is reaped, which `wait`
    /// does under the same gate after its end was seen: until then a zombie keeps the number, so
    /// it never names another process. The session's other members are signalled by the numbers
    /// just found, and none once the session is found empty after the child was reaped
    /// (`retired`).
    pub struct Tree {
        pub pid: u32,
        reaped: AtomicBool,
        retired: AtomicBool,
        gate: Mutex<()>,
    }

    struct Master(Mutex<Box<dyn MasterPty + Send>>);

    impl PtyControl for Master {
        fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
            let master = self.0.lock().unwrap_or_else(|p| p.into_inner());
            master
                .resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })
                .map_err(|error| io::Error::other(error.to_string()))
        }

        fn foreground(&self) -> Option<i32> {
            self.0.lock().unwrap_or_else(|p| p.into_inner()).process_group_leader()
        }

        fn room(&self, wait: Duration) -> bool {
            // The master stays open as long as `self`; its lock isn't held through the wait.
            let Some(fd) = self.0.lock().unwrap_or_else(|p| p.into_inner()).as_raw_fd() else {
                return true;
            };
            let mut poll = libc::pollfd { fd, events: libc::POLLOUT, revents: 0 };
            // SAFETY: one pollfd, on a descriptor that is open.
            let takes = unsafe { libc::poll(&mut poll, 1, wait.as_millis() as libc::c_int) != 0 };
            #[cfg(target_os = "linux")]
            let takes = takes && linux_read_on(fd, wait);
            takes
        }

        fn drop_unread(&self) {
            let Some(fd) = self.0.lock().unwrap_or_else(|p| p.into_inner()).as_raw_fd() else {
                return;
            };
            // SAFETY: flushes a queue of a terminal we hold open. macOS takes the master's call as
            // the terminal's own; on Linux the master's output queue is the terminal's input.
            unsafe {
                #[cfg(target_os = "macos")]
                libc::ioctl(fd, libc::TIOCFLUSH, &(1 as libc::c_int)); // FREAD
                #[cfg(not(target_os = "macos"))]
                libc::tcflush(fd, libc::TCOFLUSH);
                // What the terminal took from there already lies in a queue only its own side drops.
                #[cfg(target_os = "linux")]
                if let Some(own) = own_side(fd) {
                    libc::tcflush(own.as_raw_fd(), libc::TCIFLUSH);
                }
            }
        }
    }

    /// A Linux terminal's master takes hundreds of KB nobody has read, so what waits is asked of
    /// the terminal's own side: whether its programs read on, within `wait`. True where it can't be
    /// told.
    #[cfg(target_os = "linux")]
    fn linux_read_on(master: std::os::fd::RawFd, wait: Duration) -> bool {
        /// As much as macOS's own terminals hold.
        const UNREAD: libc::c_int = 1024;
        // The kernel hands what was written over to that side a moment later.
        std::thread::sleep(Duration::from_millis(1));
        let read_on = || {
            let mut unread: libc::c_int = 0;
            // SAFETY: writes one int, on a descriptor open through the call.
            own_side(master).is_none_or(|own| unsafe { libc::ioctl(own.as_raw_fd(), libc::FIONREAD, &mut unread) } != 0 || unread < UNREAD)
        };
        if read_on() {
            return true;
        }
        std::thread::sleep(wait);
        read_on()
    }

    /// The terminal's own side, opened for one look and closed again: held open, it would keep the
    /// master from hearing that the last program left.
    #[cfg(target_os = "linux")]
    fn own_side(master: std::os::fd::RawFd) -> Option<std::os::fd::OwnedFd> {
        use std::os::fd::FromRawFd;
        // SAFETY: the call returns a new descriptor, ours alone, or -1.
        let fd = unsafe { libc::ioctl(master, libc::TIOCGPTPEER, libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) };
        (fd >= 0).then(|| unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) })
    }

    pub fn spawn_pty(spawn: &Spawn) -> io::Result<PtyChild> {
        let mut command = if spawn.login {
            CommandBuilder::new_default_prog()
        } else {
            let program = spawn.argv.first().ok_or_else(|| bad_spawn("no program"))?;
            let mut command = CommandBuilder::new(program);
            command.args(&spawn.argv[1..]);
            command
        };
        let pair = native_pty_system()
            .openpty(PtySize { rows: spawn.rows.max(1), cols: spawn.cols.max(1), pixel_width: 0, pixel_height: 0 })
            .map_err(|error| io::Error::other(error.to_string()))?;
        command.env_clear();
        for (key, value) in &spawn.env {
            command.env(key, value);
        }
        if let Some(cwd) = &spawn.cwd {
            command.cwd(cwd);
        }
        // portable-pty makes the child a session leader with the PTY as its terminal, puts the
        // signals it may have inherited back to their defaults and closes our other descriptors.
        let child = pair.slave.spawn_command(command).map_err(|error| io::Error::other(error.to_string()))?;
        drop(pair.slave);
        let pid = child.process_id().ok_or_else(|| io::Error::other("the child has no pid"))?;
        // The child is waited for by pid (`wait`); portable-pty's handle is let go unreaped.
        drop(child);
        let reader = pair.master.try_clone_reader().map_err(|error| io::Error::other(error.to_string()))?;
        let writer = pair.master.take_writer().map_err(|error| io::Error::other(error.to_string()))?;
        Ok(PtyChild { pid, reader, writer, control: Box::new(Master(Mutex::new(pair.master))), tree: Tree::new(pid) })
    }

    pub fn spawn_pipe(spawn: &Spawn) -> io::Result<PipeChild> {
        let program = spawn.argv.first().ok_or_else(|| bad_spawn("no program"))?;
        let mut command = Command::new(program);
        command.args(&spawn.argv[1..]).env_clear().stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        for (key, value) in &spawn.env {
            command.env(key, value);
        }
        if let Some(cwd) = &spawn.cwd {
            command.current_dir(cwd);
        }
        #[cfg(target_os = "linux")]
        // SAFETY: getpid only reads.
        let parent = unsafe { libc::getpid() };
        // SAFETY: only async-signal-safe calls between fork and exec.
        unsafe {
            command.pre_exec(move || {
                for signal in [libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM, libc::SIGCHLD, libc::SIGPIPE] {
                    libc::signal(signal, libc::SIG_DFL);
                }
                let empty: libc::sigset_t = std::mem::zeroed();
                libc::sigprocmask(libc::SIG_SETMASK, &empty, std::ptr::null_mut());
                if libc::setsid() == -1 {
                    return Err(io::Error::last_os_error());
                }
                // The child ends with its holder. Linux ties this to the thread that started the
                // child, which the holder keeps until the child is reaped (`server::start_child`);
                // a holder gone before it took is gone for good.
                #[cfg(target_os = "linux")]
                {
                    if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) == -1 {
                        return Err(io::Error::last_os_error());
                    }
                    if libc::getppid() != parent {
                        libc::_exit(1);
                    }
                }
                Ok(())
            });
        }
        let mut child = command.spawn()?;
        let pid = child.id();
        let stdin = child.stdin.take().ok_or_else(|| io::Error::other("stdin"))?;
        let stdout = child.stdout.take().ok_or_else(|| io::Error::other("stdout"))?;
        let stderr = child.stderr.take().ok_or_else(|| io::Error::other("stderr"))?;
        Ok(PipeChild { pid, stdin: Box::new(stdin), stdout: Box::new(stdout), stderr: Box::new(stderr), tree: Tree::new(pid) })
    }

    /// Waits for the child and reaps it: its end is seen first without reaping it, then it is
    /// reaped under the tree's gate, so that nothing signals its number meanwhile.
    pub fn wait(tree: &Tree) -> ExitInfo {
        loop {
            // SAFETY: plain data, filled by the call.
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            // SAFETY: waits for our own child, leaving it a zombie.
            let got = unsafe { libc::waitid(libc::P_PID, tree.pid as libc::id_t, &mut info, libc::WEXITED | libc::WNOWAIT) };
            if got == -1 && io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            break;
        }
        let _gate = tree.gate.lock().unwrap_or_else(|p| p.into_inner());
        let mut status = 0;
        loop {
            // SAFETY: waits for our own child.
            let got = unsafe { libc::waitpid(tree.pid as libc::pid_t, &mut status, 0) };
            if got == -1 && io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            if got == -1 {
                // Not ours to wait for any more (reaped elsewhere): its number may name another
                // process now, and is never signalled again.
                tree.reaped.store(true, Ordering::SeqCst);
                return ExitInfo::default();
            }
            break;
        }
        tree.reaped.store(true, Ordering::SeqCst);
        if libc::WIFEXITED(status) {
            ExitInfo { code: Some(libc::WEXITSTATUS(status)), signal: None }
        } else if libc::WIFSIGNALED(status) {
            ExitInfo { code: None, signal: Some(libc::WTERMSIG(status)) }
        } else {
            ExitInfo::default()
        }
    }

    /// Whether a process numbered `pid` is there (one of another user's too).
    fn exists(pid: libc::pid_t) -> bool {
        // SAFETY: signal 0 only asks.
        unsafe { libc::kill(pid, 0) == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) }
    }

    /// Every pid on the system.
    #[cfg(target_os = "macos")]
    fn all_pids() -> Vec<libc::pid_t> {
        // SAFETY: asks for the count first, then fills a buffer of that size with room to grow.
        unsafe {
            let count = libc::proc_listallpids(std::ptr::null_mut(), 0);
            if count <= 0 {
                return Vec::new();
            }
            let mut pids = vec![0 as libc::pid_t; count as usize + 64];
            let bytes = (pids.len() * std::mem::size_of::<libc::pid_t>()) as libc::c_int;
            let got = libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes);
            pids.truncate(got.max(0) as usize);
            pids
        }
    }

    #[cfg(target_os = "linux")]
    fn all_pids() -> Vec<libc::pid_t> {
        std::fs::read_dir("/proc")
            .map(|entries| {
                entries.flatten().filter_map(|entry| entry.file_name().to_str()?.parse().ok()).collect()
            })
            .unwrap_or_default()
    }

    impl Tree {
        pub fn new(pid: u32) -> Tree {
            Tree { pid, reaped: AtomicBool::new(false), retired: AtomicBool::new(false), gate: Mutex::new(()) }
        }

        /// The processes of the child's session, the child too while it lives. Once the child is
        /// reaped, a process numbered as it was means the number was handed out again, which
        /// happens only once the session had no member left: the session is gone for good, and
        /// whatever now bears its number is another's.
        pub fn members(&self) -> Vec<libc::pid_t> {
            self.scan_members(all_pids)
        }

        fn scan_members(&self, scan: impl FnOnce() -> Vec<libc::pid_t>) -> Vec<libc::pid_t> {
            if self.retired.load(Ordering::SeqCst) {
                return Vec::new();
            }
            let sid = self.pid as libc::pid_t;
            let reused = || self.reaped.load(Ordering::SeqCst) && exists(sid);
            if reused() {
                self.retired.store(true, Ordering::SeqCst);
                return Vec::new();
            }
            let members: Vec<libc::pid_t> = scan()
                .into_iter()
                // SAFETY: getsid only reads.
                .filter(|&pid| pid > 0 && unsafe { libc::getsid(pid) } == sid)
                .collect();
            if self.reaped.load(Ordering::SeqCst) && (members.is_empty() || reused()) {
                self.retired.store(true, Ordering::SeqCst);
                return Vec::new();
            }
            members
        }

        /// Signals `member`, found in the child's session, if it is still there: on Linux through a
        /// pidfd, so that a number handed out again meanwhile is never signalled; elsewhere its
        /// session is looked at again right before.
        fn signal_member(&self, member: libc::pid_t, signal: libc::c_int) {
            let sid = self.pid as libc::pid_t;
            #[cfg(target_os = "linux")]
            {
                // SAFETY: opens a handle on the process numbered `member` now.
                let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, member, 0) } as libc::c_int;
                if fd >= 0 {
                    // SAFETY: getsid only reads; the pidfd names the process it was opened on, so a
                    // process that took the number after it gets nothing.
                    unsafe {
                        if libc::getsid(member) == sid {
                            libc::syscall(libc::SYS_pidfd_send_signal, fd, signal, std::ptr::null::<libc::siginfo_t>(), 0);
                        }
                        libc::close(fd);
                    }
                    return;
                }
                if io::Error::last_os_error().raw_os_error() != Some(libc::ENOSYS) {
                    return;
                }
            }
            // SAFETY: getsid only reads; signals a process of the child's session, found again just now.
            unsafe {
                if libc::getsid(member) == sid {
                    libc::kill(member, signal);
                }
            }
        }

        /// Runs `signal` on the child's own number while it is the child's (not reaped yet).
        fn while_ours(&self, signal: impl FnOnce(libc::pid_t) -> libc::c_int) -> io::Result<()> {
            let _gate = self.gate.lock().unwrap_or_else(|p| p.into_inner());
            if self.reaped.load(Ordering::SeqCst) {
                return Err(io::Error::from_raw_os_error(libc::ESRCH));
            }
            if signal(self.pid as libc::pid_t) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }

        fn signal_all(&self, signal: libc::c_int) {
            let members = self.members();
            // SAFETY: signals our child's group, its number held by the child (`while_ours`).
            let _ = self.while_ours(|pid| unsafe { libc::killpg(pid, signal) });
            for member in members {
                self.signal_member(member, signal);
            }
        }

        /// The child alone: a shell hangs up its jobs. Once it is reaped there is no child.
        pub fn hang_up(&self) {
            // SAFETY: signals our child (`while_ours`).
            let _ = self.while_ours(|pid| unsafe { libc::kill(pid, libc::SIGHUP) });
        }

        /// What a terminal closing does to what its ended shell left running in it: each process
        /// still in the session is hung up.
        pub fn hang_up_rest(&self) {
            for member in self.members() {
                self.signal_member(member, libc::SIGHUP);
            }
        }

        pub fn terminate(&self) {
            self.signal_all(libc::SIGTERM);
        }

        pub fn kill(&self) {
            self.signal_all(libc::SIGKILL);
        }

        /// A signal to the terminal's foreground group, or the child's group.
        pub fn signal(&self, name: &str, group: Option<i32>) -> io::Result<()> {
            let signal = match name {
                "INT" => libc::SIGINT,
                "TERM" => libc::SIGTERM,
                "HUP" => libc::SIGHUP,
                "KILL" => libc::SIGKILL,
                "WINCH" => libc::SIGWINCH,
                _ => return Err(bad_spawn("signal")),
            };
            match group.filter(|g| *g > 0 && *g as u32 != self.pid) {
                Some(group) => {
                    // SAFETY: signals the terminal's foreground group, read from it just now.
                    if unsafe { libc::killpg(group, signal) } == -1 {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(())
                }
                // SAFETY: signals our child's group (`while_ours`).
                None => self.while_ours(|pid| unsafe { libc::killpg(pid, signal) }),
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_reap_during_the_scan_rejects_a_reused_session() {
            let child = spawn_pipe(&Spawn { argv: vec!["/bin/cat".into()], ..Spawn::default() }).unwrap();
            let tree = child.tree;
            let members = tree.scan_members(|| {
                tree.reaped.store(true, Ordering::SeqCst);
                vec![tree.pid as libc::pid_t]
            });
            let retired_members = tree.members();
            // The live process stands in for the reused leader. Only our child is ended.
            tree.reaped.store(false, Ordering::SeqCst);
            tree.kill();
            wait(&tree);
            assert!(members.is_empty(), "a reused session must never supply signal targets");
            assert!(retired_members.is_empty(), "a retired session must stay retired");
        }
    }

}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::c_void;
    use std::fs::File;
    use std::os::windows::io::FromRawHandle;
    use std::path::Path;
    use std::ptr::{null, null_mut};
    use std::sync::OnceLock;

    use windows_sys::Win32::Foundation::{
        HANDLE, INVALID_HANDLE_VALUE, S_OK, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::System::Console::{COORD, HPCON};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation,
        JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
        TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleHandleW, GetProcAddress, LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH,
    };
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::{
        CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess, InitializeProcThreadAttributeList,
        ResumeThread, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
        CREATE_DEFAULT_ERROR_MODE, CREATE_NEW_PROCESS_GROUP,
        CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT, INFINITE,
        LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
        STARTF_USESTDHANDLES, STARTUPINFOEXW,
    };

    use crate::link_win::Owned;

    type CreateFn = unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> i32;
    type ResizeFn = unsafe extern "system" fn(HPCON, COORD) -> i32;
    type CloseFn = unsafe extern "system" fn(HPCON);

    struct Funcs {
        create: CreateFn,
        resize: ResizeFn,
        close: CloseFn,
    }

    const RESIZE_QUIRK: u32 = 0x2;
    const WIN32_INPUT_MODE: u32 = 0x4;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    /// The ConPTY bundled beside this executable, by its full path; Windows' own only when it is
    /// missing (CONTRACT.md §2).
    fn funcs() -> io::Result<&'static Funcs> {
        static FUNCS: OnceLock<Option<Funcs>> = OnceLock::new();
        FUNCS
            .get_or_init(|| {
                let beside = std::env::current_exe().ok()?.parent()?.join("conpty.dll");
                // SAFETY: loads a library by its full path, or takes kernel32, which is loaded.
                let module = unsafe {
                    let loaded = if beside.is_file() {
                        LoadLibraryExW(wide(&beside.to_string_lossy()).as_ptr(), null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH)
                    } else {
                        null_mut()
                    };
                    if loaded.is_null() {
                        GetModuleHandleW(wide("kernel32.dll").as_ptr())
                    } else {
                        loaded
                    }
                };
                if module.is_null() {
                    return None;
                }
                type Proc = unsafe extern "system" fn() -> isize;
                // SAFETY: the names are NUL-terminated; the pointers are the functions' own.
                unsafe {
                    let create = GetProcAddress(module, c"CreatePseudoConsole".as_ptr().cast())?;
                    let resize = GetProcAddress(module, c"ResizePseudoConsole".as_ptr().cast())?;
                    let close = GetProcAddress(module, c"ClosePseudoConsole".as_ptr().cast())?;
                    Some(Funcs {
                        create: std::mem::transmute::<Proc, CreateFn>(create),
                        resize: std::mem::transmute::<Proc, ResizeFn>(resize),
                        close: std::mem::transmute::<Proc, CloseFn>(close),
                    })
                }
            })
            .as_ref()
            .ok_or_else(|| io::Error::other("this Windows has no ConPTY"))
    }

    struct Console(HPCON);

    // SAFETY: a pseudoconsole handle may be used from any thread.
    unsafe impl Send for Console {}
    unsafe impl Sync for Console {}

    impl Drop for Console {
        fn drop(&mut self) {
            if let Ok(funcs) = funcs() {
                // SAFETY: closes our pseudoconsole once.
                unsafe { (funcs.close)(self.0) };
            }
        }
    }

    impl PtyControl for Console {
        fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
            let funcs = funcs()?;
            // SAFETY: resizes our pseudoconsole.
            let result = unsafe { (funcs.resize)(self.0, COORD { X: cols as i16, Y: rows as i16 }) };
            if result != S_OK {
                return Err(io::Error::other(format!("ResizePseudoConsole {result:#x}")));
            }
            Ok(())
        }

        fn foreground(&self) -> Option<i32> {
            None
        }
    }

    /// The child's job: it and every process it starts, ended when the holder ends.
    pub struct Tree {
        pub pid: u32,
        job: Owned,
        process: Owned,
    }

    fn job() -> io::Result<Owned> {
        // SAFETY: an unnamed job, ours alone.
        let job = unsafe { CreateJobObjectW(null(), null()) };
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = Owned(job);
        // SAFETY: plain data; all zeroes is its start.
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: sets the job's limits from a struct of the size given.
        if unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }

    /// Windows quoting of one argument, as the C runtime reads it back.
    fn quote(arg: &str, out: &mut String) {
        if !arg.is_empty() && !arg.contains([' ', '\t', '\n', '\u{b}', '"']) {
            out.push_str(arg);
            return;
        }
        out.push('"');
        let mut slashes = 0;
        for c in arg.chars() {
            match c {
                '\\' => slashes += 1,
                '"' => {
                    out.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
                    out.push('"');
                    slashes = 0;
                }
                _ => {
                    out.extend(std::iter::repeat_n('\\', slashes));
                    out.push(c);
                    slashes = 0;
                }
            }
        }
        out.extend(std::iter::repeat_n('\\', slashes * 2));
        out.push('"');
    }

    fn command_line(argv: &[String]) -> Vec<u16> {
        let mut line = String::new();
        for (i, arg) in argv.iter().enumerate() {
            if i > 0 {
                line.push(' ');
            }
            quote(arg, &mut line);
        }
        wide(&line)
    }

    /// The program's full path: as given when it has a folder, else looked for on the child's
    /// PATH with its PATHEXT.
    fn resolve(program: &str, env: &[(String, String)]) -> io::Result<String> {
        let path = Path::new(program);
        if path.components().count() > 1 || path.is_absolute() {
            return Ok(program.to_string());
        }
        let var = |name: &str| env.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone());
        let exts: Vec<String> = var("PATHEXT")
            .unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".into())
            .split(';')
            .filter(|e| !e.is_empty())
            .map(str::to_string)
            .collect();
        for dir in var("PATH").unwrap_or_default().split(';').filter(|d| !d.is_empty()) {
            let base = Path::new(dir).join(program);
            if path.extension().is_some() && base.is_file() {
                return Ok(base.to_string_lossy().into_owned());
            }
            for ext in &exts {
                let candidate = base.with_extension(ext.trim_start_matches('.'));
                if candidate.is_file() {
                    return Ok(candidate.to_string_lossy().into_owned());
                }
            }
        }
        Err(io::Error::new(io::ErrorKind::NotFound, "program not on PATH"))
    }

    fn env_block(env: &[(String, String)]) -> Vec<u16> {
        let mut pairs: Vec<&(String, String)> = env.iter().collect();
        pairs.sort_by_key(|(k, _)| k.to_uppercase());
        let mut block = Vec::new();
        for (key, value) in pairs {
            block.extend(format!("{key}={value}").encode_utf16());
            block.push(0);
        }
        if block.is_empty() {
            block.push(0);
        }
        block.push(0);
        block
    }

    fn pipe() -> io::Result<(Owned, Owned)> {
        let (mut read, mut write): (HANDLE, HANDLE) = (null_mut(), null_mut());
        // SAFETY: makes an anonymous pipe; neither end inheritable.
        if unsafe { CreatePipe(&mut read, &mut write, null(), 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((Owned(read), Owned(write)))
    }

    fn take(owned: Owned) -> HANDLE {
        let handle = owned.0;
        std::mem::forget(owned);
        handle
    }

    /// Starts the child suspended, puts it in its job, then lets it run; a child that can't be
    /// put in the job is ended and the start fails (CONTRACT.md §9).
    fn create(
        spawn: &Spawn,
        flags: u32,
        attributes: LPPROC_THREAD_ATTRIBUTE_LIST,
        std_handles: Option<(HANDLE, HANDLE, HANDLE)>,
    ) -> io::Result<Tree> {
        // The default shell, as a terminal opens it: `COMSPEC`, else Command Prompt.
        let default = spawn.login.then(|| {
            let comspec = spawn.env.iter().find(|(k, _)| k.eq_ignore_ascii_case("COMSPEC")).map(|(_, v)| v.clone());
            vec![comspec.unwrap_or_else(|| "cmd.exe".into())]
        });
        let argv = default.as_ref().unwrap_or(&spawn.argv);
        let program = argv.first().ok_or_else(|| bad_spawn("no program"))?;
        let app = wide(&resolve(program, &spawn.env)?);
        let mut line = command_line(argv);
        let env = env_block(&spawn.env);
        let cwd = spawn.cwd.as_deref().map(wide);
        // SAFETY: plain data; all zeroes is its start.
        let mut info: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
        info.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        let (input, output, error) = std_handles.unwrap_or((INVALID_HANDLE_VALUE, INVALID_HANDLE_VALUE, INVALID_HANDLE_VALUE));
        info.StartupInfo.hStdInput = input;
        info.StartupInfo.hStdOutput = output;
        info.StartupInfo.hStdError = error;
        info.lpAttributeList = attributes;
        let job = job()?;
        // SAFETY: plain data, filled by CreateProcessW.
        let mut process: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        let inherit = std_handles.is_some() as i32;
        // SAFETY: every pointer lives until the call returns.
        let ok = unsafe {
            CreateProcessW(
                app.as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                inherit,
                // The holder's own error mode (no fault box, `launch.rs`) is not its child's.
                flags | CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT | CREATE_DEFAULT_ERROR_MODE,
                env.as_ptr().cast(),
                cwd.as_ref().map_or(null(), |c| c.as_ptr()),
                &info.StartupInfo,
                &mut process,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let handle = Owned(process.hProcess);
        let thread = Owned(process.hThread);
        // SAFETY: puts the suspended child in our job.
        if unsafe { AssignProcessToJobObject(job.0, handle.0) } == 0 {
            let error = io::Error::last_os_error();
            // SAFETY: ends the child that never ran.
            unsafe { TerminateProcess(handle.0, 1) };
            return Err(error);
        }
        // SAFETY: lets the child's first thread run.
        if unsafe { ResumeThread(thread.0) } == u32::MAX {
            let error = io::Error::last_os_error();
            // SAFETY: ends the job we made.
            unsafe { TerminateJobObject(job.0, 1) };
            return Err(error);
        }
        Ok(Tree { pid: process.dwProcessId, job, process: handle })
    }

    pub fn spawn_pty(spawn: &Spawn) -> io::Result<PtyChild> {
        let funcs = funcs()?;
        let (in_read, in_write) = pipe()?;
        let (out_read, out_write) = pipe()?;
        let mut console: HPCON = 0;
        let size = COORD { X: spawn.cols.max(1) as i16, Y: spawn.rows.max(1) as i16 };
        // SAFETY: makes the pseudoconsole on our pipes; it keeps its own copies of them.
        // No `INHERIT_CURSOR`: a fresh console asks its terminal where the cursor is and waits
        // for the answer, which a holder without a model never gives.
        let result = unsafe { (funcs.create)(size, in_read.0, out_write.0, RESIZE_QUIRK | WIN32_INPUT_MODE, &mut console) };
        if result != S_OK {
            return Err(io::Error::other(format!("CreatePseudoConsole {result:#x}")));
        }
        let console = Console(console);
        drop(in_read);
        drop(out_write);
        // A failure from here on closes our pipe ends before the console: an older ConPTY waits
        // in `ClosePseudoConsole` for its output to be read.
        let fail = |error: io::Error, out_read: Owned, in_write: Owned, console: Console| {
            drop(out_read);
            drop(in_write);
            drop(console);
            Err(error)
        };
        let mut size = 0usize;
        // SAFETY: asks for the list's size, then initializes a buffer of it.
        unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size) };
        let mut list = vec![0u8; size];
        let attributes: LPPROC_THREAD_ATTRIBUTE_LIST = list.as_mut_ptr().cast();
        // SAFETY: as above; the list is deleted below.
        if unsafe { InitializeProcThreadAttributeList(attributes, 1, 0, &mut size) } == 0 {
            return fail(io::Error::last_os_error(), out_read, in_write, console);
        }
        // SAFETY: the pseudoconsole attribute takes the handle's value itself.
        let updated = unsafe {
            UpdateProcThreadAttribute(
                attributes,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                console.0 as *const c_void,
                std::mem::size_of::<HPCON>(),
                null_mut(),
                null(),
            )
        };
        let tree = if updated == 0 {
            Err(io::Error::last_os_error())
        } else {
            create(spawn, EXTENDED_STARTUPINFO_PRESENT, attributes, None)
        };
        // SAFETY: the list was initialized above.
        unsafe { DeleteProcThreadAttributeList(attributes) };
        let tree = match tree {
            Ok(tree) => tree,
            Err(error) => return fail(error, out_read, in_write, console),
        };
        // SAFETY: the pipe ends are ours alone from here on.
        let reader = unsafe { File::from_raw_handle(take(out_read) as _) };
        let writer = unsafe { File::from_raw_handle(take(in_write) as _) };
        Ok(PtyChild { pid: tree.pid, reader: Box::new(reader), writer: Box::new(writer), control: Box::new(console), tree })
    }

    pub fn spawn_pipe(spawn: &Spawn) -> io::Result<PipeChild> {
        use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT};
        let (in_read, in_write) = pipe()?;
        let (out_read, out_write) = pipe()?;
        let (err_read, err_write) = pipe()?;
        for end in [&in_read, &out_write, &err_write] {
            // SAFETY: the child's ends of the pipes are inherited, ours aren't.
            unsafe { SetHandleInformation(end.0, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) };
        }
        // The child inherits these three alone: another child started meanwhile, whose ends are
        // inheritable for a moment too, is never inherited, nor ours by it through this list.
        let handles = [in_read.0, out_write.0, err_write.0];
        let mut size = 0usize;
        // SAFETY: asks for the list's size, then initializes a buffer of it.
        unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size) };
        let mut list = vec![0u8; size];
        let attributes: LPPROC_THREAD_ATTRIBUTE_LIST = list.as_mut_ptr().cast();
        // SAFETY: as above; the list is deleted below.
        if unsafe { InitializeProcThreadAttributeList(attributes, 1, 0, &mut size) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `handles` outlives the list's use by CreateProcessW below.
        let updated = unsafe {
            UpdateProcThreadAttribute(
                attributes,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                handles.as_ptr().cast(),
                std::mem::size_of_val(&handles),
                null_mut(),
                null(),
            )
        };
        let tree = if updated == 0 {
            Err(io::Error::last_os_error())
        } else {
            create(
                spawn,
                CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | EXTENDED_STARTUPINFO_PRESENT,
                attributes,
                Some((in_read.0, out_write.0, err_write.0)),
            )
        };
        // SAFETY: the list was initialized above.
        unsafe { DeleteProcThreadAttributeList(attributes) };
        let tree = tree?;
        drop((in_read, out_write, err_write));
        // SAFETY: our ends of the pipes, ours alone.
        let (stdin, stdout, stderr) = unsafe {
            (
                File::from_raw_handle(take(in_write) as _),
                File::from_raw_handle(take(out_read) as _),
                File::from_raw_handle(take(err_read) as _),
            )
        };
        Ok(PipeChild { pid: tree.pid, stdin: Box::new(stdin), stdout: Box::new(stdout), stderr: Box::new(stderr), tree })
    }

    pub fn wait(tree: &Tree) -> ExitInfo {
        // SAFETY: waits on the child's handle, ours.
        if unsafe { WaitForSingleObject(tree.process.0, INFINITE) } != WAIT_OBJECT_0 {
            return ExitInfo::default();
        }
        let mut code = 0u32;
        // SAFETY: reads its exit code.
        if unsafe { GetExitCodeProcess(tree.process.0, &mut code) } == 0 {
            return ExitInfo::default();
        }
        ExitInfo { code: Some(code as i32), signal: None }
    }

    impl Tree {
        /// How many processes the job still holds.
        pub fn members(&self) -> Vec<u32> {
            // SAFETY: plain data.
            let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { std::mem::zeroed() };
            // SAFETY: reads the job's accounting into a struct of the size given.
            let ok = unsafe {
                QueryInformationJobObject(
                    self.job.0,
                    JobObjectBasicAccountingInformation,
                    (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                    std::mem::size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                    null_mut(),
                )
            };
            if ok == 0 {
                return Vec::new();
            }
            vec![0; info.ActiveProcesses as usize]
        }

        pub fn hang_up(&self) {}

        /// The job ends with its holder in any case (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`).
        pub fn hang_up_rest(&self) {
            self.kill();
        }

        pub fn terminate(&self) {
            self.kill();
        }

        pub fn kill(&self) {
            // SAFETY: ends every process of our job.
            unsafe { TerminateJobObject(self.job.0, 1) };
        }

        /// A holder shares no console with its child: a console's Ctrl+C is typed into its
        /// pseudoconsole instead (`server.rs`), and a child on pipes takes no signal.
        pub fn signal(&self, _name: &str, _group: Option<i32>) -> io::Result<()> {
            Err(io::Error::new(io::ErrorKind::Unsupported, "no signals on Windows"))
        }
    }
}

pub use imp::{spawn_pipe, spawn_pty, wait, Tree};
