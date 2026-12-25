//! The board over the radio, beyond adding a card and noting on the session's own: what is on
//! it, and changing, moving, deleting and taking cards, each on the caller's project alone.
//!
//! A card the radio added carries its agent (`Card::by`): the radio may change it whole and delete
//! it, until the user changes it in the window. A card the user wrote, or changed, stays theirs:
//! the radio adds a signed note at its end and moves it between "Up next" and "Done", or from
//! review to "Done" (a review closed, only when the user asks for it), nothing more. No tool
//! changes a card with an agent but for the session that holds it, moves one into or out of an
//! agent's column, sends one in review anywhere but "Done", or touches one that waits for its
//! moment (an edit or a move would call that wait off) or is on its way to an agent. A card of
//! another project is answered as one that isn't there.

use std::borrow::Cow;

use serde_json::Value;

use super::super::board::{stand, Card, Column, Stand};
use super::tools::{refused, signed, text, Outcome, CARD_NOTE_MAX, NOTE_MAX, TITLE_MAX};
use super::*;

const NO_CARD_ID: &str = "`card` is the card's id, as board_list gives it.";
const NO_CARD_IDS: &str = "`card` is a card's id, or `cards` a list of them, as board_list gives them.";
const NO_SUCH_CARD: &str = "There is no such card on this project's board. board_list gives its cards with their ids.";
/// The most cards one move takes: a review column closed at once fits many times over, and an
/// answer has an end.
const MOVE_MAX: usize = 100;
const NO_SESSION: &str = "Pitwall can't tell which session this is, so it can't give it a card.";
const LAP_SESSION: &str = "This session is one of Pitwall's laps: it takes no card from the board.";
/// Of "Done", a list names the newest this many, and how many more there are.
const DONE_LISTED: usize = 20;
/// A title in a list is cut to this many characters, a note read whole to this many, and a list to
/// this many bytes: the board is the user's to fill, and an answer has an end (`mcp::LINE_MAX`).
const LIST_TITLE: usize = 200;
const NOTE_READ: usize = 20_000;
const LIST_BYTES: usize = 40_000;

/// `column`'s name as the board shows it (in English, for the agent); a card's agent names its
/// column.
fn column_name(column: Column, agent: Agent) -> Cow<'static, str> {
    match column {
        Column::Queued => "Up next".into(),
        Column::Claude => format!("With {}", agent.name()).into(),
        Column::Review => "To review".into(),
        Column::Done => "Done".into(),
    }
}

/// A time as the card's details give it: the local day and the clock.
fn when(ms: u64) -> String {
    format!("{} {}", crate::clock::day_name(ms), crate::clock::clock(ms as i64))
}

/// `text` cut to `max` characters, saying how many more there were.
fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{} [cut here: {} more characters]", &text[..end], text[end..].chars().count()),
        None => text.to_string(),
    }
}

/// A title of one line, its spaces as one.
fn one_line(title: &str) -> String {
    title.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Lines as a list, each of one line and cut: what a move left as it was, and why.
fn listed(lines: &[String]) -> String {
    lines.iter().map(|line| format!("- {}", cut(&one_line(line), 400))).collect::<Vec<_>>().join("\n")
}

/// Card `id` of the project at `path`: none for an id another project's card has.
fn own<'a>(cards: &'a [Card], path: &str, id: &str) -> Option<&'a Card> {
    cards.iter().find(|card| card.id == id && card.path == path)
}

/// Who added a card.
fn added(card: &Card) -> String {
    card.by.map_or_else(|| "the user".to_string(), |by| format!("{} over the radio", by.name()))
}

/// What a card is besides, in short: whom it was given to, whose session it is, what it waits
/// for.
fn flags(card: &Card, session: Option<&str>) -> Vec<String> {
    let mut flags = Vec::new();
    if card.column == Column::Claude {
        flags.push(format!("given to {}", card.agent().name()));
    }
    if session.is_some_and(|session| card.session.as_deref() == Some(session)) {
        flags.push("yours".to_string());
    }
    if card.clickup.is_some() {
        flags.push("holds a ClickUp task".to_string());
    }
    match card.schedule {
        Some(schedule) if schedule.line => flags.push("waits its turn after a refill".to_string()),
        Some(schedule) if schedule.refill => flags.push(format!("waits for {}'s refill, {}", schedule.start.agent.name(), when(schedule.at))),
        Some(schedule) => flags.push(format!("waits for its moment, {}", when(schedule.at))),
        None => {}
    }
    flags
}

/// Why a card stays as it is whoever asks: it waits for its moment (an edit or a move takes that
/// off it, so the user's wait would be gone), or it is on its way to an agent.
fn kept(card: &Card, giving: bool) -> Option<String> {
    let title = &card.title;
    if card.schedule.is_some_and(|schedule| schedule.line) {
        return Some(format!("\"{title}\" waits its turn to be given after a refill: leave it as it is, or ask the user."));
    }
    if card.schedule.is_some() {
        return Some(format!("\"{title}\" waits for its moment to be given: leave it as it is, or ask the user."));
    }
    if giving {
        return Some(format!("\"{title}\" is being given to an agent right now: leave it as it is."));
    }
    None
}

/// Why `card` doesn't go to `to` ("Up next" or "Done") over the radio, whoever's it is: one with
/// an agent stays there (giving a card and taking it back are the user's), and one in review goes
/// to "Done" alone (sending its work back to be done again is the user's).
fn stays(card: &Card, to: Column) -> Option<String> {
    let title = &card.title;
    match (card.column, to) {
        (Column::Queued | Column::Done, _) | (Column::Review, Column::Done) => None,
        (Column::Review, _) => Some(format!(
            "\"{title}\" is in \"To review\": from there a card goes to \"Done\" alone, and back to \"Up next\" only by the user's hand."
        )),
        (column, _) => Some(format!("\"{title}\" is in \"{}\": giving a card is the user's, so it stays there.", column_name(column, card.agent()))),
    }
}

/// The cards a move names: `card`, then those of `cards` in their order, each once.
fn named_cards(args: &Value) -> Result<Vec<String>, String> {
    let mut ids: Vec<String> = text(args, "card").map(str::to_string).into_iter().collect();
    match args.get("cards") {
        None | Some(Value::Null) => {}
        Some(Value::Array(list)) if list.len() > MOVE_MAX => return Err(format!("A move takes {MOVE_MAX} cards at most at once.")),
        Some(Value::Array(list)) => {
            for item in list {
                let Some(id) = item.as_str().map(str::trim).filter(|id| !id.is_empty()) else {
                    return Err(NO_CARD_IDS.to_string());
                };
                if !ids.iter().any(|known| known == id) {
                    ids.push(id.to_string());
                }
            }
        }
        Some(_) => return Err(NO_CARD_IDS.to_string()),
    }
    if ids.is_empty() {
        return Err(NO_CARD_IDS.to_string());
    }
    if ids.len() > MOVE_MAX {
        return Err(format!("A move takes {MOVE_MAX} cards at most at once."));
    }
    Ok(ids)
}

/// Of the cards in `column` of the project at `path`, where card `id` is (from 1) and how many.
fn place_of(cards: &[Card], path: &str, column: Column, id: &str) -> (usize, usize) {
    let ids: Vec<&str> = cards.iter().filter(|card| card.path == path && card.column == column).map(|card| card.id.as_str()).collect();
    (ids.iter().position(|known| *known == id).map_or(ids.len(), |at| at + 1), ids.len())
}

impl Core {
    /// The project's cards by column in the board's order, each with its id and its flags, or one
    /// card whole: its note as it is stored (its images as their `[Image #n]` marks only), who
    /// added it, when it was made and last moved.
    pub(super) fn radio_board_list(&self, project: &ProjectView, session: Option<&str>, args: &Value) -> Outcome {
        let cards: Vec<Card> = self.board().cards.iter().filter(|card| card.path == project.path).cloned().collect();

        if let Some(id) = text(args, "card") {
            let Some(card) = own(&cards, &project.path, id) else {
                return refused(NO_SUCH_CARD);
            };
            let mut lines = vec![
                format!("card {}: {}", card.id, cut(&card.title, LIST_TITLE)),
                format!("column: {}", column_name(card.column, card.agent())),
                format!("added by: {}", added(card)),
                format!("made: {}", when(card.created_at)),
                format!("last moved: {}", when(card.moved_at)),
            ];
            let flags = flags(card, session);
            if !flags.is_empty() {
                lines.push(format!("also: {}", flags.join(", ")));
            }
            lines.push(if card.note.is_empty() { "note: (none)".to_string() } else { format!("note:\n{}", cut(&card.note, NOTE_READ)) });
            let result = CallResult::Listed { count: 1, title: Some(card.title.clone()) };
            return (Reply::ok(lines.join("\n")), result);
        }

        let mut lines: Vec<String> = Vec::new();
        let mut listed = 0;
        let mut left = 0;
        let mut bytes = 0;
        for column in [Column::Queued, Column::Claude, Column::Review, Column::Done] {
            let mut shown: Vec<&Card> = cards.iter().filter(|card| card.column == column).collect();
            let all = shown.len();
            let head = match column {
                Column::Claude => "With an agent".into(),
                _ => column_name(column, Agent::default()),
            };
            let count = if all == 1 { "1 card".to_string() } else { format!("{all} cards") };
            let head = if column == Column::Done && all > DONE_LISTED {
                shown.sort_by_key(|card| std::cmp::Reverse(card.moved_at));
                shown.truncate(DONE_LISTED);
                format!("{head} · {count}, the newest {DONE_LISTED} first ({} more not listed)", all - DONE_LISTED)
            } else if all == 0 {
                format!("{head} · none")
            } else {
                format!("{head} · {count}")
            };
            bytes += head.len() + 1;
            lines.push(head);

            for card in shown {
                let mut line = format!("- {} · {}", card.id, cut(&one_line(&card.title), LIST_TITLE));
                let by = card.by.map(|by| format!("added by {} over the radio", by.name()));
                let flags: Vec<String> = by.into_iter().chain(flags(card, session)).collect();
                if !flags.is_empty() {
                    line.push_str(&format!(" · {}", flags.join(", ")));
                }
                bytes += line.len() + 1;
                if bytes > LIST_BYTES {
                    left += 1;
                    continue;
                }
                lines.push(line);
                listed += 1;
            }
        }
        if left > 0 {
            lines.push(format!("[left out: {left} more cards; an answer is {} KB at most]", LIST_BYTES / 1000));
        }

        (Reply::ok(lines.join("\n")), CallResult::Listed { count: listed, title: None })
    }

    /// A card's title or note, under the board's lock from the look to the write. A card the radio
    /// added: its title replaced, its note replaced or added to. A card the user wrote: its note
    /// added to, signed as `board_note` signs, nothing else. Never a card with an agent that isn't
    /// the caller's session, nor one that waits or is on its way; the card stays where it is.
    pub(super) fn radio_board_edit(&self, agent: Agent, project: &ProjectView, session: Option<&str>, args: &Value) -> Outcome {
        let Some(id) = text(args, "card") else {
            return refused(NO_CARD_ID);
        };
        let title = text(args, "title").map(one_line);
        let note = text(args, "note");
        let replace = match text(args, "mode") {
            None | Some("append") => false,
            Some("replace") => true,
            Some(_) => return refused("`mode` is append (when left out) or replace."),
        };
        if title.is_none() && note.is_none() {
            return refused("Give the card a new `title`, a `note` to write on it, or both.");
        }
        if title.as_ref().is_some_and(|title| title.chars().count() > TITLE_MAX) {
            return refused(format!("A card's `title` is one short line ({TITLE_MAX} characters at most)."));
        }
        if note.is_some_and(|note| note.chars().count() > NOTE_MAX) {
            return refused(format!("A `note` is {NOTE_MAX} characters at most at once."));
        }

        let now = now_ms();
        let mut board = self.board();
        let Some(card) = own(&board.cards, &project.path, id).cloned() else {
            return refused(NO_SUCH_CARD);
        };
        if card.column == Column::Claude && card.session.as_deref().is_none_or(|held| Some(held) != session) {
            return refused(format!("\"{}\" is with {} in another session: only that session writes on it, with board_note.", card.title, card.agent().name()));
        }
        if let Some(why) = kept(&card, board.is_giving(id)) {
            return refused(why);
        }
        if card.by.is_none() && title.is_some() {
            return refused(format!("\"{}\" is the user's card, one they wrote or changed in Pitwall: only they change its title. You can add a note to it.", card.title));
        }
        if card.by.is_none() && replace {
            return refused(format!("\"{}\" is the user's card, one they wrote or changed in Pitwall: its note is only added to, never replaced. Leave `mode` out to add yours under it.", card.title));
        }

        let noted = match note {
            Some(note) if replace => note.to_string(),
            Some(note) => signed(agent, &card.note, note, now),
            None => card.note.clone(),
        };
        // Counted as the dialog's field counts.
        let over = noted.encode_utf16().count().saturating_sub(CARD_NOTE_MAX);
        if over > 0 {
            return refused(format!("That card's note holds {CARD_NOTE_MAX} characters at most, and this would be {over} too many. Write a shorter note."));
        }
        let renamed = title.is_some();
        let title = title.unwrap_or(card.title);
        board.retext(id, &title, &noted);
        self.board_changed(board);

        let mut done = Vec::new();
        if renamed {
            done.push("its title replaced");
        }
        match note {
            Some(_) if replace => done.push("its note replaced"),
            Some(_) => done.push("your note added under its own"),
            None => {}
        }
        (Reply::ok(format!("Edited the card \"{title}\": {}.", done.join(", "))), CallResult::Edited { title })
    }

    /// Cards to a place in "Up next" or "Done": from either of those two, the user's cards too, for
    /// that is no change to what they wrote, and from review to "Done", which closes the review
    /// (the tool's description has the agent do that only when the user asks for it). Never into
    /// or out of an agent's column, nor from review back to "Up next": giving a card and sending
    /// its work back are the user's. One card (`card`) or several (`cards`, in their order, each
    /// right under the one before) move under one lock of the board and in one write; a card that
    /// isn't there or stays is named with why, and the others move all the same.
    pub(super) fn radio_board_move(&self, project: &ProjectView, args: &Value) -> Outcome {
        let ids = match named_cards(args) {
            Ok(ids) => ids,
            Err(why) => return refused(why),
        };
        let column = match text(args, "column") {
            Some("queued") => Column::Queued,
            Some("done") => Column::Done,
            _ => return refused("`column` is queued (\"Up next\") or done (\"Done\"): a card goes to an agent or to review only by the user's hand."),
        };
        let index = match args.get("index") {
            None | Some(Value::Null) => usize::MAX,
            Some(index) => match index.as_u64() {
                Some(index) => usize::try_from(index).unwrap_or(usize::MAX),
                None => return refused("`index` is a place from 0, the top; left out, the bottom."),
            },
        };

        let now = now_ms();
        let mut board = self.board();
        let mut moved: Vec<Card> = Vec::new();
        let mut left: Vec<String> = Vec::new();
        for id in &ids {
            let Some(card) = own(&board.cards, &project.path, id).cloned() else {
                left.push(if ids.len() == 1 {
                    NO_SUCH_CARD.to_string()
                } else {
                    format!("card {}: there is no such card on this project's board.", cut(id, 40))
                });
                continue;
            };
            if let Some(why) = stays(&card, column).or_else(|| kept(&card, board.is_giving(id))) {
                left.push(why);
                continue;
            }
            // The first where `index` says, each next one right under the one before.
            let at = match moved.last() {
                Some(before) if index != usize::MAX => {
                    let mut others = board.cards.iter().filter(|other| other.path == project.path && other.column == column && other.id != *id);
                    others.position(|other| other.id == before.id).map_or(usize::MAX, |at| at + 1)
                }
                _ => index,
            };
            board.place(id, column, at, now);
            moved.push(card);
        }

        let (Some(first), Some(last)) = (moved.first(), moved.last()) else {
            drop(board);
            let why = if ids.len() == 1 { left.remove(0) } else { format!("No card moved:\n{}", listed(&left)) };
            return refused(why);
        };
        let (place, of) = place_of(&board.cards, &project.path, column, &first.id);
        let (end, _) = place_of(&board.cards, &project.path, column, &last.id);
        self.board_changed(board);

        let to = column_name(column, Agent::default());
        let mut reply = match (moved.len(), column) {
            (1, Column::Queued) => format!("Moved \"{}\" to \"{to}\", place {place} of {of}.", first.title),
            (1, _) => format!("Moved \"{}\" to \"{to}\".", first.title),
            (count, Column::Queued) => format!("Moved {count} cards to \"{to}\", in the order given: places {place} to {end} of {of}."),
            (count, _) => format!("Moved {count} cards to \"{to}\"."),
        };
        if !left.is_empty() {
            reply.push_str(&format!("\nLeft as they were ({}):\n{}", left.len(), listed(&left)));
        }
        let result = match moved.len() {
            1 => CallResult::Moved { title: first.title.clone(), column },
            count => CallResult::MovedCards { count, column },
        };
        (Reply::ok(reply), result)
    }

    /// A card the radio added, from "Up next" or "Done", and its images with it. Never a card the
    /// user wrote, wherever it is.
    pub(super) fn radio_board_delete(&self, project: &ProjectView, args: &Value) -> Outcome {
        let Some(id) = text(args, "card") else {
            return refused(NO_CARD_ID);
        };

        let mut board = self.board();
        let Some(card) = own(&board.cards, &project.path, id).cloned() else {
            return refused(NO_SUCH_CARD);
        };
        if card.by.is_none() {
            return refused("Only the user deletes a card of theirs, one they wrote or changed in Pitwall. Move it to Done with board_move instead.");
        }
        if !matches!(card.column, Column::Queued | Column::Done) {
            let column = column_name(card.column, card.agent());
            return refused(format!("\"{}\" is in \"{column}\": only a card in \"Up next\" or \"Done\" is deleted over the radio.", card.title));
        }
        if let Some(why) = kept(&card, board.is_giving(id)) {
            return refused(why);
        }

        let Some(at) = board.cards.iter().position(|known| known.id == card.id) else {
            return refused(NO_SUCH_CARD);
        };
        let gone = board.cards.remove(at);
        board.remove_images(&gone.id, &gone.images);
        self.board_changed(board);
        (Reply::ok(format!("Deleted the card \"{}\".", card.title)), CallResult::Deleted { title: card.title })
    }

    /// The calling session takes a card of "Up next" for itself (the one named, else the top one
    /// that waits for nothing): it goes to the agent's column tied to that session, and the turn
    /// under way is its work (`Board::take`), so the card goes to review once that turn is over,
    /// the session ends or it calls `board_note`, as a card given from the board does. Never for
    /// a session that can't be told or one of the laps' layer (`radio_lap_layer`), nor while the
    /// session holds a card with it already, nor a card the board's file says waits.
    pub(super) fn radio_board_take(self: &Arc<Self>, agent: Agent, project: &ProjectView, session: Option<&str>, args: &Value) -> Outcome {
        let Some(session) = session else {
            return refused(NO_SESSION);
        };
        if self.radio_lap_layer(agent, Some(session)) {
            return refused(LAP_SESSION);
        }

        // Where the session stands, before the board is locked: it takes the core's own lock.
        let scanned = self.lock().scanned.iter().find(|state| state.id == session).cloned();
        let running = self.running_of(agent);
        let busy = stand(session, scanned.as_ref(), running.as_ref(), false) == Stand::Busy;
        let ran = running.as_ref().is_some_and(|running| running.contains_key(session));
        let start = self.lock().settings.project(&project.path).start_with(agent);

        let now = now_ms();
        let mut board = self.board();
        let held = board.cards.iter().find(|card| card.path == project.path && card.column == Column::Claude && card.session.as_deref() == Some(session));
        if let Some(held) = held {
            return refused(format!("This session holds the card \"{}\" already: finish it with board_note first.", held.title));
        }
        let card = match text(args, "card") {
            Some(id) => {
                let Some(card) = own(&board.cards, &project.path, id) else {
                    return refused(NO_SUCH_CARD);
                };
                if card.column != Column::Queued {
                    let column = column_name(card.column, card.agent());
                    return refused(format!("\"{}\" is in \"{column}\": only a card in \"Up next\" is taken.", card.title));
                }
                if let Some(why) = kept(card, board.is_giving(id)) {
                    return refused(why);
                }
                if card.foreign_agent.is_some() {
                    return refused(format!("\"{}\" was given to an agent this Pitwall doesn't know: only the user gives it, to an agent they pick.", card.title));
                }
                if board.waits_on_file(id) {
                    return refused(format!("\"{}\" still waits for its moment in the board's file, which Pitwall can't write now: leave it as it is, or ask the user.", card.title));
                }
                card
            }
            None => {
                let free = |card: &&Card| card.schedule.is_none() && card.foreign_agent.is_none() && !board.is_giving(&card.id) && !board.waits_on_file(&card.id);
                let top = board.cards.iter().filter(|card| card.path == project.path && card.column == Column::Queued).find(free);
                let Some(card) = top else {
                    return refused("No card in \"Up next\" is free to take: none is there, or each waits for its moment.");
                };
                card
            }
        };
        let (id, title) = (card.id.clone(), card.title.clone());
        let start = (card.agent() != agent).then_some(start);

        board.take(&id, session, start, busy, ran, now);
        self.board_changed(board);
        self.eye_base(&id, &project.path);
        let column = column_name(Column::Claude, agent);
        let reply = format!("You took the card \"{title}\": it is in \"{column}\" now, and goes to \"To review\" when this turn ends. Say what you did with board_note.");
        (Reply::ok(reply), CallResult::Taken { title, agent })
    }
}

/// What opening a ClickUp task came to, in fixed words: never ClickUp's own.
fn create_said(kind: &str, until: Option<u64>) -> String {
    match kind {
        "off" => "ClickUp is off or not connected in Pitwall (Settings › Integrations). Tell the user so; nothing was opened.".into(),
        "token" => "ClickUp turned Pitwall's token down: the user can give a new one in Settings › Integrations › ClickUp. Nothing was opened.".into(),
        "team" => "ClickUp didn't let Pitwall's token into that workspace. Nothing was opened.".into(),
        "limit" => format!("ClickUp asked Pitwall to wait until {}; nothing was opened. Try again then.", until.map(|at| crate::clock::clock(i64::try_from(at).unwrap_or(i64::MAX))).unwrap_or_default()),
        "noList" => "This project is bound to no ClickUp list in Pitwall: the user binds one in Settings › Integrations › ClickUp.".into(),
        "status" => "The project's ClickUp list has no open status to open a task in.".into(),
        _ => "ClickUp didn't answer as it should; nothing was opened. Try again later.".into(),
    }
}

impl Core {
    /// `clickup_create`: a new task in the ClickUp list the project is bound to, from a card of its
    /// board (`card`) or from a new card it adds (`title`, `note`), the card bound to it once
    /// ClickUp made it (`Core::clickup_create`, in the background). Over the radio only a card the
    /// radio added (`Card::by`); Delta (`delta`), whose act the user ticked, any card of the
    /// project. A card bound already, or whose task is being opened or may be there, opens none.
    /// `still`: why it may not be done any more, asked again right before anything is written.
    pub(in crate::core) fn radio_clickup_create(&self, agent: Agent, project: &ProjectView, session: Option<&str>, args: &Value, delta: bool, still: &dyn Fn() -> Option<&'static str>) -> Outcome {
        if self.lock().settings.clickup_of(&project.path).is_none() {
            return refused(create_said("noList", None));
        }
        // The card's note and images go unless told not to, as the window's boxes stand; the user is
        // its assignee only when asked for. A word that isn't true or false is no answer.
        let flag = |key: &str, left_out: bool| match args.get(key) {
            None | Some(Value::Null) => Ok(left_out),
            Some(Value::Bool(on)) => Ok(*on),
            Some(_) => Err(format!("`{key}` is true or false.")),
        };
        let (with_note, with_images, assign) = match (flag("with_note", true), flag("with_images", true), flag("assign", false)) {
            (Ok(note), Ok(images), Ok(assign)) => (note, images, assign),
            (Err(why), _, _) | (_, Err(why), _) | (_, _, Err(why)) => return refused(why),
        };
        let added = text(args, "card").is_none();
        let card: Card = match (text(args, "card").map(str::trim), text(args, "title")) {
            (Some(_), Some(_)) => return refused("Give `card` or `title`, not both."),
            (None, None) => return refused("Name the card with `card` (its id, as board_list gives it), or give a new card's `title`."),
            (Some(id), None) => {
                let board = self.board();
                let Some(card) = own(&board.cards, &project.path, id) else {
                    return refused(NO_SUCH_CARD);
                };
                // As every board tool: a card another session works on, one that waits for its
                // moment or is on its way to an agent stays as it is.
                if card.column == Column::Claude && card.session.as_deref().is_none_or(|held| Some(held) != session) {
                    return refused(format!("\"{}\" is with {} in another session: leave it as it is.", card.title, card.agent().name()));
                }
                if let Some(why) = kept(card, board.is_giving(id)) {
                    return refused(why);
                }
                if !delta && card.by.is_none() {
                    return refused("Over the radio a task is opened only from a card added over it: the user opens one for their own cards on the board.");
                }
                if card.clickup.is_some() {
                    return refused("That card is bound to a ClickUp task already.");
                }
                if card.clickup_opening.as_ref().is_some_and(super::super::board::ClickUpOpening::holds) {
                    return refused("A task is being opened for that card already, or may be there: Pitwall never asks for a second one.");
                }
                card.clone()
            }
            (None, Some(title)) => {
                let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
                let note = text(args, "note").unwrap_or_default();
                if title.is_empty() || title.chars().count() > TITLE_MAX {
                    return refused(format!("A card needs a `title` of one short line ({TITLE_MAX} characters at most)."));
                }
                if note.chars().count() > NOTE_MAX {
                    return refused(format!("A card's `note` is {NOTE_MAX} characters at most."));
                }
                if let Some(why) = still() {
                    return refused(why);
                }
                match self.board_add_by(&project.path, &title, note, &[], Some(agent)) {
                    Ok(card) => {
                        if !delta {
                            self.radio_lap_card(agent, project, session, &card.id);
                        }
                        card
                    }
                    Err(error) => return refused(error),
                }
            }
        };
        if let Some(why) = still() {
            return refused(why);
        }
        let list = self.lock().settings.clickup_of(&project.path).map(|bound| bound.name).unwrap_or_default();
        match self.clickup_create(std::slice::from_ref(&card.id), None, with_note, with_images, assign) {
            Ok(0) => refused("That card can't open a task now: it is bound to one, or one is being opened for it."),
            Ok(_) => (
                Reply::ok(format!("A task is being opened in the ClickUp list \"{list}\" from the card \"{}\" of {}: the card is bound to it once ClickUp made it, and the board shows so.", card.title, project.name)),
                CallResult::Card { title: card.title, id: card.id },
            ),
            // A new card stays on the board: asked again, it is named by its id, never added twice.
            Err(failure) if added => refused(format!("The card \"{}\" was added to the board (id {}), but no task was opened: {} Ask again with `card` once it can be.", card.title, card.id, create_said(failure.kind, failure.until))),
            Err(failure) => refused(create_said(failure.kind, failure.until)),
        }
    }
}
