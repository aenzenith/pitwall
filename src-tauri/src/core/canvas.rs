//! The canvases: a page an agent wrote for the user (`canvas_show`, `radio/canvas_tools.rs`) with
//! the decisions it asks for, and the way of the user's answer back to the session that asked. The
//! window they are read in, and the file itself, are `crate::canvas`.
//!
//! An answer is one message, made here from what the user picked, and it goes to the asking session
//! alone: into its tab as any message of Pitwall's goes (`send_to_agent`, which writes nothing to an
//! agent that shows a dialog), once it can take one. Until then it is held, tried again every
//! `RETRY` seconds, and says so; it is never called sent before it went. A session outside Pitwall
//! can't be written to: its answer waits until it asks for it (`canvas_answers`).
//!
//! What is written down (`canvases.json`, beside the settings, the user's alone) is each canvas
//! still waiting: its file's path, title and questions, its project, its session. Never a pick, a
//! note or an answer: those are the page's memory, then this file's until they went. Of an answer
//! still held only that there was one is written down, so that a Pitwall that starts again says it
//! never went.

use serde::Deserialize;
use serde_json::Value;

use super::reveal::is_session_id;
use super::send::SendSkip;
use super::signals::Signal;
use super::*;
use crate::canvas::{Page, Refusal};
use crate::i18n::t;

const FILE: &str = "canvases.json";
/// A canvas nobody answered waits this long, then goes into the past ones.
const KEEP_MS: u64 = 14 * 24 * 60 * 60 * 1000;
/// Any canvas leaves the list this long after it was put up.
const PAST_MS: u64 = 30 * 24 * 60 * 60 * 1000;
/// An answer no session came for goes after this long; its canvas waits again.
const AWAY_MS: u64 = 24 * 60 * 60 * 1000;
/// Canvases waiting at once: one session's, and all.
const OF_SESSION: usize = 5;
const OF_ALL: usize = 20;
/// Past ones kept: answered, or put away unanswered.
const PAST_KEPT: usize = 100;
/// Every how many seconds a held answer is tried again, and an old canvas looked for.
const RETRY: u64 = 3;
const SWEEP: u64 = 600;
/// How long an agent started again for its answer may take before it counts as ended.
const STARTS: Duration = Duration::from_secs(60);

/// The bounds of what an agent asks with.
const QUESTIONS_MAX: usize = 20;
const OPTIONS_MAX: usize = 12;
const TITLE_MAX: usize = 80;
const HEADING_MAX: usize = 60;
const QUESTION_MAX: usize = 300;
const LABEL_MAX: usize = 160;
const ID_MAX: usize = 40;
const UNIT_MAX: usize = 20;
/// The bounds of what the user writes with it.
const NOTE_MAX: usize = 4_000;
const FREE_MAX: usize = 8_000;

/// What a question takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Single,
    YesNo,
    Multi,
    Number,
    Text,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub label: String,
    /// The `id` of the element of the canvas that shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Question {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: Kind,
    /// Its name in a few words, over the question; none from an agent that gave none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub question: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<Choice>,
    /// What the agent would pick: an option's id, a list of them, true or false, a number, a text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

/// Why the user's decision wasn't taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Untaken {
    /// Nothing was decided and nothing written.
    Nothing,
    Long,
    Gone,
    /// It was put up again since it was looked at, or an answer to it went or is on its way.
    Stale,
}

impl Untaken {
    fn text(self) -> String {
        match self {
            Self::Nothing => t!("canvas.error.nothing"),
            Self::Long => t!("canvas.error.long"),
            Self::Gone | Self::Stale => t!("canvas.error.gone"),
        }
    }
}

/// What a paired phone is shown of a canvas it opens (`phone/canvas.rs`): its file stays here.
pub(super) struct Shows {
    pub file: PathBuf,
    pub questions: Vec<Question>,
}

/// What the user decided, as the page sends it: a pick and a note by the question's id, and what
/// they wrote under them all.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Decision {
    pub picks: HashMap<String, Value>,
    pub notes: HashMap<String, String>,
    pub free: String,
}

/// Where a canvas's answer stands, for the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Stand {
    /// For the user's decisions.
    Waiting,
    /// On its way: the agent shows a dialog; it goes when that is answered.
    Dialog,
    /// On its way: its session is starting, or can't be read yet.
    Starting,
    /// Its session ended: the user may start it again, and the answer goes then.
    Ended,
    /// Its session runs outside Pitwall: it asks for the answer itself.
    Away,
    /// Its session is in a tab, but its agent's hook says nothing of it, so a dialog of its would
    /// go unseen: nothing is written to it, and it asks for the answer itself. Tried again, for a
    /// hook that comes to speak.
    Unheard,
    /// The text stands in the terminal's input, its Return held back by a dialog that opened.
    Typed,
    /// It couldn't be given.
    Failed,
    Sent,
    /// Put away unanswered (its tab closed, or nobody came to it): it waits for nothing, and can
    /// still be answered while this Pitwall runs.
    Closed,
    /// A past one of an earlier run: its page alone, nothing it asked.
    Past,
}

impl Stand {
    /// It is tried again by itself.
    fn held(self) -> bool {
        matches!(self, Self::Dialog | Self::Starting | Self::Unheard)
    }
}

/// One canvas, as it is written down: whole while it waits, once it is past its page, title,
/// project, agent and time alone (`Record::written`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    id: String,
    /// The page's file.
    file: PathBuf,
    title: String,
    questions: Vec<Question>,
    /// The listed project the session worked in.
    project: String,
    session: String,
    agent: Agent,
    /// It asked from a chat of Pitwall's, not a terminal: it goes on in one.
    #[serde(default)]
    chat: bool,
    /// The account it ran with; none: the main one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account: Option<String>,
    at: u64,
    /// An answer to it was held when this was written: read back, it didn't go.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    held: bool,
    /// It waits for nothing any more. It has no session, so that an older Pitwall lets it go.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    past: bool,
    /// A past one that was answered.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    answered: bool,
}

impl Saved {
    /// What is kept of it once it is past: nothing it asked, and no session.
    fn over(&self, answered: bool) -> Self {
        Self { questions: Vec::new(), session: String::new(), chat: false, account: None, held: false, past: true, answered, ..self.clone() }
    }
}

struct Record {
    saved: Saved,
    stand: Stand,
    /// The answer, until it went.
    answer: Option<String>,
    answered_at: u64,
    /// It is being given right now, off the lock.
    flying: bool,
    /// How many times it was put up: an answer to an earlier asking is none to this one.
    asked: u32,
    /// Its answer stands typed, and its agent was seen at its prompt since: the next turn took it.
    rested: bool,
    /// One went before: the next is told as a change.
    sent: bool,
    /// Its session was started again for it.
    woken: Option<Instant>,
}

impl Record {
    fn new(saved: Saved) -> Self {
        let stand = match (saved.past, saved.held) {
            (true, _) => Stand::Past,
            (false, true) => Stand::Failed,
            (false, false) => Stand::Waiting,
        };
        Self { saved, stand, answer: None, answered_at: 0, flying: false, asked: 0, rested: false, sent: false, woken: None }
    }

    /// Nothing of it is the user's to do in its window any more.
    fn over(&self) -> bool {
        matches!(self.stand, Stand::Sent | Stand::Typed | Stand::Closed | Stand::Past)
    }

    /// The user's answer went: to its last asking, or to the one before it was put away.
    fn answered(&self) -> bool {
        self.saved.answered || self.sent || matches!(self.stand, Stand::Sent | Stand::Typed)
    }

    fn written(&self) -> Saved {
        if self.over() && !self.flying {
            return self.saved.over(self.answered());
        }
        Saved { held: self.flying || self.answer.is_some() || self.stand == Stand::Failed, ..self.saved.clone() }
    }
}

#[derive(Default)]
pub(super) struct Canvases {
    records: Vec<Record>,
}

impl Canvases {
    pub(super) fn load(settings: &Path, now: u64) -> Self {
        let read = fs::read_to_string(settings.with_file_name(FILE)).ok().and_then(|text| serde_json::from_str::<Vec<Saved>>(&text).ok());
        let mut kept = read.unwrap_or_default();
        kept.retain(|saved| now.saturating_sub(saved.at) < PAST_MS && (saved.past || is_session_id(&saved.session)));
        let mut over = kept.iter().filter(|saved| !saved.past).count().saturating_sub(OF_ALL);
        for saved in kept.iter_mut().filter(|saved| !saved.past) {
            if over > 0 || now.saturating_sub(saved.at) >= KEEP_MS {
                *saved = saved.over(false);
            }
            over = over.saturating_sub(1);
        }
        let mut found = Self { records: kept.into_iter().map(Record::new).collect() };
        found.trim();
        found
    }

    /// The oldest of the past ones go, over `PAST_KEPT`.
    fn trim(&mut self) {
        let gone = |record: &Record| record.over() && !record.flying;
        let mut at: Vec<u64> = self.records.iter().filter(|record| gone(record)).map(|record| record.saved.at).collect();
        let over = at.len().saturating_sub(PAST_KEPT);
        if over == 0 {
            return;
        }
        at.sort_unstable();
        let last = at[over - 1];
        let mut left = over;
        self.records.retain(|record| {
            let goes = left > 0 && gone(record) && record.saved.at <= last;
            left -= usize::from(goes);
            !goes
        });
    }

    fn of(&self, id: &str) -> Option<&Record> {
        self.records.iter().find(|record| record.saved.id == id)
    }

    fn of_mut(&mut self, id: &str) -> Option<&mut Record> {
        self.records.iter_mut().find(|record| record.saved.id == id)
    }
}

/// A canvas for the snapshot: nothing it asks, nothing answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CanvasView {
    pub id: String,
    pub title: String,
    pub project: String,
    pub project_name: String,
    pub agent: Agent,
    /// Its session's tab of the terminal panel, while there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab: Option<u64>,
    pub stand: Stand,
    /// The user answered it.
    pub answered: bool,
    pub questions: usize,
    /// When it was last put up.
    pub at: u64,
}

/// A canvas opened in the window: its page (or why there is none) and what it asks.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Canvas {
    pub title: String,
    pub file: String,
    pub questions: Vec<Question>,
    pub page: Option<Page>,
    pub refusal: Option<Refusal>,
}

/* ---------- what an agent asks with ---------- */

/// One line of an agent's words: no control character, trimmed.
fn line(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_string()
}

/// `text` as it is, but its control characters: what the user wrote may have lines.
fn lines(text: &str, max: usize) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let kept: String = text.trim().chars().filter(|c| *c == '\n' || !c.is_control()).take(max).collect();
    kept.trim_end().to_string()
}

fn named(value: &Value, key: &str, max: usize, whose: &str) -> Result<String, String> {
    let text = value.get(key).and_then(Value::as_str).map(line).unwrap_or_default();
    match text.chars().count() {
        0 => Err(format!("{whose} has no `{key}`.")),
        count if count > max => Err(format!("{whose}: `{key}` is {count} characters, {max} at most.")),
        _ => Ok(text),
    }
}

fn is_name(text: &str) -> bool {
    !text.is_empty() && text.len() <= ID_MAX && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// A canvas's title, as an agent gives it.
pub(super) fn title_of(args: &Value) -> Result<String, String> {
    named(args, "title", TITLE_MAX, "The call")
}

/// The questions an agent asks with a canvas, checked; else what is wrong with them, for it.
pub(super) fn questions_of(args: &Value) -> Result<Vec<Question>, String> {
    let asked = match args.get("questions") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(asked)) => asked,
        Some(_) => return Err("`questions` is a list.".into()),
    };
    if asked.len() > QUESTIONS_MAX {
        return Err(format!("{} questions, {QUESTIONS_MAX} at most.", asked.len()));
    }
    let mut questions: Vec<Question> = Vec::with_capacity(asked.len());
    for (at, value) in asked.iter().enumerate() {
        let whose = format!("Question {}", at + 1);
        let id = value.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        if !is_name(&id) {
            return Err(format!("{whose}: `id` is {ID_MAX} letters, digits, - or _ at most."));
        }
        let whose = format!("Question `{id}`");
        if questions.iter().any(|known| known.id == id) {
            return Err(format!("{whose} is there twice."));
        }
        let kind = match value.get("type").and_then(Value::as_str) {
            Some("single") => Kind::Single,
            Some("yesno") => Kind::YesNo,
            Some("multi") => Kind::Multi,
            Some("number") => Kind::Number,
            Some("text") => Kind::Text,
            _ => return Err(format!("{whose}: `type` is one of single, yesno, multi, number and text.")),
        };
        let title = match value.get("title") {
            None | Some(Value::Null) => None,
            Some(_) => Some(named(value, "title", HEADING_MAX, &whose)?),
        };
        let question = named(value, "question", QUESTION_MAX, &whose)?;

        let mut options: Vec<Choice> = Vec::new();
        if matches!(kind, Kind::Single | Kind::Multi) {
            let given = value.get("options").and_then(Value::as_array).filter(|given| !given.is_empty()).ok_or_else(|| format!("{whose} has no `options` to pick from."))?;
            if given.len() > OPTIONS_MAX {
                return Err(format!("{whose}: {} options, {OPTIONS_MAX} at most.", given.len()));
            }
            for option in given {
                let id = option.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                if !is_name(&id) || options.iter().any(|known| known.id == id) {
                    return Err(format!("{whose}: each option has an `id` of its own, {ID_MAX} letters, digits, - or _ at most."));
                }
                let whose = format!("{whose}, option `{id}`");
                let label = named(option, "label", LABEL_MAX, &whose)?;
                let anchor = option.get("anchor").and_then(Value::as_str).map(str::to_string);
                if anchor.as_deref().is_some_and(|anchor| !is_name(anchor)) {
                    return Err(format!("{whose}: `anchor` is the `id` of an element of the page: {ID_MAX} letters, digits, - or _ at most, no selector."));
                }
                options.push(Choice { id, label, anchor });
            }
        }

        let number = |key: &str| value.get(key).and_then(Value::as_f64).filter(|_| kind == Kind::Number);
        let (min, max) = (number("min"), number("max"));
        if min.zip(max).is_some_and(|(min, max)| min > max) {
            return Err(format!("{whose}: `min` is over `max`."));
        }
        let unit = value.get("unit").and_then(Value::as_str).map(line).filter(|unit| kind == Kind::Number && !unit.is_empty());
        if unit.as_deref().is_some_and(|unit| unit.chars().count() > UNIT_MAX) {
            return Err(format!("{whose}: `unit` is {UNIT_MAX} characters at most."));
        }
        let mut made = Question { id, kind, title, question, options, recommended: None, unit, min, max };
        if let Some(recommended) = value.get("recommended").filter(|value| !value.is_null()) {
            // Written down and drawn: a text one has the bounds of a label.
            let sound = decided(&made, recommended).is_some() && recommended.as_str().is_none_or(|text| text.chars().count() <= QUESTION_MAX);
            if !sound {
                return Err(format!("{whose}: `recommended` is no answer to it (an option's id, a list of them, true or false, a number within its bounds, a text)."));
            }
            made.recommended = Some(recommended.clone());
        }
        questions.push(made);
    }
    Ok(questions)
}

/* ---------- the answer's words ---------- */

/// `12`, `2.5`: a whole number without its dot.
fn figure(number: f64) -> String {
    if number.fract() == 0.0 && number.abs() < 1e15 {
        format!("{number:.0}")
    } else {
        number.to_string()
    }
}

/// What was picked for `question`, in words; none when nothing was, or it is no answer to it.
fn decided(question: &Question, pick: &Value) -> Option<String> {
    let option = |id: &Value| {
        let id = id.as_str()?;
        question.options.iter().find(|option| option.id == id).map(|option| format!("{} {}", option.id, option.label))
    };
    match question.kind {
        Kind::Single => option(pick),
        Kind::YesNo => pick.as_bool().map(|yes| if yes { t!("canvas.answer.yes") } else { t!("canvas.answer.no") }),
        Kind::Multi => {
            let picked = pick.as_array().filter(|picked| !picked.is_empty() && picked.len() <= OPTIONS_MAX)?;
            picked.iter().map(option).collect::<Option<Vec<_>>>().map(|picked| picked.join(", "))
        }
        Kind::Number => {
            let number = pick.as_f64().filter(|number| number.is_finite())?;
            let inside = question.min.is_none_or(|min| number >= min) && question.max.is_none_or(|max| number <= max);
            inside.then(|| match &question.unit {
                Some(unit) => format!("{} {unit}", figure(number)),
                None => figure(number),
            })
        }
        Kind::Text => pick.as_str().map(|text| lines(text, NOTE_MAX)).filter(|text| !text.is_empty()),
    }
}

/// `text` with its lines under the first set in as far as a note is.
fn set_in(text: &str) -> String {
    text.replace('\n', "\n    ")
}

/// The message the session is given; none when the user decided nothing and wrote nothing.
fn message(title: &str, questions: &[Question], decision: &Decision, again: bool) -> Option<String> {
    let free = lines(&decision.free, FREE_MAX);
    let mut any = !free.is_empty();
    let mut out = vec![match (questions.is_empty(), again) {
        (false, false) => t!("canvas.answer.head", title = title),
        (false, true) => t!("canvas.answer.headAgain", title = title),
        (true, false) => t!("canvas.answer.noteHead", title = title),
        (true, true) => t!("canvas.answer.noteHeadAgain", title = title),
    }];
    for question in questions {
        let picked = decision.picks.get(&question.id).and_then(|pick| decided(question, pick));
        let note = decision.notes.get(&question.id).map(|note| lines(note, NOTE_MAX)).filter(|note| !note.is_empty());
        any |= picked.is_some() || note.is_some();
        out.push(format!("{}: {}", question.id, picked.map_or_else(|| t!("canvas.answer.undecided"), |picked| set_in(&picked))));
        if let Some(note) = note {
            out.push(format!("    {}", t!("canvas.answer.note", note = set_in(&note))));
        }
    }
    if !free.is_empty() {
        out.push(if questions.is_empty() { free } else { t!("canvas.answer.free", note = free) });
    }
    any.then(|| out.join("\n"))
}

/* ---------- where the session is ---------- */

/// Where the session that asked stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    /// In this tab of Pitwall's.
    Tab(u64),
    /// Resting in it (`rest.rs`).
    Resting(u64),
    /// In no tab of Pitwall's, and running.
    Away,
    /// Not running; the tab it was last in, while that is open.
    Ended(Option<u64>),
    /// It can't be told, or its agent is coming up.
    Unsure,
}

/// The tab `session` of `agent` is in, or was last seen in; never one of the laps'.
pub(super) fn tab_of(inner: &Inner, agent: Agent, session: &str) -> Option<u64> {
    let holds = |view: &&TerminalView| match &view.chat {
        Some(chat) => chat.agent == agent && chat.session.as_deref() == Some(session),
        None => inner.tab_seen.get(&view.id).is_some_and(|(seen, id)| *seen == agent && id == session),
    };
    inner.terminal_list.iter().filter(|view| !view.apart).find(holds).map(|view| view.id)
}

pub(super) fn views(inner: &Inner) -> Vec<CanvasView> {
    let view = |record: &Record| {
        let saved = &record.saved;
        CanvasView {
            id: saved.id.clone(),
            title: saved.title.clone(),
            project: saved.project.clone(),
            project_name: super::signals::name_of(inner, &saved.project),
            agent: saved.agent,
            tab: tab_of(inner, saved.agent, &saved.session),
            stand: record.stand,
            answered: record.answered(),
            questions: saved.questions.len(),
            at: saved.at,
        }
    };
    inner.canvases.records.iter().map(view).collect()
}

/// What a canvas was put up as.
pub(super) struct Shown {
    /// The answer comes as the session's next message; else it reads it (`canvas_answers`).
    pub comes: bool,
}

impl Core {
    /// Writes down the canvases, those that wait and the past ones. The lock on the file is taken first
    /// and the list read under it, so that a later list is never written over by an earlier one.
    fn canvases_save(&self) {
        static WRITING: Mutex<()> = Mutex::new(());
        let _writing = WRITING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let kept: Vec<Saved> = self.lock().canvases.records.iter().map(Record::written).collect();
        let file = self.cfg.settings_file.with_file_name(FILE);
        if kept.is_empty() {
            let _ = fs::remove_file(file);
        } else if let Ok(json) = serde_json::to_string(&kept) {
            let _ = write_private(&file, &json);
        }
    }

    /// Puts a canvas up for `session` of `agent`, which works in `project`: `file` a page that may
    /// be shown (`crate::canvas::allowed`). The same session's canvas of the same file is put up
    /// anew under the id it had. The user is told, and it opens by itself unless they turned that off.
    pub(super) fn canvas_put_up(&self, agent: Agent, session: &str, project: &str, file: PathBuf, title: String, questions: Vec<Question>) -> Result<Shown, String> {
        let now = now_ms();
        let place = self.canvas_place(agent, session);
        let mut unheard = false;
        let id = {
            let mut inner = self.lock();
            let inner = &mut *inner;
            let tab = match place {
                Place::Tab(id) | Place::Resting(id) | Place::Ended(Some(id)) => inner.terminal_list.iter().find(|view| view.id == id),
                _ => None,
            };
            let (chat, account) = (tab.is_some_and(|view| view.kind == super::chat::CHAT), tab.and_then(|view| view.account.clone()));
            unheard |= !chat && matches!(place, Place::Tab(_));
            let records = &mut inner.canvases.records;
            let known = records.iter_mut().find(|record| record.saved.agent == agent && record.saved.session == session && record.saved.file == file);
            if let Some(record) = known {
                record.saved = Saved { title: title.clone(), questions, project: project.into(), chat, account, at: now, ..record.saved.clone() };
                // It asks anew: an answer that didn't go yet was to the last asking, and the page
                // still holds its picks. One being written right now goes, and this waits after it.
                record.asked += 1;
                record.answer = None;
                record.woken = None;
                record.stand = Stand::Waiting;
                record.sent = false;
                record.saved.id.clone()
            } else {
                let waiting = |record: &&Record| !record.over();
                if records.iter().filter(waiting).filter(|record| record.saved.session == session).count() >= OF_SESSION {
                    return Err(format!("{OF_SESSION} canvases of this session wait for the user already: show one of them again, or wait for an answer."));
                }
                if records.iter().filter(waiting).count() >= OF_ALL {
                    return Err(format!("{OF_ALL} canvases wait for the user already, of every session together."));
                }
                let id: String = crate::canvas::random_id().ok_or("Pitwall couldn't make an id for it.")?.chars().take(16).collect();
                let saved = Saved { id: id.clone(), file, title: title.clone(), questions, project: project.into(), session: session.into(), agent, chat, account, at: now, held: false, past: false, answered: false };
                // The page is one row of the list: a past asking of the same file gives way to this one.
                records.retain(|record| record.flying || !record.over() || record.saved.file != saved.file || !same_path(&record.saved.project, project));
                records.push(Record::new(saved));
                inner.canvases.trim();
                id
            }
        };
        self.canvases_save();
        let name = self.project_name(project);
        self.signal_canvas(Signal { kind: SignalKind::CanvasReady, path: project.into(), name, detail: Some(title), agent }, &id);
        self.notify();
        let opens = self.lock().settings.canvas_auto_open;
        if opens {
            self.emit(CoreEvent::CanvasUp(id));
        }
        let module = agent.module();
        unheard &= module.untold() == SendSkip::Unhooked && module.hook_word(self, session).is_none();
        Ok(Shown { comes: place != Place::Away && !unheard })
    }

    /// The canvas a banner or a missed line is about: its id, else the newest of that title.
    pub(super) fn canvas_named(&self, project: &str, detail: &str) -> Option<String> {
        let inner = self.lock();
        let records = &inner.canvases.records;
        let found = inner.canvases.of(detail).or_else(|| records.iter().rev().find(|record| record.saved.title == detail && same_path(&record.saved.project, project)));
        found.map(|record| record.saved.id.clone())
    }

    /// Canvas `id` for the window: its page under an address of its own, and its questions.
    pub fn canvas_open(&self, id: &str) -> Option<Canvas> {
        let saved = self.lock().canvases.of(id)?.saved.clone();
        let page = crate::canvas::open_page(&saved.file);
        let file = saved.file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Some(Canvas { title: saved.title, file, questions: saved.questions, refusal: page.as_ref().err().copied(), page: page.ok() })
    }

    /// The canvas waits for the user no more, unanswered (its tab closed): it stays among the past
    /// ones. One whose answer is on its way or went is left as it is.
    pub fn canvas_put_away(&self, id: &str) {
        {
            let mut inner = self.lock();
            let Some(record) = inner.canvases.of_mut(id).filter(|record| !record.flying && matches!(record.stand, Stand::Waiting | Stand::Failed | Stand::Ended)) else {
                return;
            };
            record.stand = Stand::Closed;
            record.answer = None;
            record.woken = None;
            inner.canvases.trim();
        }
        self.canvases_save();
        self.notify();
    }

    /// The canvases whose file is no longer there. Off the main thread.
    pub fn canvas_gone(&self) -> Vec<String> {
        let files: Vec<(String, PathBuf)> = self.lock().canvases.records.iter().map(|record| (record.saved.id.clone(), record.saved.file.clone())).collect();
        files.into_iter().filter(|(_, file)| !file.is_file()).map(|(id, _)| id).collect()
    }

    /// The canvas goes from the list for good, whatever it waited for (× in the list).
    pub fn canvas_dismiss(&self, id: &str) {
        self.lock().canvases.records.retain(|record| record.saved.id != id);
        self.canvases_save();
        self.notify();
    }

    /// The answer as it would go, for the clipboard; none when there is nothing in it.
    pub fn canvas_text(&self, id: &str, decision: &Decision) -> Option<String> {
        let inner = self.lock();
        let record = inner.canvases.of(id)?;
        message(&record.saved.title, &record.saved.questions, decision, record.sent)
    }

    /// The user's decision goes to the session that asked: at once when it can take it, else as its
    /// stand says, which is given back: the window closes the tab of one that needs nothing more.
    /// Off the main thread.
    pub fn canvas_send(self: &Arc<Self>, id: &str, decision: &Decision) -> Result<Stand, String> {
        self.canvas_take(id, None, decision).map_err(Untaken::text)
    }

    /// `canvas_send`, of an answer to the asking of `seen` alone (`CanvasView::at`): a paired phone
    /// may still show the questions of an earlier one, and gives one answer to each (`phone/`).
    pub(super) fn canvas_send_seen(self: &Arc<Self>, id: &str, seen: u64, decision: &Decision) -> Result<Stand, Untaken> {
        self.canvas_take(id, Some(seen), decision)
    }

    fn canvas_take(self: &Arc<Self>, id: &str, seen: Option<u64>, decision: &Decision) -> Result<Stand, Untaken> {
        {
            let mut inner = self.lock();
            // A past one of an earlier run has no session to answer.
            let record = inner.canvases.of_mut(id).filter(|record| record.stand != Stand::Past).ok_or(Untaken::Gone)?;
            // Two presses are one answer, and one typed waits for its Return in the tab.
            let given = record.flying || record.answer.is_some() || record.stand == Stand::Typed;
            if seen.is_some_and(|seen| seen != record.saved.at || given || record.answered()) {
                return Err(Untaken::Stale);
            }
            let text = message(&record.saved.title, &record.saved.questions, decision, record.sent).ok_or(Untaken::Nothing)?;
            // What a tab is given is cut there (`send.rs`): never without a word.
            if text.len() > super::send::SEND_BYTES {
                return Err(Untaken::Long);
            }
            if given {
                return Ok(record.stand);
            }
            record.answer = Some(text);
            record.answered_at = now_ms();
            record.stand = Stand::Starting;
        }
        self.canvases_save();
        self.canvas_give(id);
        self.lock().canvases.of(id).map(|record| record.stand).ok_or(Untaken::Gone)
    }

    /// Canvas `id` for a paired phone: its file, for the door alone, and what it asks.
    pub(super) fn canvas_shows(&self, id: &str) -> Option<Shows> {
        self.lock().canvases.of(id).map(|record| Shows { file: record.saved.file.clone(), questions: record.saved.questions.clone() })
    }

    /// Takes an answer that didn't go yet back, to be changed. False when it went meanwhile.
    pub fn canvas_let_go(&self, id: &str) -> bool {
        {
            let mut inner = self.lock();
            let Some(record) = inner.canvases.of_mut(id).filter(|record| !record.flying && !record.over()) else {
                return false;
            };
            record.answer = None;
            record.woken = None;
            record.stand = Stand::Waiting;
        }
        self.canvases_save();
        self.notify();
        true
    }

    /// Starts the session that ended again, where it was (its tab, else a new one), and holds its
    /// answer until it is up. Off the main thread.
    pub fn canvas_resume(self: &Arc<Self>, id: &str) -> Result<(), String> {
        let saved = self.lock().canvases.of(id).filter(|record| record.stand == Stand::Ended && !record.flying).map(|record| record.saved.clone()).ok_or_else(|| t!("canvas.error.gone"))?;
        let failed = || t!(&agent_key(saved.agent, "canvas.error.resume"));
        if !self.agent_on(saved.agent) {
            return Err(failed());
        }
        let up = match self.canvas_place(saved.agent, &saved.session) {
            Place::Ended(Some(tab)) => self.radio_wake_tab(&saved.project, tab),
            Place::Ended(None) => {
                let (account, read_only) = match saved.agent.module().opens_for_phone(self, &saved.project, &saved.session) {
                    Ok((_, account, read_only)) => (account.or_else(|| saved.account.clone()), read_only),
                    Err(_) => return Err(failed()),
                };
                self.reopen_closed(&saved.project, saved.agent, &saved.session, saved.chat, None, account, read_only, None).is_some()
            }
            // It runs by now: the answer only has to be tried.
            _ => true,
        };
        if !up {
            return Err(failed());
        }
        if let Some(record) = self.lock().canvases.of_mut(id) {
            record.stand = Stand::Starting;
            record.woken = Some(Instant::now());
        }
        self.notify();
        Ok(())
    }

    /// The answers waiting for `session` of `agent`, which asks for them itself: each once.
    pub(super) fn canvas_take_answers(&self, agent: Agent, session: &str) -> Vec<String> {
        let taken: Vec<String> = {
            let mut inner = self.lock();
            let own = inner.canvases.records.iter_mut().filter(|record| record.saved.agent == agent && record.saved.session == session && !record.flying);
            own.filter_map(|record| {
                let text = record.answer.take()?;
                record.stand = Stand::Sent;
                record.sent = true;
                Some(text)
            })
            .collect()
        };
        if !taken.is_empty() {
            self.canvases_save();
            self.notify();
        }
        taken
    }

    /// How many canvases of `session` wait for the user.
    pub(super) fn canvas_waiting(&self, agent: Agent, session: &str) -> usize {
        self.lock().canvases.records.iter().filter(|record| record.saved.agent == agent && record.saved.session == session && !record.over()).count()
    }

    pub(super) fn canvas_place(&self, agent: Agent, session: &str) -> Place {
        let (tab, chat) = {
            let inner = self.lock();
            let tab = tab_of(&inner, agent, session);
            (tab, tab.is_some_and(|id| inner.terminal_list.iter().any(|view| view.id == id && view.kind == super::chat::CHAT)))
        };
        if let Some(id) = tab.filter(|_| chat) {
            return match self.chat_rest_of(id) {
                Some((crate::chat::ChatState::Exited, false, _)) => Place::Ended(Some(id)),
                Some(_) => Place::Tab(id),
                None => Place::Unsure,
            };
        }
        if let Some(id) = tab.filter(|id| self.rest_session(*id).is_some_and(|(resting, _)| resting == session)) {
            return Place::Resting(id);
        }
        let Some(running) = self.running_afresh(agent) else {
            return Place::Unsure;
        };
        match running.get(session) {
            Some(run) => match self.pitwall_terminal(&run.lineage) {
                // One that another session of the tab started runs under it, not in it: what is
                // typed there is that one's.
                Some((id, _)) if self.tab_seen(id).is_some_and(|(seen, held)| seen == agent && held != session && running.contains_key(&held)) => Place::Away,
                Some((id, _)) => Place::Tab(id),
                None => Place::Away,
            },
            None if tab.is_some_and(|id| self.agent_may_run_in(id)) => Place::Unsure,
            None => Place::Ended(tab),
        }
    }

    /// Gives canvas `id`'s answer to its session, once, and notes what came of it.
    fn canvas_give(self: &Arc<Self>, id: &str) {
        self.canvas_give_with(
            id,
            |agent, session| if self.agent_on(agent) { self.canvas_place(agent, session) } else { Place::Ended(None) },
            |tab, text| self.send_to_agent(tab, text).map_or((Some(SendSkip::Failed), false), |result| (result.skipped, result.pasted)),
            |tab| self.wake_rest(tab),
        );
    }

    /// `canvas_give` with where its session is, the writing and the waking given: the text is taken
    /// out of the record while it is written, so two tries never write it twice, and put back when
    /// nothing was.
    fn canvas_give_with(&self, id: &str, place: impl Fn(Agent, &str) -> Place, write: impl Fn(u64, &str) -> (Option<SendSkip>, bool), wake: impl Fn(u64) -> bool) {
        let (agent, session, text, woken, asked, stood) = {
            let mut inner = self.lock();
            let Some(record) = inner.canvases.of_mut(id).filter(|record| !record.flying) else {
                return;
            };
            let Some(text) = record.answer.take() else {
                return;
            };
            record.flying = true;
            (record.saved.agent, record.saved.session.clone(), text, record.woken.is_some_and(|at| at.elapsed() < STARTS), record.asked, record.stand)
        };

        let ended = if woken { Stand::Starting } else { Stand::Ended };
        let stand = match place(agent, &session) {
            Place::Tab(tab) => match write(tab, &text) {
                (_, true) => Stand::Typed,
                (None, _) => Stand::Sent,
                (Some(SendSkip::Dialog), _) => Stand::Dialog,
                (Some(SendSkip::Resting), _) => {
                    wake(tab);
                    Stand::Starting
                }
                (Some(SendSkip::Unhooked), _) if !woken => Stand::Unheard,
                (Some(SendSkip::Unknown | SendSkip::Unhooked | SendSkip::Starting), _) => Stand::Starting,
                (Some(SendSkip::Ended | SendSkip::Gone), _) => ended,
                (Some(SendSkip::Busy | SendSkip::Failed | SendSkip::Admin | SendSkip::Laps), _) => Stand::Failed,
            },
            Place::Resting(tab) => {
                wake(tab);
                Stand::Starting
            }
            Place::Away => Stand::Away,
            Place::Ended(_) => ended,
            Place::Unsure => Stand::Starting,
        };

        {
            let mut inner = self.lock();
            if let Some(record) = inner.canvases.of_mut(id) {
                record.flying = false;
                let went = matches!(stand, Stand::Sent | Stand::Typed);
                record.sent |= went;
                // Put up again meanwhile: it waits, whatever became of the answer to the last asking.
                if record.asked == asked {
                    record.stand = stand;
                    // One that failed is the page's again, which still holds the picks.
                    record.answer = (!went && stand != Stand::Failed).then_some(text);
                    record.rested = false;
                    if went {
                        record.woken = None;
                    }
                }
            }
        }
        if stand != stood {
            self.canvases_save();
        }
        self.notify();
    }

    /// The held answers tried again, and what is too old let go.
    pub(super) fn canvas_tick(self: &Arc<Self>, tick: u64) {
        if tick.is_multiple_of(SWEEP) {
            self.canvas_sweep(now_ms());
        }
        if !tick.is_multiple_of(RETRY) {
            return;
        }
        self.canvas_typed();
        let held: Vec<String> = self.lock().canvases.records.iter().filter(|record| record.stand.held() && record.answer.is_some() && !record.flying).map(|record| record.saved.id.clone()).collect();
        if held.is_empty() || self.canvas_busy.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let core = Arc::clone(self);
        thread::spawn(move || {
            for id in held {
                core.canvas_give(&id);
            }
            core.canvas_busy.store(false, std::sync::atomic::Ordering::SeqCst);
        });
    }

    /// An answer that stands typed went once its agent, at its prompt since, began a turn: the user
    /// pressed Return there. One at work goes on after a dialog too, which tells nothing.
    fn canvas_typed(&self) {
        let went = {
            let mut inner = self.lock();
            let Inner { canvases, scanned, .. } = &mut *inner;
            let mut went = false;
            for record in canvases.records.iter_mut().filter(|record| record.stand == Stand::Typed) {
                let Some(state) = scanned.iter().find(|state| state.agent == record.saved.agent && state.id == record.saved.session) else {
                    continue;
                };
                match state.phase {
                    SessionPhase::Working if record.rested => {
                        record.stand = Stand::Sent;
                        went = true;
                    }
                    SessionPhase::Working => {}
                    SessionPhase::Waiting => record.rested |= !super::send::asks(state),
                    SessionPhase::Idle => record.rested = true,
                }
            }
            went
        };
        if went {
            self.notify();
        }
    }

    fn canvas_sweep(&self, now: u64) {
        let changed = {
            let mut inner = self.lock();
            let records = &mut inner.canvases.records;
            let before = records.len();
            records.retain(|record| record.flying || now.saturating_sub(record.saved.at) < PAST_MS);
            let mut changed = records.len() != before;
            for record in records.iter_mut().filter(|record| !record.over() && !record.flying && now.saturating_sub(record.saved.at) >= KEEP_MS) {
                record.stand = Stand::Closed;
                record.answer = None;
                record.woken = None;
                changed = true;
            }
            for record in records.iter_mut().filter(|record| matches!(record.stand, Stand::Away | Stand::Unheard) && !record.flying && now.saturating_sub(record.answered_at) >= AWAY_MS) {
                record.answer = None;
                record.stand = Stand::Waiting;
                changed = true;
            }
            changed
        };
        if changed {
            self.canvases_save();
            self.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use serde_json::json;

    use super::*;

    const SESSION: &str = "0b5f3a52-6c1e-4b0e-9f0a-2f6f0f5f8a11";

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

    fn put_up(core: &Core, tmp: &Path, session: &str, file: &str) -> String {
        let questions = questions_of(&json!({ "questions": [
            { "id": "L", "type": "single", "question": "Where?", "options": [{ "id": "L1", "label": "Under", "anchor": "L1" }, { "id": "L2", "label": "Over" }], "recommended": "L1" },
            { "id": "T", "type": "yesno", "question": "Build it?" },
        ] }))
        .unwrap();
        let path = tmp.join(file);
        core.canvas_put_up(Agent::Claude, session, &tmp.to_string_lossy(), path.clone(), file.to_string(), questions).map(|_| ()).unwrap();
        let inner = core.lock();
        let found = inner.canvases.records.iter().find(|record| record.saved.file == path).unwrap();
        found.saved.id.clone()
    }

    fn picked() -> Decision {
        Decision { picks: HashMap::from([("L".into(), json!("L2"))]), notes: HashMap::from([("T".into(), "SECRET words".into())]), free: String::new() }
    }

    /// An agent waits on this answer, and nobody would see it go missing or go twice: while its
    /// dialog is up nothing is written and the answer stays held; once it closed it goes, once.
    #[test]
    fn an_answer_waits_out_a_dialog_and_goes_once() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let id = put_up(&core, tmp.path(), SESSION, "a.html");
        let stand = || core.lock().canvases.of(&id).map(|record| (record.stand, record.answer.is_some())).unwrap();
        let text = core.canvas_text(&id, &picked()).unwrap();
        core.lock().canvases.of_mut(&id).unwrap().answer = Some(text.clone());

        let written: RefCell<Vec<String>> = RefCell::default();
        let give = |place: Place, skip: Option<SendSkip>, pasted: bool| {
            core.canvas_give_with(
                &id,
                |_, _| place,
                |_, text| {
                    if skip.is_none() || pasted {
                        written.borrow_mut().push(text.to_string());
                    }
                    (skip, pasted)
                },
                |_| true,
            )
        };
        for (place, skip, stands) in [
            (Place::Tab(1), Some(SendSkip::Dialog), Stand::Dialog),
            (Place::Resting(1), None, Stand::Starting),
            (Place::Unsure, None, Stand::Starting),
            (Place::Ended(None), None, Stand::Ended),
            (Place::Away, None, Stand::Away),
        ] {
            give(place, skip, false);
            assert_eq!((stand(), written.borrow().len()), ((stands, true), 0), "{place:?}");
        }
        for _ in 0..3 {
            give(Place::Tab(1), None, false);
        }
        assert_eq!((stand(), &*written.borrow()), ((Stand::Sent, false), &vec![text.clone()]));
        assert!(!core.canvas_let_go(&id), "one that went is not taken back");

        // One whose text stands in the input is never typed a second time.
        core.lock().canvases.of_mut(&id).unwrap().answer = Some(text);
        for _ in 0..3 {
            give(Place::Tab(1), Some(SendSkip::Dialog), true);
        }
        assert_eq!((stand(), written.borrow().len()), ((Stand::Typed, false), 2));
    }

    /// A canvas put up again asks anew: an answer held to the last asking never goes to it, and one
    /// being written as it is put up doesn't mark it answered.
    #[test]
    fn a_canvas_put_up_again_waits_for_a_new_answer() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let id = put_up(&core, tmp.path(), SESSION, "a.html");
        let stand = || core.lock().canvases.of(&id).map(|record| (record.stand, record.answer.is_some())).unwrap();
        let answer = |core: &Core| core.lock().canvases.of_mut(&id).unwrap().answer = Some("first".into());

        answer(&core);
        core.canvas_give_with(&id, |_, _| Place::Away, |_, _| (None, false), |_| true);
        assert_eq!(stand(), (Stand::Away, true));
        put_up(&core, tmp.path(), SESSION, "a.html");
        assert_eq!(stand(), (Stand::Waiting, false));

        answer(&core);
        core.canvas_give_with(
            &id,
            |_, _| Place::Tab(1),
            |_, _| {
                put_up(&core, tmp.path(), SESSION, "a.html");
                (None, false)
            },
            |_| true,
        );
        assert_eq!(stand(), (Stand::Waiting, false));
    }

    /// Two sessions ask in one project: each one's answer is looked for under its own id, never the
    /// other's, and the one that reads its answers itself gets its own, once.
    #[test]
    fn an_answer_reaches_the_asking_session_alone() {
        let other = "11111111-2222-4333-8444-555555555555";
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let id = put_up(&core, tmp.path(), SESSION, "a.html");
        put_up(&core, tmp.path(), other, "b.html");
        let text = core.canvas_text(&id, &picked()).unwrap();
        core.lock().canvases.of_mut(&id).unwrap().answer = Some(text.clone());

        let asked: RefCell<Vec<(Agent, String)>> = RefCell::default();
        core.canvas_give_with(
            &id,
            |agent, session| {
                asked.borrow_mut().push((agent, session.to_string()));
                Place::Away
            },
            |_, _| panic!("nothing is written to a session outside Pitwall"),
            |_| panic!("nor is it woken"),
        );
        assert_eq!(*asked.borrow(), [(Agent::Claude, SESSION.to_string())]);
        assert!(core.canvas_take_answers(Agent::Claude, other).is_empty());
        assert!(core.canvas_take_answers(Agent::Codex, SESSION).is_empty());
        assert_eq!(core.canvas_take_answers(Agent::Claude, SESSION), [text]);
        assert!(core.canvas_take_answers(Agent::Claude, SESSION).is_empty(), "each once");
    }

    /// A Pitwall that starts again (an update) still has the canvases that wait, and nothing the
    /// user picked or wrote was put on the disk with them.
    #[test]
    fn a_canvas_outlives_a_restart_and_no_words_are_written() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("config").join(FILE);
        let core = core_in(tmp.path());
        let id = put_up(&core, tmp.path(), SESSION, "a.html");
        let text = core.canvas_text(&id, &picked()).unwrap();
        assert!(text.contains("SECRET words"));
        core.lock().canvases.of_mut(&id).unwrap().answer = Some(text);
        core.canvas_give_with(&id, |_, _| Place::Away, |_, _| (None, false), |_| true);
        core.canvases_save();
        assert!(!fs::read_to_string(&file).unwrap().contains("SECRET"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }

        // The answer held is lost with the Pitwall that held it, and the canvas says so.
        let again = Canvases::load(&tmp.path().join("config").join("settings.json"), now_ms());
        let found = again.of(&id).unwrap();
        assert_eq!((found.stand, found.saved.questions.len(), found.saved.session.as_str()), (Stand::Failed, 2, SESSION));
        core.canvas_dismiss(&id);
        assert!(!file.exists());
    }

    /// An answered canvas and one whose tab was closed come back after a restart as past ones, with
    /// nothing they asked and no session on the disk; the list alone lets one go for good.
    #[test]
    fn past_canvases_outlive_a_restart_without_what_they_asked() {
        let tmp = tempfile::tempdir().unwrap();
        let settings = tmp.path().join("config").join("settings.json");
        let core = core_in(tmp.path());
        let answered = put_up(&core, tmp.path(), SESSION, "a.html");
        let closed = put_up(&core, tmp.path(), SESSION, "b.html");
        let waits = put_up(&core, tmp.path(), SESSION, "c.html");
        core.lock().canvases.of_mut(&answered).unwrap().answer = Some("SECRET".into());
        core.canvas_give_with(&answered, |_, _| Place::Tab(1), |_, _| (None, false), |_| true);
        core.canvas_put_away(&closed);
        core.canvas_put_away(&answered);
        assert_eq!((core.canvas_waiting(Agent::Claude, SESSION), core.lock().canvases.of(&answered).unwrap().stand), (1, Stand::Sent));

        let read = |now: u64| Canvases::load(&settings, now);
        let again = read(now_ms());
        let at = |id: &str| again.of(id).map(|record| (record.stand, record.answered(), record.saved.questions.len(), record.saved.session.is_empty())).unwrap();
        assert_eq!(at(&answered), (Stand::Past, true, 0, true));
        assert_eq!(at(&closed), (Stand::Past, false, 0, true));
        assert_eq!(at(&waits), (Stand::Waiting, false, 2, false));

        // Nobody came to the one that waits: it is past too, and all of them go in the end.
        let later = read(now_ms() + KEEP_MS);
        assert_eq!(later.of(&waits).map(|record| (record.stand, record.saved.questions.len())), Some((Stand::Past, 0)));
        assert!(read(now_ms() + PAST_MS).records.is_empty());
        core.canvas_dismiss(&closed);
        assert!(read(now_ms()).of(&closed).is_none());
    }
}
