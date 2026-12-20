//! "Claude'a yazdır": an agent drafts a reply to a mail. With a project picked, the project's
//! agent runs read-only in the background in the project's working folder, as a lap's background
//! run does (`Start::background_args`); with none, the first agent that is on runs with its default
//! start in an empty folder of Pitwall's own (`mail-draft/` beside the settings), Claude with no
//! tool at all (`--tools ""`), and writes from the mail and the user's words alone. Either way with
//! the main account and no session of its own kept (`--no-session-persistence`, Codex
//! `--ephemeral`): the mail, and what the user told it of the reply (`note`, 2,000 characters at
//! most), go in on stdin, never on the command line, and its answer is read from stdout. Three
//! minutes at most; the user's cancel ends its process group. While it runs its session is kept
//! apart as the laps' are (`Core::lap_sessions`), so it shows as no session of the project
//! anywhere. Nothing of the mail, the note or the answer is logged or kept.

use std::io::{BufRead, BufReader};
use std::process::Stdio;

use super::*;

/// The longest an agent drafts.
const DRAFT_MOST: Duration = Duration::from_secs(3 * 60);
/// What is read of its answer at most.
const ANSWER_MOST: usize = 256 * 1024;
/// What is given of the mail's text at most.
const MAIL_MOST: usize = 40_000;
/// What is given of the user's words at most.
const NOTE_MOST: usize = 2_000;
/// The empty folder an agent drafts in when no project is picked, beside the settings.
const FREE_DIR: &str = "mail-draft";

/// The fixed instruction, in English whatever the mail's language.
const INSTRUCTION: &str = "Write a reply to the email below. Write it in the language the email is written in, unless the user's instructions below say otherwise. Answer with the body of the reply only: no subject line, no signature, nothing before or after it.";
/// Where it may look, with a project.
const IN_PROJECT: &str = "You may read this project's files for facts the reply needs.";
/// Where it may look, without one.
const NO_PROJECT: &str = "Write it from the email and the user's instructions alone: there are no files to read.";

/// The agent drafting now: its cancel flag.
pub(super) struct Running {
    cancel: Arc<AtomicBool>,
}

/// One line of `codex exec --json`: its type, a thread's id, an item's type and text. Nothing else
/// of it is read.
#[derive(Deserialize)]
struct ExecLine {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    thread_id: Option<String>,
    #[serde(default)]
    item: Option<ExecItem>,
}

#[derive(Deserialize)]
struct ExecItem {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    text: Option<String>,
}

/// What the agent is given: the instruction, what the user told it, then who wrote, when, the
/// subject and the text.
fn prompt(from: &Addr, date: i64, subject: &str, text: &str, note: &str, in_project: bool) -> String {
    let date = chrono::DateTime::from_timestamp_millis(date).map(|date| date.to_rfc2822()).unwrap_or_default();
    let from = if from.name.trim().is_empty() { from.address.clone() } else { format!("{} <{}>", from.name.trim(), from.address) };
    let text: String = text.chars().take(MAIL_MOST).collect();
    let place = if in_project { IN_PROJECT } else { NO_PROJECT };
    let note: String = note.trim().chars().take(NOTE_MOST).collect();
    let note = if note.is_empty() { String::new() } else { format!("\n\nThe user's instructions for this reply:\n{note}") };
    format!("{INSTRUCTION} {place}{note}\n\nFrom: {from}\nDate: {date}\nSubject: {subject}\n\n{text}\n")
}

impl Core {
    /// The agents' sessions drafting now: apart from every project's.
    pub(in crate::core) fn mail_agent_sessions(&self) -> HashSet<String> {
        locked(&self.mail.agent_sessions).clone()
    }

    /// The empty folder an agent drafts in without a project, made readable by the user alone.
    fn mail_free_dir(&self) -> Option<std::path::PathBuf> {
        let dir = self.cfg.settings_file.with_file_name(FREE_DIR);
        std::fs::create_dir_all(&dir).ok()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        }
        Some(dir)
    }

    /// A reply drafted by an agent: the project's in its folder (the first agent on when the
    /// project's is off), else the first agent on from the mail alone. `note` is what the user
    /// told it of the reply.
    pub fn mail_agent_draft(&self, id: &str, path: Option<&str>, note: &str) -> Result<String, Problem> {
        if let Some(path) = path {
            self.mail_project(path).ok_or(Problem::NotFound)?;
        }
        let header = self.mail_header(id)?;
        let text = self.mail_text(id)?;
        let given = prompt(&header.from, header.date, &header.subject, &text, note, path.is_some());
        self.mail_agent_ask(path, &given)
    }

    /// An agent given `given` on stdin, read-only and with no session kept: the project's in its
    /// folder, else the first agent on in Pitwall's own empty folder with no tool. Its answer.
    pub(in crate::core) fn mail_agent_ask(&self, path: Option<&str>, given: &str) -> Result<String, Problem> {
        let project = match path {
            Some(path) => Some(self.mail_project(path).ok_or(Problem::NotFound)?.0),
            None => None,
        };
        let (settings, first_on) = {
            let inner = self.lock();
            let settings = project.as_deref().map(|path| inner.settings.project(path));
            let wanted = settings.as_ref().map(|settings| settings.agent);
            let on = |agent: Agent| super::super::agents::agent_on(&inner, agent);
            let first_on = wanted.filter(|agent| on(*agent)).or_else(|| Agent::ALL.into_iter().find(|agent| on(*agent)));
            (settings, first_on)
        };
        let agent = first_on.ok_or(Problem::Agent)?;
        let start = settings.as_ref().map_or(crate::start::Start { agent, ..Default::default() }, |settings| settings.start_with(agent));
        let dir = match (&project, &settings) {
            (Some(path), Some(settings)) => settings.work_dir(path).ok_or(Problem::NotFound)?,
            _ => self.mail_free_dir().ok_or(Problem::Agent)?,
        };
        let session = (agent == Agent::Claude).then(crate::start::new_uuid);
        let mut args = start.background_args(session.as_deref()).ok_or(Problem::Agent)?;
        // Without a project Claude has no tool at all: nothing to read but what it is given.
        if project.is_none() && agent == Agent::Claude {
            if let Some(at) = args.iter().position(|arg| arg == "--tools") {
                if let Some(tools) = args.get_mut(at + 1) {
                    tools.clear();
                }
            }
        }
        match agent {
            Agent::Claude => args.extend(["--no-session-persistence", "--output-format", "text"].map(str::to_string)),
            Agent::Codex => {
                if let Some(at) = args.iter().position(|arg| arg == "exec") {
                    args.insert(at + 1, "--ephemeral".to_string());
                }
            }
        }
        let program = crate::process::terminal_program(agent.profile().program).ok_or(Problem::Agent)?;
        let mut command = crate::process::terminal_command(&program, &[]);
        command.args(&args).current_dir(&dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        crate::process::without_session_vars(&mut command);
        // The main account: none of another's folders.
        command.env_remove(crate::accounts::ENV);
        command.env_remove(crate::accounts::MEMORY_ENV);
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);

        let cancel = Arc::new(AtomicBool::new(false));
        let mut child = {
            let mut running = locked(&self.mail.agent);
            if running.is_some() {
                return Err(Problem::Busy);
            }
            let child = command.spawn().map_err(|_| Problem::Agent)?;
            *running = Some(Running { cancel: Arc::clone(&cancel) });
            child
        };
        let pid = child.id();
        #[cfg(windows)]
        crate::process::contain(pid);
        if let Some(session) = &session {
            locked(&self.mail.agent_sessions).insert(session.clone());
        }

        if let Some(mut stdin) = child.stdin.take() {
            let given = given.to_string();
            std::thread::spawn(move || {
                use std::io::Write;
                let _ = stdin.write_all(given.as_bytes());
            });
        }

        // Its answer, read as it comes: Claude's text whole, Codex's last message; Codex's thread
        // kept apart as soon as it is named.
        let (done, read) = std::sync::mpsc::channel::<String>();
        if let Some(stdout) = child.stdout.take() {
            let codex = agent == Agent::Codex;
            let apart = Arc::clone(&self.mail.agent_sessions);
            std::thread::spawn(move || {
                let mut answer = String::new();
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else {
                        break;
                    };
                    if !codex {
                        if answer.len() < ANSWER_MOST {
                            answer.push_str(&line);
                            answer.push('\n');
                        }
                        continue;
                    }
                    let Ok(parsed) = serde_json::from_str::<ExecLine>(&line) else {
                        continue;
                    };
                    match parsed.kind.as_str() {
                        "thread.started" => {
                            if let Some(thread) = parsed.thread_id.filter(|id| super::super::reveal::is_session_id(id)) {
                                locked(&apart).insert(thread);
                            }
                        }
                        "item.completed" => {
                            if let Some(text) = parsed.item.filter(|item| item.kind == "agent_message").and_then(|item| item.text) {
                                answer = text.chars().take(ANSWER_MOST).collect();
                            }
                        }
                        _ => {}
                    }
                }
                let _ = done.send(answer);
            });
        }

        let deadline = Instant::now() + DRAFT_MOST;
        let ended = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status.success()),
                Ok(None) => {}
                Err(_) => break Err(Problem::Agent),
            }
            if cancel.load(Ordering::SeqCst) {
                break Err(Problem::Cancelled);
            }
            if Instant::now() >= deadline {
                break Err(Problem::Timeout);
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        if ended.is_err() {
            // Its whole group (on Windows, its job) goes, as a lap's run is stopped.
            crate::process::stop_groups(&[pid], Duration::from_millis(500), Duration::from_secs(1));
            let _ = child.wait();
        }
        let answer = read.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
        *locked(&self.mail.agent) = None;
        locked(&self.mail.agent_sessions).clear();

        if !ended? {
            return Err(Problem::Agent);
        }
        let answer = answer.trim().to_string();
        if answer.is_empty() {
            return Err(Problem::Agent);
        }
        Ok(answer)
    }

    /// "Vazgeç": the agent drafting ends.
    pub fn mail_agent_cancel(&self) {
        if let Some(running) = locked(&self.mail.agent).as_ref() {
            running.cancel.store(true, Ordering::SeqCst);
        }
    }
}
