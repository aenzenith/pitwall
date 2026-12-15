//! What Delta opened, followed until it is done (the user's word, 14 Dec: "bitince haber ver"): a
//! tab Delta opens with `tab_open` goes on a list of its conversation's, in memory only, the most
//! `WATCH_MOST` at once. A thread looks at those tabs as the radio's `tab_list` does while the list
//! holds any, and when a tab's agent is done with its turn, ends, or shows a dialog (a permission,
//! a question), the core tells Delta in a message of its own (`MARK`): the tab's name, its project
//! and where it stands, the line the user reads in their language. The same stand of a tab is told
//! once; several tabs that speak at once go in one message; while Delta is at work the message
//! waits for its turn to end. A tab done or ended leaves the list once told, a tab closed with no
//! word, and the whole list goes with its conversation (cleared, ended, Delta turned off). Nothing
//! of it is written down or logged, and nothing an agent wrote is read for it: Delta reads the
//! answer itself (`tab_result`), as the radio lets it.

use super::*;
use crate::chat::wire::ChatOutgoing;
use crate::core::radio::{chat_agent, TabNow};

/// How many tabs one conversation follows at once.
pub(in crate::core) const WATCH_MOST: usize = 8;
/// How often the tabs followed are looked at.
const EVERY: Duration = Duration::from_millis(1500);
/// How long an agent given its prompt as it started, never seen at work, must be at rest before
/// its turn is taken for over: one shorter than a look or two goes by unseen.
const UNSEEN_DONE: u64 = 6_000;
/// What begins the message Delta is told with (`prompt.md` names it, the bar draws it).
pub(in crate::core) const MARK: &str = "[Pitwall/watch]";

/// Where a tab followed stands, as the bar shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Stand {
    /// Its agent starts, or a rested session wakes.
    Starting,
    Working,
    /// It waits on the user's permission (the tool by its name), or for their answer to a
    /// question.
    Permission,
    Asking,
    /// Its agent is there, at rest: its turn over, or never begun.
    Idle,
    /// Its agent ended.
    Ended,
}

/// A tab followed, as the bar's "Takipte" box shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchView {
    pub tab: u64,
    pub name: String,
    pub project: String,
    pub agent: Agent,
    pub stand: Stand,
    /// The permission's tool, by its name.
    pub tool: Option<String>,
    /// When it began to be followed (ms).
    pub since: u64,
}

/// What Delta's conversation follows, and what waits to be told to it.
#[derive(Debug, Default)]
pub(in crate::core) struct Watch {
    tabs: Vec<Watched>,
    told: Vec<Tell>,
    /// A thread looks at the list (`watch_loop`): one at a time.
    running: bool,
}

impl Watch {
    /// The conversation it was for is over: nothing of it is followed or told.
    pub(in crate::core) fn clear(&mut self) {
        self.tabs.clear();
        self.told.clear();
    }

    pub(in crate::core) fn views(&self) -> Vec<WatchView> {
        self.tabs
            .iter()
            .map(|tab| WatchView { tab: tab.tab, name: tab.name.clone(), project: tab.project.clone(), agent: tab.agent, stand: tab.stand, tool: tab.tool.clone(), since: tab.since })
            .collect()
    }
}

#[derive(Debug, Clone)]
struct Watched {
    tab: u64,
    path: String,
    project: String,
    name: String,
    agent: Agent,
    since: u64,
    stand: Stand,
    tool: Option<String>,
    /// Its agent was seen at work (or at a dialog) since it was last told done: only then is a
    /// rest a turn that ended, and not one never begun.
    worked: bool,
    /// It was given a prompt as it started: its rest is always after a turn (`UNSEEN_DONE`).
    prompted: bool,
    /// Since when it is seen at rest (ms); none while it isn't.
    rests: Option<u64>,
    /// The last stand Delta was told of; none once its agent is at work again.
    told: Option<Stand>,
}

/// One tab's word to Delta.
#[derive(Debug, Clone)]
struct Tell {
    tab: u64,
    name: String,
    project: String,
    agent: Agent,
    stand: Stand,
    tool: Option<String>,
    /// How long it was followed until then (ms).
    took: u64,
}

/// Where `seen` stands.
fn stand_of(seen: &TabNow) -> Stand {
    if seen.starting {
        Stand::Starting
    } else if seen.dialog {
        if seen.asking {
            Stand::Asking
        } else {
            Stand::Permission
        }
    } else if seen.working {
        Stand::Working
    } else if seen.ended {
        Stand::Ended
    } else {
        Stand::Idle
    }
}

/// `ms` in the user's words: seconds under a minute, minutes and seconds under ten, else minutes.
fn took_words(ms: u64) -> String {
    let secs = ms / 1000;
    let (min, sec) = (secs / 60, secs % 60);
    match min {
        0 => t!("assistant.watch.sec", sec = sec),
        1..=9 => t!("assistant.watch.minSec", min = min, sec = sec),
        _ => t!("assistant.watch.min", min = min),
    }
}

/// The user's line of one tab's word, in their language.
fn user_line(tell: &Tell) -> String {
    match (tell.stand, tell.tool.as_deref()) {
        (Stand::Permission, Some(tool)) => t!("assistant.watch.toldPermissionTool", name = tell.name, project = tell.project, tool = tool),
        (Stand::Permission, None) => t!("assistant.watch.toldPermission", name = tell.name, project = tell.project),
        (Stand::Asking, _) => t!("assistant.watch.toldAsking", name = tell.name, project = tell.project),
        (Stand::Ended, _) => t!("assistant.watch.toldEnded", name = tell.name, project = tell.project, took = took_words(tell.took)),
        _ => t!("assistant.watch.toldDone", name = tell.name, project = tell.project, took = took_words(tell.took)),
    }
}

/// The message Delta is told: the user's line first (what the bar shows), then a line of each tab
/// for Delta, and what it is to do.
fn told_text(tells: &[Tell]) -> String {
    let user = match tells {
        [one] => user_line(one),
        many => format!("{} · {}", t!("assistant.watch.toldMany"), many.iter().map(user_line).collect::<Vec<_>>().join("; ")),
    };
    let mut text = format!("{MARK} {user}");
    for tell in tells {
        let secs = tell.took / 1000;
        let stands = match (tell.stand, tell.tool.as_deref()) {
            (Stand::Permission, Some(tool)) => format!("waits for the user's permission for {tool}; the user answers it in that tab"),
            (Stand::Permission, None) => "waits for the user's permission; the user answers it in that tab".to_string(),
            (Stand::Asking, _) => "asks the user a question; the user answers it in that tab".to_string(),
            (Stand::Ended, _) => format!("its agent ended, {secs} s after you opened it"),
            _ => format!("its turn is over, {secs} s after you opened it"),
        };
        text.push_str(&format!("\n- tab {} \"{}\" in {} ({}): {stands}", tell.tab, tell.name, tell.project, tell.agent.name()));
    }
    text.push_str(
        "\nRead the answer of each one whose turn is over with tab_result, and tell the user what it did in two lines at most. \
         A dialog is the user's to answer in its tab: tell them in one line.",
    );
    text
}

impl Core {
    /// Tab `tab` of the project `project` (its name) at `path`, which Delta opened in the
    /// conversation `epoch`, followed from now on: false when it isn't (the conversation is over,
    /// or it follows `WATCH_MOST` tabs already). `prompted`: its agent was given a prompt.
    pub(in crate::core) fn assistant_watch(self: &Arc<Self>, epoch: u64, tab: u64, project: &str, path: &str, prompted: bool) -> bool {
        let Some(view) = self.lock().terminal_list.iter().find(|view| view.id == tab).cloned() else {
            return false;
        };
        let agent = match Agent::of_tab(&view.kind) {
            Some(agent) => agent,
            None if view.kind == super::super::chat::CHAT => chat_agent(&view),
            None => return false,
        };
        let spawn = {
            let mut inner = self.lock();
            if inner.assistant.epoch != epoch || !inner.settings.assistant.on {
                return false;
            }
            let watch = &mut inner.assistant.watch;
            if watch.tabs.iter().any(|known| known.tab == tab) {
                return true;
            }
            if watch.tabs.len() >= WATCH_MOST {
                return false;
            }
            watch.tabs.push(Watched {
                tab,
                path: path.to_string(),
                project: project.to_string(),
                name: view.name,
                agent,
                since: now_ms(),
                stand: Stand::Starting,
                tool: None,
                worked: false,
                prompted,
                rests: None,
                told: None,
            });
            !std::mem::replace(&mut watch.running, true)
        };
        if spawn {
            let core = Arc::clone(self);
            let started = thread::Builder::new().name("pitwall-delta-watch".into()).spawn(move || core.watch_loop());
            if started.is_err() {
                self.lock().assistant.watch.running = false;
            }
        }
        self.notify();
        true
    }

    /// The bar's × on a tab followed: it is followed no more, and nothing of it is told.
    pub fn assistant_unwatch(&self, tab: u64) {
        {
            let mut inner = self.lock();
            let watch = &mut inner.assistant.watch;
            watch.tabs.retain(|known| known.tab != tab);
            watch.told.retain(|told| told.tab != tab);
        }
        self.notify();
    }

    /// Looks at the tabs followed until there are none and nothing waits to be told.
    fn watch_loop(self: Arc<Self>) {
        loop {
            thread::sleep(EVERY);
            if !self.watch_tick() {
                return;
            }
        }
    }

    /// One look: each tab's stand read, what changed told (or held while Delta works). False once
    /// nothing is followed and nothing waits, the thread then let go under the same lock.
    fn watch_tick(self: &Arc<Self>) -> bool {
        let (tabs, epoch) = {
            let inner = self.lock();
            let tabs: Vec<(u64, String)> = inner.assistant.watch.tabs.iter().map(|tab| (tab.tab, tab.path.clone())).collect();
            (tabs, inner.assistant.epoch)
        };
        let mut paths: Vec<&str> = tabs.iter().map(|(_, path)| path.as_str()).collect();
        paths.sort_unstable();
        paths.dedup();
        let mut seen: HashMap<u64, TabNow> = HashMap::new();
        for path in paths {
            let ids: Vec<u64> = tabs.iter().filter(|(_, at)| at == path).map(|(id, _)| *id).collect();
            seen.extend(self.tabs_now(path, &ids).into_iter().map(|now| (now.view.id, now)));
        }

        let now = now_ms();
        let (changed, told, tab) = {
            let mut inner = self.lock();
            // Another conversation since: its own list is looked at in the next round.
            if inner.assistant.epoch != epoch {
                return true;
            }
            let delta = inner.assistant.tab;
            let watch = &mut inner.assistant.watch;
            let mut changed = false;
            let mut kept = Vec::new();
            for mut tab in std::mem::take(&mut watch.tabs) {
                let Some(read) = seen.get(&tab.tab) else {
                    // One that began to be followed after this look is looked at in the next.
                    if !tabs.iter().any(|(id, _)| *id == tab.tab) {
                        kept.push(tab);
                        continue;
                    }
                    // Closed: let go, with no word.
                    changed = true;
                    continue;
                };
                let stand = stand_of(read);
                let tool = read.tool.clone().filter(|_| stand == Stand::Permission);
                if stand != tab.stand || tool != tab.tool || read.view.name != tab.name {
                    changed = true;
                }
                tab.stand = stand;
                tab.tool = tool;
                tab.name = read.view.name.clone();
                tab.rests = (stand == Stand::Idle).then(|| tab.rests.unwrap_or(now));
                // Its turn began and ended between two looks.
                if tab.prompted && tab.rests.is_some_and(|since| now.saturating_sub(since) >= UNSEEN_DONE) {
                    tab.worked = true;
                }
                let tell = match stand {
                    Stand::Working => {
                        tab.worked = true;
                        tab.told = None;
                        None
                    }
                    Stand::Permission | Stand::Asking => {
                        tab.worked = true;
                        (tab.told != Some(stand)).then_some(stand)
                    }
                    Stand::Idle => (tab.worked && tab.told != Some(Stand::Idle)).then_some(Stand::Idle),
                    Stand::Ended => Some(Stand::Ended),
                    Stand::Starting => None,
                };
                if let Some(said) = tell {
                    changed = true;
                    tab.told = Some(said);
                    watch.told.push(Tell { tab: tab.tab, name: tab.name.clone(), project: tab.project.clone(), agent: tab.agent, stand: said, tool: tab.tool.clone(), took: now.saturating_sub(tab.since) });
                    // Done or ended: its word is the last of it.
                    if matches!(said, Stand::Idle | Stand::Ended) {
                        continue;
                    }
                }
                kept.push(tab);
            }
            watch.tabs = kept;
            if watch.tabs.is_empty() && watch.told.is_empty() {
                watch.running = false;
                drop(inner);
                if changed {
                    self.notify();
                }
                return false;
            }
            // With no chat of Delta's there is no one to tell.
            if delta.is_none() {
                watch.told.clear();
            }
            (changed, watch.told.clone(), delta)
        };
        if changed {
            self.notify();
        }
        let (Some(tab), false) = (tab, told.is_empty()) else {
            return true;
        };
        // While Delta works (or a card of its chat waits), the word waits for its turn to end.
        match self.chat_pilot_state(tab) {
            Some(state) if state.busy => return true,
            Some(state) if !state.ended => {}
            // Its chat ended or went: what waits goes with it.
            _ => {
                self.lock().assistant.watch.told.clear();
                return true;
            }
        }
        {
            let mut inner = self.lock();
            if inner.assistant.epoch != epoch || inner.assistant.tab != Some(tab) {
                return true;
            }
            let sent: Vec<u64> = told.iter().map(|tell| tell.tab).collect();
            inner.assistant.watch.told.retain(|tell| !sent.contains(&tell.tab));
        }
        let message = ChatOutgoing { text: told_text(&told), images: Vec::new(), documents: Vec::new(), priority: "next".into(), pasted: false };
        // A word that can't go is dropped: nothing of a tab is logged.
        let _ = self.chat_send(tab, message);
        true
    }
}

