//! What Delta reads of the mail (`radio/pilot_tools.rs`: `mail_list`, `mail_read`, `mail_card`),
//! while Settings › Asistan has its mail switch on and Posta itself is on: the INBOXes the
//! watchers hold already, of the accounts switched on. Nothing is asked of a server for the list;
//! a body is read only when Delta asks for that one mail, with `BODY.PEEK[]` (`Imap::body`), so it
//! never marks it seen. Nothing is sent, moved or flagged for Delta. A mail is named to Delta by a
//! short id of its own (`short_id`), never its Message-ID, and only a mail of an INBOX held is
//! found by it again.

use sha2::{Digest, Sha256};

use super::read::body_text;
use super::*;

/// The most mails `mail_list` hands over at once.
pub(in crate::core) const LIST_MOST: usize = 50;
/// A body handed to Delta is cut to this many characters.
const TEXT_MOST: usize = 12_000;

/// A mail of an INBOX as Delta reads it: who sent it, its subject, its date, whether it was read,
/// the first 200 characters of its text, the project it is bound to and its kind.
#[derive(Debug, Clone)]
pub(in crate::core) struct PilotMail {
    pub id: String,
    pub account: String,
    pub from: Addr,
    pub subject: String,
    pub date: i64,
    pub seen: bool,
    pub snippet: String,
    pub kind: engine::Kind,
    pub attachments: bool,
    pub project: Option<String>,
}

/// One mail read whole for Delta: its text (an HTML one as text, cut) and its attachments' names.
#[derive(Debug, Clone)]
pub(in crate::core) struct PilotBody {
    pub mail: PilotMail,
    pub text: String,
    pub cut: bool,
    pub attachments: Vec<String>,
}

/// A mail's id for Delta: `m` and 10 hex digits of the SHA-256 of its id as the windows have it
/// (`ItemId::text`). It names no address, Message-ID or folder.
fn short_id(item: &ItemId) -> String {
    let digest = Sha256::digest(item.text().as_bytes());
    let hex: String = digest.iter().take(5).map(|byte| format!("{byte:02x}")).collect();
    format!("m{hex}")
}

impl Core {
    /// Each INBOX held of the accounts switched on (`account`: one, by its name or id, any letter
    /// case), its mails by their ids, while Posta is on.
    fn mail_pilot_inboxes(&self, account: Option<&str>) -> Result<Vec<(MailAccount, ItemId, Header)>, Problem> {
        let mail = self.mail_settings();
        if !mail.on {
            return Err(Problem::Refused);
        }
        let wanted = account.map(|name| name.trim().to_lowercase()).filter(|name| !name.is_empty());
        let accounts: Vec<MailAccount> =
            mail.accounts.into_iter().filter(|known| known.on && wanted.as_ref().is_none_or(|name| known.name.to_lowercase() == *name || known.id.to_lowercase() == *name)).collect();
        if accounts.is_empty() {
            return Err(Problem::NotFound);
        }
        let runs = locked(&self.mail.runs);
        let mut held = Vec::new();
        for account in accounts {
            let Some(page) = runs.get(&account.id).and_then(|run| run.inbox.as_ref()) else {
                continue;
            };
            for header in &page.headers {
                held.push((account.clone(), ItemId::new(&account.id, &page.path, page.validity, header.uid), header.clone()));
            }
        }
        Ok(held)
    }

    /// The newest mails of the INBOXes held (`unread_only`: those not read), `most` at most
    /// (`LIST_MOST`), the newest first, and how many there were in all.
    pub(in crate::core) fn mail_pilot_list(&self, account: Option<&str>, unread_only: bool, most: usize) -> Result<(Vec<PilotMail>, usize), Problem> {
        let mut held = self.mail_pilot_inboxes(account)?;
        held.retain(|(_, _, header)| !unread_only || !header.seen);
        held.sort_by_key(|(_, _, header)| std::cmp::Reverse(header.date));
        let all = held.len();
        held.truncate(most.clamp(1, LIST_MOST));
        let binder = self.mail_binder();
        let mails = held.into_iter().map(|(account, id, header)| self.mail_pilot_of(&account, &id, &header, &binder)).collect();
        Ok((mails, all))
    }

    fn mail_pilot_of(&self, account: &MailAccount, id: &ItemId, header: &Header, binder: &Binder) -> PilotMail {
        let project = match binder.bind(header) {
            Bind::One { path, .. } => Some(super::super::signals::name_of(&self.lock(), &path)),
            _ => None,
        };
        PilotMail {
            id: short_id(id),
            account: account.name.clone(),
            from: header.from.clone(),
            subject: header.subject.clone(),
            date: header.date,
            seen: header.seen,
            snippet: header.snippet.clone(),
            kind: header.kind,
            attachments: header.attachments,
            project,
        }
    }

    /// The mail of an INBOX held that Delta's id `short` names: its id as the windows have it, and
    /// what Delta is told of it.
    pub(in crate::core) fn mail_pilot_find(&self, short: &str) -> Result<(String, PilotMail), Problem> {
        let short = short.trim();
        if short.len() != 11 || !short.starts_with('m') || !short[1..].bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(Problem::NotFound);
        }
        let held = self.mail_pilot_inboxes(None)?;
        let (account, id, header) = held.into_iter().find(|(_, id, _)| short_id(id) == short.to_ascii_lowercase()).ok_or(Problem::NotFound)?;
        let binder = self.mail_binder();
        let mail = self.mail_pilot_of(&account, &id, &header, &binder);
        Ok((id.text(), mail))
    }

    /// The mail `short` names, read whole for Delta: its text, cut, and its attachments' names. Its
    /// body comes from those held, else from the server with `BODY.PEEK[]`: it is never marked
    /// read for it, and never held among those the user opened.
    pub(in crate::core) fn mail_pilot_read(&self, short: &str) -> Result<PilotBody, Problem> {
        let (id, mail) = self.mail_pilot_find(short)?;
        let body = self.mail_body_passing(&id)?;
        let text = body_text(&body);
        let cut = text.chars().count() > TEXT_MOST;
        let text = if cut { text.chars().take(TEXT_MOST).collect() } else { text };
        let attachments = body.attachments.iter().map(|part| part.name.clone()).collect();
        Ok(PilotBody { mail, text, cut, attachments })
    }

    /// The mail `short` names made a card up next in the listed project at `path`, as Posta's "Make
    /// a card" makes it (`mail_card`): none when a card holds that mail already. Its text is read
    /// first, and the card made only while `allowed` still says so.
    pub(in crate::core) fn mail_pilot_card(&self, short: &str, path: &str, with_text: bool, allowed: impl FnOnce() -> bool) -> Result<Option<super::super::Card>, Problem> {
        let (id, _) = self.mail_pilot_find(short)?;
        let text = if with_text { Some(body_text(&*self.mail_body_passing(&id)?)) } else { None };
        if !allowed() {
            return Err(Problem::Refused);
        }
        let item = ItemId::parse(&id).ok_or(Problem::NotFound)?;
        let message = self.mail_header_known(&id).and_then(|header| header.message_id);
        if let Some(message) = &message {
            let board = self.board();
            if board.cards.iter().any(|card| card.mail.as_ref().is_some_and(|bond| bond.account == item.account && bare(&bond.message_id) == bare(message))) {
                return Ok(None);
            }
        }
        self.mail_card_of(&id, path, text).map(Some)
    }

    /// A test's INBOX: `headers` held for `account` as its watcher would hold them.
    #[cfg(test)]
    pub(in crate::core) fn mail_hold_inbox(&self, account: &str, headers: Vec<Header>) {
        let page = Page { path: "INBOX".into(), validity: 7, next: None, exists: None, headers };
        locked(&self.mail.runs).insert(account.to_string(), Run { state: AccountState::Ok, inbox: Some(page), ..Run::default() });
    }

    /// A test's body: held for the mail `short` names, as if it had been opened.
    #[cfg(test)]
    pub(in crate::core) fn mail_hold_body(&self, short: &str, text: &str) {
        let (id, _) = self.mail_pilot_find(short).expect("a mail held");
        let header = self.mail_header_known(&id).expect("its header");
        let body = engine::Body { header, text: Some(text.into()), html: None, attachments: Vec::new(), inline: Vec::new() };
        locked(&self.mail.bodies).push_back((id, Arc::new(body), Pictures::new()));
    }
}
