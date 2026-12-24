//! An agent run once, in the background, for one answer: what Posta's drafts (`mail/agent.rs`) and
//! the second eye (`second_eye/`) share. Its program is run with no shell between and with none of
//! Pitwall's session variables, what it is asked goes in on stdin alone, and it runs in a process
//! group of its own (on Windows a job), ended whole at the limit or when it is called off. Nothing
//! of what it was given or said is kept or logged here.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::Ordering;

use super::*;

/// A run: the agent's program and arguments, the folder it runs in, its account's folder (none: the
/// main one's), what it is given on stdin and how long it has.
pub(super) struct Job<'a> {
    pub agent: Agent,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub dir: &'a Path,
    pub account: Option<&'a Path>,
    pub given: String,
    pub limit: Duration,
}

/// Why a run came to nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Cut {
    /// It couldn't be started or followed.
    Failed,
    Cancelled,
    Timeout,
}

/// Runs `job` to its end: whether it ended well and what `read` made of its output's lines, taken as
/// they come on a thread of their own (none: its output never closed). `started` is told the group's
/// id. Blocks for as long as the agent works.
pub(super) fn run<T: Send + 'static>(
    job: Job,
    cancel: &AtomicBool,
    started: impl FnOnce(u32),
    read: impl FnOnce(&mut dyn Iterator<Item = String>) -> T + Send + 'static,
) -> Result<(bool, Option<T>), Cut> {
    let mut command = process::terminal_command(&job.program, &[]);
    command.args(&job.args).current_dir(job.dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    process::without_session_vars(&mut command);
    crate::accounts::give(&mut command, job.agent, job.account);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);

    // Called off while it was being made ready.
    if cancel.load(Ordering::SeqCst) {
        return Err(Cut::Cancelled);
    }
    let mut child = command.spawn().map_err(|_| Cut::Failed)?;
    let pid = child.id();
    #[cfg(windows)]
    process::contain(pid);
    started(pid);

    if let Some(mut stdin) = child.stdin.take() {
        let given = job.given;
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = stdin.write_all(given.as_bytes());
        });
    }
    let (done, answer) = std::sync::mpsc::channel::<T>();
    if let Some(stdout) = child.stdout.take() {
        std::thread::spawn(move || {
            let _ = done.send(read(&mut BufReader::new(stdout).lines().map_while(Result::ok)));
        });
    }

    let deadline = Instant::now() + job.limit;
    let ended = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status.success()),
            Ok(None) => {}
            Err(_) => break Err(Cut::Failed),
        }
        if cancel.load(Ordering::SeqCst) {
            break Err(Cut::Cancelled);
        }
        if Instant::now() >= deadline {
            break Err(Cut::Timeout);
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    if ended.is_err() {
        // Its whole group (on Windows, its job) goes, as a lap's run is stopped.
        process::stop_groups(&[pid], Duration::from_millis(500), Duration::from_secs(1));
        let _ = child.wait();
    }
    Ok((ended?, answer.recv_timeout(Duration::from_secs(2)).ok()))
}
