//! Which verb needs which right, and which must carry the act key's signature. The Mac decides
//! every right; the phone only reads them to grey out what it can't do.

use serde::{Deserialize, Serialize};

/// A phone's level (Settings › Telefon): Bakar, Yanıtlar, Yönetir.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    #[default]
    Watch,
    Answer,
    Manage,
}

impl Level {
    pub fn parse(text: &str) -> Option<Level> {
        match text {
            "watch" => Some(Level::Watch),
            "answer" => Some(Level::Answer),
            "manage" => Some(Level::Manage),
            _ => None,
        }
    }
}

/// A phone's terminal right: Kapalı, İzler, Yazar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Terminal {
    #[default]
    Off,
    Watch,
    Write,
}

impl Terminal {
    pub fn parse(text: &str) -> Option<Terminal> {
        match text {
            "off" => Some(Terminal::Off),
            "watch" => Some(Terminal::Watch),
            "write" => Some(Terminal::Write),
            _ => None,
        }
    }

    /// The right as it stands under `level`: writing needs Yönetir, so a lower level leaves
    /// watching at most.
    pub fn under(self, level: Level) -> Terminal {
        if self == Terminal::Write && level < Level::Manage {
            Terminal::Watch
        } else {
            self
        }
    }
}

/// What a verb needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    Level(Level),
    Terminal(Terminal),
    /// The terminal's write right and an open grant for the tab.
    Grant,
}

#[derive(Clone, Copy, Debug)]
pub struct Verb {
    pub name: &'static str,
    pub need: Need,
    /// Carries the act key's signature.
    pub signed: bool,
}

const fn verb(name: &'static str, need: Need, signed: bool) -> Verb {
    Verb { name, need, signed }
}

use Need::{Grant, Level as L, Terminal as T};

pub const VERBS: &[Verb] = &[
    verb("hello", L(Level::Watch), false),
    verb("ping", L(Level::Watch), false),
    verb("view.sub", L(Level::Watch), false),
    verb("project.get", L(Level::Watch), false),
    verb("output.tail", L(Level::Watch), false),
    verb("output.sub", L(Level::Watch), false),
    verb("output.unsub", L(Level::Watch), false),
    verb("wait.get", L(Level::Watch), false),
    verb("session.last", L(Level::Watch), false),
    verb("board.list", L(Level::Watch), false),
    verb("card.get", L(Level::Watch), false),
    verb("laps.list", L(Level::Watch), false),
    verb("lap.result", L(Level::Watch), false),
    verb("fuel.get", L(Level::Watch), false),
    verb("day.get", L(Level::Watch), false),
    verb("checkpoint.get", L(Level::Watch), false),
    verb("delta.get", L(Level::Watch), false),
    // A canvas an agent put up: what it asks, and its page's bytes a piece at a time.
    verb("canvas.get", L(Level::Watch), false),
    verb("canvas.read", L(Level::Watch), false),
    verb("canvas.close", L(Level::Watch), false),
    verb("push.set", L(Level::Watch), true),
    verb("news.set", L(Level::Watch), true),
    verb("unpair", L(Level::Watch), true),
    verb("wait.answer", L(Level::Answer), true),
    verb("question.answer", L(Level::Answer), true),
    verb("session.reply", L(Level::Answer), true),
    verb("session.seen", L(Level::Answer), true),
    verb("card.done", L(Level::Answer), true),
    verb("canvas.send", L(Level::Answer), true),
    verb("canvas.takeBack", L(Level::Answer), true),
    // Speech the phone recorded, written down by the Mac's whisper and handed back as text: it
    // changes nothing on the Mac (the text goes into the phone's own box, sent only as one of the
    // signed acts above), so it carries no signature, as `output.tail` doesn't. A phone's own
    // switch on the Mac (`voice`) turns it off beneath the level.
    verb("voice.begin", L(Level::Answer), false),
    verb("voice.chunk", L(Level::Answer), false),
    verb("voice.end", L(Level::Answer), false),
    verb("server.start", L(Level::Manage), true),
    verb("server.stop", L(Level::Manage), true),
    verb("server.restart", L(Level::Manage), true),
    verb("command.run", L(Level::Manage), true),
    verb("command.stop", L(Level::Manage), true),
    verb("card.add", L(Level::Manage), true),
    verb("card.give", L(Level::Manage), true),
    verb("run.give", L(Level::Manage), true),
    verb("lap.pause", L(Level::Manage), true),
    verb("lap.resume", L(Level::Manage), true),
    verb("lap.run", L(Level::Manage), true),
    // It starts an ended session again, so it needs what starting anything needs.
    verb("canvas.resume", L(Level::Manage), true),
    verb("quiet.set", L(Level::Manage), true),
    verb("delta.send", L(Level::Manage), true),
    verb("delta.answer", L(Level::Manage), true),
    verb("tabs.list", T(Terminal::Watch), false),
    verb("tab.watch", T(Terminal::Watch), false),
    verb("tab.unwatch", T(Terminal::Watch), false),
    verb("tab.history", T(Terminal::Watch), false),
    verb("chat.open", T(Terminal::Watch), false),
    verb("chat.older", T(Terminal::Watch), false),
    verb("chat.unwatch", T(Terminal::Watch), false),
    verb("tab.write", T(Terminal::Write), true),
    verb("tab.input", Grant, false),
    verb("tab.paste", Grant, false),
    verb("tab.image", Grant, false),
    verb("tab.fit", Grant, false),
    verb("chat.send", Grant, false),
    verb("chat.stop", Grant, false),
    verb("chat.answer", T(Terminal::Write), true),
    verb("tab.new", T(Terminal::Write), true),
    verb("tab.resume", T(Terminal::Write), true),
    verb("tab.close", T(Terminal::Write), true),
    verb("tab.rename", T(Terminal::Write), true),
    verb("tab.pin", T(Terminal::Write), true),
];

/// What the news line (`noise::MODE_NEWS`) may ask, and nothing else: it is no daily connection,
/// so none of `VERBS` but `ping` is open on it, and `notice.recent` is open on no other line.
pub const NEWS_VERBS: &[&str] = &["ping", "notice.recent"];

pub fn find(name: &str) -> Option<&'static Verb> {
    VERBS.iter().find(|verb| verb.name == name)
}

/// Whether a phone at `level` with terminal right `terminal` may call `verb` at all (a grant's
/// verbs still need the grant, which the door checks per tab).
pub fn allowed(verb: &Verb, level: Level, terminal: Terminal) -> bool {
    let terminal = terminal.under(level);
    match verb.need {
        Need::Level(need) => level >= need,
        Need::Terminal(need) => terminal >= need,
        Need::Grant => terminal == Terminal::Write,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rights_follow_the_table() {
        let start = find("server.start").unwrap();
        assert!(start.signed);
        assert!(!allowed(start, Level::Answer, Terminal::Write));
        assert!(allowed(start, Level::Manage, Terminal::Off));
        let input = find("tab.input").unwrap();
        // Writing needs Yönetir: a phone that answers only watches at most.
        assert!(!allowed(input, Level::Answer, Terminal::Write));
        assert!(allowed(input, Level::Manage, Terminal::Write));
        assert!(!allowed(find("tab.watch").unwrap(), Level::Manage, Terminal::Off));
        assert!(allowed(find("tab.watch").unwrap(), Level::Watch, Terminal::Watch));
        // Every act that changes something is signed but the grant's keys, and the voice's
        // takes, which change nothing on the Mac (named one by one: no other verb slips by).
        let voice = ["voice.begin", "voice.chunk", "voice.end"];
        for verb in VERBS {
            if voice.contains(&verb.name) {
                assert!(!allowed(verb, Level::Watch, Terminal::Off), "{} needs Yanıtlar", verb.name);
                continue;
            }
            if matches!(verb.need, Need::Level(Level::Answer | Level::Manage)) || matches!(verb.need, Need::Terminal(Terminal::Write)) {
                assert!(verb.signed, "{} must be signed", verb.name);
            }
        }
        let names: std::collections::HashSet<_> = VERBS.iter().map(|verb| verb.name).collect();
        assert_eq!(names.len(), VERBS.len());
        // The news line's own verb is no daily connection's.
        assert!(find("notice.recent").is_none());
        assert!(find("news.set").unwrap().signed);
    }
}
