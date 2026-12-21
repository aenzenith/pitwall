//! What Delta's last card did, undone on the user's click (the user's word, 14 Dec: "Geri al"):
//! for `UNDO_FOR` after the card ran, its acts that have a way back are kept in memory, each with
//! what was there before, and the bar offers Undo under the card's answer. A newer card's answer
//! takes its place, and its conversation's end takes it away. Only three kinds of act have a way
//! back (`undoable`); any other, and every act that isn't sure to come back as it was (a message
//! sent, a card given, a server started), has none. The undo is the user's alone, like the card,
//! and what came of it goes to Delta as their next message (`MARK`), as the card's answer does.
//!
//! - `tab_close`: each tab closed with an agent's session in it opens again in a new tab of its
//!   project on that session, as a record puts one back (`Core::reopen_closed`), unless that
//!   session runs elsewhere meanwhile or its agent is off.
//! - `board_add`: the card goes, while it is as it was added: one the user changed in any way (its
//!   words, a task bound to it, its column, it became theirs), gave to an agent or that went to
//!   review stays, and the answer says why.
//! - `board_move`: the cards go back to their columns and places together, each while it is still
//!   where it went, its column in the order it was left in, and not on its way to an agent.

use super::*;
use crate::core::board::{Card, Column};
use crate::core::chat::ChatStood;
use crate::core::radio::CallResult;

/// How long Undo stays under a card's answer.
pub(in crate::core) const UNDO_FOR: u64 = 10 * 60 * 1000;
/// What begins the message Delta is told with (`prompt.md` names it, the bar draws it).
pub(in crate::core) const MARK: &str = "[Pitwall/undo]";

/// Whether an act of `tool` has a way back. Any tool not here has none.
pub(in crate::core) fn undoable(tool: &str) -> bool {
    matches!(tool, "tab_close" | "board_add" | "board_move")
}

/// The undo of the last card answered, waiting for the user.
#[derive(Debug, Clone)]
pub(in crate::core) struct Ledger {
    /// The card it came from, by its id and title.
    pub(in crate::core) card: u64,
    pub(in crate::core) title: String,
    /// Its conversation (`AssistantState::epoch`).
    pub(in crate::core) epoch: u64,
    /// Until when it may be undone (ms).
    pub(in crate::core) until: u64,
    pub(in crate::core) acts: Vec<Undone>,
}

/// One act of the card and its ways back, in the order they are taken.
#[derive(Debug, Clone)]
pub(in crate::core) struct Undone {
    pub(in crate::core) label: String,
    pub(in crate::core) reverses: Vec<Reverse>,
}

/// The way back of one thing an act did.
#[derive(Debug, Clone)]
pub(in crate::core) enum Reverse {
    /// A tab closed: its session opened again in a new tab of its project.
    Reopen { path: String, name: String, renamed: bool, agent: Agent, session: String, chat: bool, account: Option<String>, read_only: bool, stood: Option<ChatStood> },
    /// A card added: deleted, while it is as it was added.
    Unadd { path: String, card: Box<Card> },
    /// Cards moved at once: back where they stood; `left`, the order their columns were left in.
    Unmove { path: String, cards: Vec<Moved>, left: Vec<(Column, Vec<String>)> },
}

/// A card moved: from `from` at `at` to `to`.
#[derive(Debug, Clone)]
pub(in crate::core) struct Moved {
    card: String,
    title: String,
    from: Column,
    at: usize,
    to: Column,
}

/// What an act's way back needs read before it runs.
pub(in crate::core) enum Before {
    None,
    /// `tab_close`: the tabs asked for with an agent's session in them, as they stood.
    Tabs(Vec<(u64, Reverse)>),
    /// `board_move`: the cards asked for, each one's id, title, column and place in it.
    Cards(Vec<(String, String, Column, usize)>),
}

/// The undo as the bar shows it: the card it is for and until when.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoView {
    pub card: u64,
    pub until: u64,
}

/// The ids an act names: a string's (`card`) or a list's (`cards`, `tabs`).
fn named(args: &Value, one: &str, many: &str) -> Vec<Value> {
    let mut named: Vec<Value> = args.get(many).and_then(Value::as_array).cloned().unwrap_or_default();
    named.extend(args.get(one).cloned());
    named
}

/// The place of card `id` among the cards of `path` in `column`.
fn place_of(cards: &[Card], path: &str, column: Column, id: &str) -> Option<usize> {
    cards.iter().filter(|card| card.path == path && card.column == column).position(|card| card.id == id)
}

/// The cards of `path` in `column`, by their ids, in their order.
fn order_of(cards: &[Card], path: &str, column: Column) -> Vec<String> {
    cards.iter().filter(|card| card.path == path && card.column == column).map(|card| card.id.clone()).collect()
}

/// Whether the cards of `left` that are still in `now` stand in the same order there: cards that
/// came or went since change nothing of it.
fn same_order(left: &[String], now: &[String]) -> bool {
    let both = |one: &[String], other: &[String]| one.iter().filter(|id| other.contains(id)).cloned().collect::<Vec<_>>();
    both(left, now) == both(now, left)
}

impl Core {
    /// What the act `tool` of the project at `path` needs read before it runs, for its way back.
    pub(in crate::core) fn undo_before(self: &Arc<Self>, tool: &str, path: &str, args: &Value) -> Before {
        match tool {
            "tab_close" => {
                let ids: Vec<u64> = named(args, "tab", "tabs").iter().filter_map(Value::as_u64).collect();
                let tabs = self
                    .tabs_now(path, &ids)
                    .into_iter()
                    .filter_map(|now| {
                        let (agent, session) = now.session?;
                        let view = now.view;
                        // A chat's as it stands now, as a record has it (`chat_records`).
                        let read_only = agent.module().writes_nothing(self, view.id, &session);
                        let reverse = Reverse::Reopen {
                            path: path.to_string(),
                            name: view.name,
                            renamed: view.renamed,
                            agent,
                            session,
                            chat: view.kind == super::super::chat::CHAT,
                            account: view.account,
                            read_only,
                            stood: self.chat_stood(view.id),
                        };
                        Some((view.id, reverse))
                    })
                    .collect();
                Before::Tabs(tabs)
            }
            "board_move" => {
                let ids: Vec<String> = named(args, "card", "cards").iter().filter_map(Value::as_str).map(str::to_string).collect();
                let board = self.board();
                let cards = ids
                    .iter()
                    .filter_map(|id| {
                        let card = board.cards.iter().find(|card| card.id == *id && card.path == path)?;
                        Some((card.id.clone(), card.title.clone(), card.column, place_of(&board.cards, path, card.column, id)?))
                    })
                    .collect();
                Before::Cards(cards)
            }
            _ => Before::None,
        }
    }

    /// The ways back of what the act `tool` of the project at `path` did, from what it found
    /// before (`before`) and what came of it (`result`).
    pub(in crate::core) fn undo_after(&self, tool: &str, path: &str, before: Before, result: &CallResult) -> Vec<Reverse> {
        match (tool, before, result) {
            ("tab_close", Before::Tabs(tabs), _) => {
                let open: HashSet<u64> = self.lock().terminal_list.iter().map(|view| view.id).collect();
                tabs.into_iter().filter(|(id, _)| !open.contains(id)).map(|(_, reverse)| reverse).collect()
            }
            ("board_add", _, CallResult::Card { id, .. }) => {
                let board = self.board();
                // Changed by the user already: theirs (`Card::by`, `board_edit`), or no longer as a
                // card is added.
                let fresh = |card: &&Card| card.by.is_some() && card.column == Column::Queued && card.schedule.is_none() && card.clickup.is_none() && card.start.is_none();
                board.cards.iter().filter(|card| card.id == *id).filter(fresh).map(|card| Reverse::Unadd { path: path.to_string(), card: Box::new(card.clone()) }).collect()
            }
            ("board_move", Before::Cards(cards), _) => {
                let board = self.board();
                let moved: Vec<Moved> = cards
                    .into_iter()
                    .filter_map(|(id, title, from, at)| {
                        let now = board.cards.iter().find(|card| card.id == id)?;
                        let there = place_of(&board.cards, path, now.column, &id)?;
                        (now.column != from || there != at).then_some(Moved { card: id, title, from, at, to: now.column })
                    })
                    .collect();
                if moved.is_empty() {
                    return Vec::new();
                }
                let mut left: Vec<(Column, Vec<String>)> = Vec::new();
                for card in &moved {
                    if !left.iter().any(|(column, _)| *column == card.to) {
                        left.push((card.to, order_of(&board.cards, path, card.to)));
                    }
                }
                vec![Reverse::Unmove { path: path.to_string(), cards: moved, left }]
            }
            _ => Vec::new(),
        }
    }

    /// The ways back of `ledger`, taken from its last act to its first, while its conversation
    /// lasts and Delta is on; what came of them, as Delta's next message says it. None when the
    /// conversation ended meanwhile: there is no one to tell, and nothing is done.
    pub(in crate::core) fn undo_run(self: &Arc<Self>, ledger: &Ledger) -> Option<String> {
        let lasts = |inner: &Inner| inner.assistant.epoch == ledger.epoch && inner.settings.assistant.on;
        if !lasts(&self.lock()) {
            return None;
        }
        let listed: HashSet<String> = self.snapshot().projects.into_iter().map(|project| project.path).collect();
        let mut lines = Vec::new();
        let (mut done, mut all) = (0, 0);
        for act in ledger.acts.iter().rev() {
            for reverse in &act.reverses {
                let path = match reverse {
                    Reverse::Reopen { path, .. } | Reverse::Unadd { path, .. } | Reverse::Unmove { path, .. } => path,
                };
                let came = if listed.contains(path) { self.undo_one(reverse) } else { vec![Err("its project is no longer listed in Pitwall".to_string())] };
                for came in came {
                    all += 1;
                    match came {
                        Ok(what) => {
                            done += 1;
                            lines.push(format!("- undone {}: {what}", act.label));
                        }
                        Err(why) => lines.push(format!("- not undone {}: {why}", act.label)),
                    }
                }
            }
        }
        Some(format!("{MARK} The user undid the card \"{}\" ({done} of {all} undone):\n{}", ledger.title, lines.join("\n")))
    }

    /// One way back taken: what was done, or why it wasn't, of each card it is for.
    fn undo_one(self: &Arc<Self>, reverse: &Reverse) -> Vec<Result<String, String>> {
        match reverse {
            Reverse::Reopen { path, name, renamed, agent, session, chat, account, read_only, stood } => {
                if !self.agent_on(*agent) {
                    return vec![Err(format!("{} is off in Pitwall", agent.name()))];
                }
                let given = renamed.then(|| name.clone());
                vec![match self.reopen_closed(path, *agent, session, *chat, given, account.clone(), *read_only, stood.clone()) {
                    Some(_) => Ok(format!("the session of \"{name}\" opened again in a new tab")),
                    None => Err(format!("the session of \"{name}\" didn't open again: it runs elsewhere now, or couldn't be opened")),
                }]
            }
            Reverse::Unadd { path, card } => vec![self.undo_add(path, card)],
            Reverse::Unmove { path, cards, left } => self.undo_moves(path, cards, left),
        }
    }

    /// The card added deleted, while it is as it was (`added`).
    fn undo_add(&self, path: &str, added: &Card) -> Result<String, String> {
        let title = &added.title;
        let mut board = self.board();
        let Some(at) = board.cards.iter().position(|known| known.id == added.id && known.path == *path) else {
            return Err(format!("the card \"{title}\" is gone already"));
        };
        let now = &board.cards[at];
        if !matches!(now.column, Column::Queued | Column::Done) || board.is_giving(&added.id) || now.schedule.is_some() {
            return Err(format!("the card \"{title}\" was given to an agent or set to wait since, so it stays"));
        }
        if now != added {
            return Err(format!("the user changed the card \"{}\" since, so it stays", now.title));
        }
        let gone = board.cards.remove(at);
        board.remove_images(&gone.id, &gone.images);
        self.board_changed(board);
        Ok(format!("the card \"{title}\" was deleted"))
    }

    /// The cards moved put back together, each that is still where it went.
    fn undo_moves(&self, path: &str, cards: &[Moved], left: &[(Column, Vec<String>)]) -> Vec<Result<String, String>> {
        let mut board = self.board();
        let kept: Vec<Column> = left.iter().filter(|(column, order)| same_order(order, &order_of(&board.cards, path, *column))).map(|(column, _)| *column).collect();
        let mut back = Vec::new();
        let came = cards
            .iter()
            .map(|moved| {
                let title = &moved.title;
                let Some(now) = board.cards.iter().find(|known| known.id == moved.card && known.path == *path) else {
                    return Err(format!("the card \"{title}\" is gone"));
                };
                if now.column != moved.to || !kept.contains(&moved.to) || board.is_giving(&moved.card) || now.schedule.is_some() {
                    return Err(format!("the card \"{title}\" was moved again since, so it stays where it is"));
                }
                back.push((moved.card.clone(), moved.from, moved.at));
                Ok(format!("the card \"{title}\" went back where it was"))
            })
            .collect();
        if !back.is_empty() {
            board.place_back(&back, now_ms());
            self.board_changed(board);
        }
        came
    }

    /// The bar's Undo under the answer of Delta's card `card`: its ways back taken, while it is
    /// the last card's and within `UNDO_FOR`, and what came of them told to Delta.
    pub fn assistant_undo(self: &Arc<Self>, card: u64) -> Result<(), String> {
        let (ledger, tab) = {
            let mut inner = self.lock();
            let fresh = inner.assistant.undo.as_ref().is_some_and(|ledger| ledger.card == card && now_ms() < ledger.until && ledger.epoch == inner.assistant.epoch);
            if !fresh {
                return Err(t!("assistant.undo.gone"));
            }
            (inner.assistant.undo.take(), inner.assistant.tab)
        };
        self.notify();
        let (Some(mut ledger), Some(tab)) = (ledger, tab) else {
            return Ok(());
        };
        let Some((tab, epoch)) = self.assistant_answer_to(tab, ledger.epoch)? else {
            return Ok(());
        };
        ledger.epoch = epoch;
        let Some(text) = self.undo_run(&ledger) else {
            return Ok(());
        };
        self.assistant_tell(tab, epoch, text)
    }
}
