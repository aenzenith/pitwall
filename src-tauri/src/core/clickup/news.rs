//! "Yeni yorumları haber ver" (Settings › Integrations › ClickUp, off until the user turns it on):
//! every few minutes the comments of the tasks the board's open cards are bound to are asked for,
//! and one written by someone else since the last look is told of, by its writer and the card's
//! title, never its words. The first look at a task tells of nothing, nor is anything told of what
//! came while Pitwall was closed. What is kept is the moment of each task's latest comment, in
//! memory alone.

use super::super::signals::{Signal, SignalKind};
use super::*;

/// How often, in the core's ticks (a second each).
const EVERY: u64 = 5 * 60;
/// The most tasks looked at in one round.
const TASKS_MAX: usize = 30;

impl Core {
    pub fn clickup_set_news(&self, on: bool) {
        self.lock().settings.integrations.clickup.news = on;
        if !on {
            self.clickup.state().heard.clear();
        }
        self.save_settings();
        self.notify();
    }

    pub(in crate::core) fn clickup_news_tick(self: &Arc<Self>, tick: u64) {
        if tick % EVERY != 30 || !self.lock().settings.integrations.clickup.news || !self.clickup.state().stored.connected() {
            return;
        }
        let core = Arc::clone(self);
        thread::spawn(move || core.clickup_news());
    }

    pub(super) fn clickup_news(&self) {
        let listed: HashMap<String, String> = self.snapshot().projects.iter().map(|project| (project.path.clone(), project.name.clone())).collect();
        let followed: Vec<(String, String, String, String)> = {
            let board = self.board();
            board
                .cards
                .iter()
                .filter(|card| card.column != Column::Done && listed.contains_key(&card.path))
                .filter_map(|card| Some((card.id.clone(), card.clickup.as_ref()?.id.clone(), card.title.clone(), card.path.clone())))
                .take(TASKS_MAX)
                .collect()
        };
        for (card, task, title, path) in followed {
            if !self.lock().settings.integrations.clickup.news {
                return;
            }
            let answer = match self.clickup_call(&format!("/task/{task}/comment"), Method::Get) {
                Ok(answer) => answer,
                // Nothing would answer now: the next round asks again.
                Err(Problem::Off | Problem::Token | Problem::Limited(_) | Problem::Network | Problem::Timeout | Problem::Server) => return,
                // This task's own (deleted, or out of the token's reach): the cards after it are
                // still looked at.
                Err(_) => continue,
            };
            let me = self.clickup.state().stored.user.as_ref().map(|user| user.id);
            let latest = answer.get("comments").and_then(Value::as_array).into_iter().flatten().filter_map(|comment| ms_of(comment, "date")).max().unwrap_or(0);
            let before = self.clickup.state().heard.insert(task.clone(), latest);
            let Some(before) = before else {
                continue;
            };
            let newest = answer
                .get("comments")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|comment| ms_of(comment, "date").is_some_and(|at| at > before))
                .filter_map(|comment| words::person_of(comment.get("user")))
                .find(|who| Some(who.id) != me);
            if let Some(who) = newest {
                let signal = Signal { kind: SignalKind::TaskComment, name: listed.get(&path).cloned().unwrap_or_default(), path, detail: Some(title.clone()), agent: Agent::default() };
                self.signal_task(signal, &card, t!("core.signal.taskComment", who = who.name, card = title));
            }
        }
    }

    /// A comment was seen in the task window: it isn't told of any more.
    pub(super) fn clickup_heard_to(&self, task: &str, at: Option<u64>) {
        let mut state = self.clickup.state();
        if let (Some(heard), Some(at)) = (state.heard.get_mut(task), at) {
            *heard = (*heard).max(at);
        }
    }
}
