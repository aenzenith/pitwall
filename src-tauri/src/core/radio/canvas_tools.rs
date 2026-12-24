//! The canvases' tools (`core/canvas.rs`): a page a session wrote, put up for the user with the
//! decisions it asks for, and the answers of a session that can't be written to. The one call of
//! the radio's that takes a path: the file is only looked at here (that it is an HTML file of a
//! size that opens), and read by the window's frame as it opens, by itself or at the user's click.

use serde_json::Value;

use super::super::canvas::{questions_of, title_of};
use super::tools::{refused, text, Outcome};
use super::*;
use crate::canvas::{allowed, Refusal, PAGE_MAX};

/// The laps' sessions have no user in front of them, and one that can't be told has no way back.
const UNTOLD: &str = "Pitwall can't tell which session this call comes from, or it is one of the laps' own, which no user waits on: no canvas is put up for it.";

/// The file `path` names: absolute, or from the home folder.
fn file_of(path: &str) -> Option<PathBuf> {
    let home = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\").filter(|_| cfg!(windows)));
    let file = match home {
        Some(rest) => dirs::home_dir()?.join(rest),
        None => PathBuf::from(path),
    };
    file.is_absolute().then_some(file)
}

impl Core {
    pub(super) fn radio_canvas_show(&self, agent: Agent, project: &ProjectView, session: Option<&str>, args: &Value) -> Outcome {
        let Some(session) = session.filter(|session| !self.radio_lap_layer(agent, Some(session)) && self.assistant_session().as_deref() != Some(*session)) else {
            return refused(UNTOLD);
        };
        let Some(file) = text(args, "path").and_then(file_of) else {
            return refused("`path` is the page's file, absolute or from ~/.");
        };
        let file = match allowed(&file) {
            Ok(file) => file,
            Err(Refusal::Gone | Refusal::Unguarded) => return refused("There is no such file."),
            Err(Refusal::NotHtml) => return refused("Only an .html or .htm file is shown."),
            Err(Refusal::TooBig) => return refused(format!("The file is too big: {} MB at most.", PAGE_MAX >> 20)),
        };
        let (title, questions) = match title_of(args).and_then(|title| Ok((title, questions_of(args)?))) {
            Ok(asked) => asked,
            Err(wrong) => return refused(wrong),
        };
        match self.canvas_put_up(agent, session, &project.path, file, title.clone(), questions) {
            Err(wrong) => refused(wrong),
            Ok(shown) => {
                let then = if shown.comes {
                    "Their answer comes as your next message: end your turn, and don't wait or poll for it."
                } else {
                    "Pitwall can't write to this session (it runs in none of its tabs, or Pitwall's hook isn't at work in it), so the answer can't be sent to it: call canvas_answers once the user says they answered."
                };
                (Reply::ok(format!("\"{title}\" is up in Pitwall, and the user was told. {then}")), CallResult::CanvasShown { title })
            }
        }
    }

    pub(super) fn radio_canvas_answers(&self, agent: Agent, session: Option<&str>) -> Outcome {
        let Some(session) = session else {
            return refused(UNTOLD);
        };
        let answers = self.canvas_take_answers(agent, session);
        let result = CallResult::CanvasAnswers { count: answers.len() };
        if answers.is_empty() {
            return match self.canvas_waiting(agent, session) {
                0 => (Reply::ok("No canvas of this session waits for an answer."), result),
                _ => (Reply::ok("The user hasn't answered yet. Don't poll: call this again once they say they did."), result),
            };
        }
        (Reply::ok(answers.join("\n\n")), result)
    }
}
