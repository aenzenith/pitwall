//! What the Posta page asks for: the folders, a list, a message opened, its pictures and
//! attachments, the flags and moves, the drafts, the bindings and a card made of a mail. All of it
//! read as asked and held in memory only.

use super::super::board::CardMail;
use super::*;
use crate::mail::imap::Flag;

/// The Git authors a project is read for again after this long.
pub(super) const AUTHORS_FOR: Duration = Duration::from_secs(30 * 60);
/// The commits whose authors are read, newest first.
const AUTHORS_COMMITS: &str = "2000";
/// A card's note takes this much of a mail's text at most.
const NOTE_MOST: usize = 20_000;
/// All the files picked for messages, held at once.
pub(super) const PICKED_MOST: usize = 25 * 1024 * 1024;
/// A draft opened again carries this many of its References at most, the latest.
const THREAD_MOST: usize = 50;
/// Parts a forward's file's token: the forwarded mail's id, its place and how many there are.
const FORWARD_MARK: char = '\u{1f}';

fn forward_key(id: &str, at: usize, count: usize) -> String {
    format!("{id}{FORWARD_MARK}{at}{FORWARD_MARK}{count}")
}

/// The mail a held file was taken from for its forward; none for one the user picked.
pub(super) fn forward_of(token: &str) -> Option<&str> {
    token.split_once(FORWARD_MARK).map(|(id, _)| id)
}
/// Pictures fetched for one message at most.
pub(super) const IMAGES_MOST: usize = 30;

/// Where a list comes from (`docs/MAIL.md` §5).
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MailScope {
    Inbox,
    Sent,
    Drafts,
    Archive,
    /// The flagged mail: each account's flagged folder (Gmail's Starred), else its INBOX searched.
    Flagged,
    Folder { account: String, path: String },
    Project { path: String },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MailItem {
    pub id: String,
    pub account: String,
    pub folder: String,
    pub from: Addr,
    pub to: Vec<Addr>,
    pub cc: Vec<Addr>,
    pub subject: String,
    pub snippet: String,
    pub date: i64,
    pub seen: bool,
    pub flagged: bool,
    pub answered: bool,
    pub draft: bool,
    pub attachments: bool,
    pub bulk: bool,
    pub kind: engine::Kind,
    /// How its list is left (`post`, `mail`, `web`): the way alone, never the address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unsubscribe: Option<&'static str>,
    /// Its list was left in this run.
    pub unsubscribed: bool,
    pub to_you: bool,
    pub thread: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bind: Option<Why>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clash: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MailList {
    pub items: Vec<MailItem>,
    pub partial: Vec<Problem>,
    pub more: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggest {
    pub path: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MailBody {
    pub item: MailItem,
    pub reply_to: Vec<Addr>,
    /// The thread a reply to it carries (`outbox::threading`), given to the reply as it opens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_reply_to: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub attachments: Vec<engine::Part>,
    pub conversation: Vec<MailItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggest: Option<Suggest>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
}

/// Messages of one account and folder: (account, folder, the folder's UIDVALIDITY as their ids
/// name it) and their ids.
type Group = ((String, String, u32), Vec<ItemId>);

/// Of the pictures asked for, those the message's HTML names (`images::remote_urls`), each once
/// and `IMAGES_MOST` at most: nothing else is ever fetched for it.
pub(super) fn named_only(asked: &[String], named: &[String]) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for url in asked {
        if kept.len() == IMAGES_MOST {
            break;
        }
        if named.iter().any(|known| known == url) && !kept.contains(url) {
            kept.push(url.clone());
        }
    }
    kept
}

/// A file's type, told from its name alone.
pub(in crate::core) fn mime_of(name: &str) -> &'static str {
    let extension = name.rsplit_once('.').map(|(_, extension)| extension.to_ascii_lowercase()).unwrap_or_default();
    match extension.as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "txt" | "log" => "text/plain",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "json" => "application/json",
        "zip" => "application/zip",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "application/octet-stream",
    }
}

/// An HTML body as plain text, for an agent or a card when the mail has no text part: tags out,
/// blocks as lines, the commonest entities read.
pub(super) fn html_text(html: &str) -> String {
    let mut text = String::with_capacity(html.len() / 2);
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        text.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('>') else {
            rest = "";
            break;
        };
        let tag = rest[open + 1..open + close].trim_start_matches('/').to_ascii_lowercase();
        let name: String = tag.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        // What a style or a script holds is no text.
        if matches!(name.as_str(), "style" | "script" | "head") && !rest[open + 1..].starts_with('/') {
            let end = format!("</{name}");
            rest = match rest[open..].to_ascii_lowercase().find(&end) {
                Some(at) => &rest[open + at..],
                None => "",
            };
            continue;
        }
        if matches!(name.as_str(), "br" | "p" | "div" | "tr" | "li" | "h1" | "h2" | "h3" | "h4" | "blockquote") {
            text.push('\n');
        }
        rest = &rest[open + close + 1..];
    }
    text.push_str(rest);
    let text = text.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&");
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    let mut kept: Vec<&str> = Vec::new();
    for line in lines {
        if line.trim().is_empty() && kept.last().is_none_or(|last| last.trim().is_empty()) {
            continue;
        }
        kept.push(line);
    }
    kept.join("\n").trim().to_string()
}

/// `text` cut to `most` characters.
fn cut(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

/// What building the windows' items needs, gathered once.
struct Context {
    addresses: HashMap<String, String>,
    binder: Binder,
    unsubscribed: HashSet<String>,
}

impl Context {
    fn item(&self, account: &str, folder: &str, validity: u32, header: &Header, threads: &HashMap<String, usize>) -> MailItem {
        let address = self.addresses.get(account).map(String::as_str).unwrap_or_default();
        let (project, bind, clash) = match self.binder.bind(header) {
            Bind::One { path, why } => (Some(path), Some(why), None),
            Bind::Clash(paths) => (None, None, Some(paths)),
            Bind::None => (None, None, None),
        };
        MailItem {
            id: ItemId::new(account, folder, validity, header.uid).text(),
            account: account.to_string(),
            folder: folder.to_string(),
            from: header.from.clone(),
            to: header.to.clone(),
            cc: header.cc.clone(),
            subject: header.subject.clone(),
            snippet: header.snippet.clone(),
            date: header.date,
            seen: header.seen,
            flagged: header.flagged,
            answered: header.answered,
            draft: header.draft,
            attachments: header.attachments,
            bulk: header.bulk,
            kind: header.kind,
            unsubscribe: header.unsubscribe.as_ref().map(engine::unsubscribe::Way::name),
            unsubscribed: header.unsubscribe.is_some() && Core::mail_is_unsubscribed(header, &self.unsubscribed),
            to_you: to_you(header, address),
            thread: thread_root(header).and_then(|root| threads.get(&root).copied()).unwrap_or(1).max(1),
            project,
            bind,
            clash,
        }
    }
}

impl Core {
    fn mail_context(&self) -> Context {
        let mail = self.mail_settings();
        Context {
            addresses: mail.accounts.iter().map(|account| (account.id.clone(), account.address.clone())).collect(),
            binder: self.mail_binder(),
            unsubscribed: self.mail_unsubscribed(),
        }
    }

    /// Every header held: each account's INBOX page, then what other lists read.
    pub(super) fn mail_known(&self) -> Vec<(ItemId, Header)> {
        let mut known: Vec<(ItemId, Header)> = Vec::new();
        for (account, run) in locked(&self.mail.runs).iter() {
            if let Some(page) = &run.inbox {
                known.extend(page.headers.iter().map(|header| (ItemId::new(account, &page.path, page.validity, header.uid), header.clone())));
            }
            known.extend(super::older::known_of(account, run));
        }
        let mut seen: HashSet<String> = known.iter().map(|(id, _)| id.text()).collect();
        for (id, header) in locked(&self.mail.extra).iter() {
            if let Some(parsed) = ItemId::parse(id) {
                if seen.insert(parsed.text()) {
                    known.push((parsed, header.clone()));
                }
            }
        }
        known
    }

    /// How many of the held messages each conversation has.
    fn mail_threads(known: &[(ItemId, Header)]) -> HashMap<String, usize> {
        let mut threads: HashMap<String, usize> = HashMap::new();
        for (_, header) in known {
            if let Some(root) = thread_root(header) {
                *threads.entry(root).or_default() += 1;
            }
        }
        threads
    }

    /// A header held in memory, by its message's id.
    pub(super) fn mail_header_known(&self, id: &str) -> Option<Header> {
        let id = ItemId::parse(id)?;
        let same = |held: &ItemId| held.account == id.account && held.folder == id.folder && held.uid == id.uid && (id.validity == 0 || held.validity == 0 || held.validity == id.validity);
        self.mail_known().into_iter().find(|(held, _)| same(held)).map(|(_, header)| header)
    }

    /// A header, held or read from the server.
    pub(super) fn mail_header(&self, id: &str) -> Result<Header, Problem> {
        if let Some(header) = self.mail_header_known(id) {
            return Ok(header);
        }
        let item = ItemId::parse(id).ok_or(Problem::NotFound)?;
        let header = self.mail_work(&item.account, |imap| imap.headers(&item.folder, item.validity, &[item.uid]))?.into_iter().next().ok_or(Problem::NotFound)?;
        self.mail_keep_extra(&item.text(), header.clone());
        Ok(header)
    }

    pub(super) fn mail_keep_extra(&self, id: &str, header: Header) {
        let mut extra = locked(&self.mail.extra);
        extra.retain(|(held, _)| held != id);
        extra.push_back((id.to_string(), header));
        while extra.len() > EXTRA {
            extra.pop_front();
        }
    }

    /// A held header's flags changed here (`mail_mark`, a reply sent).
    pub(super) fn mail_flag_known(&self, id: &str, change: impl Fn(&mut Header)) {
        let Some(item) = ItemId::parse(id) else {
            return;
        };
        if let Some(run) = locked(&self.mail.runs).get_mut(&item.account) {
            if let Some(page) = run.inbox.as_mut().filter(|page| page.path == item.folder) {
                page.headers.iter_mut().filter(|header| header.uid == item.uid).for_each(&change);
            }
        }
        self.mail_flag_older(&item, &change);
        for (held, header) in locked(&self.mail.extra).iter_mut() {
            if ItemId::parse(held).is_some_and(|held| held.account == item.account && held.folder == item.folder && held.uid == item.uid) {
                change(header);
            }
        }
    }

    /// Held messages gone from their folder (moved, deleted).
    pub(super) fn mail_drop_known(&self, ids: &[ItemId]) {
        let gone = |account: &str, folder: &str, uid: u32| ids.iter().any(|id| id.account == account && id.folder == folder && id.uid == uid);
        for (account, run) in locked(&self.mail.runs).iter_mut() {
            super::older::note_gone(run, ids.iter().filter(|id| id.account == *account));
            if let Some(page) = run.inbox.as_mut() {
                let path = page.path.clone();
                page.headers.retain(|header| !gone(account, &path, header.uid));
            }
            super::older::drop_gone(account, run, &gone);
        }
        locked(&self.mail.extra).retain(|(held, _)| ItemId::parse(held).is_none_or(|held| !gone(&held.account, &held.folder, held.uid)));
        locked(&self.mail.bodies).retain(|(held, ..)| ItemId::parse(held).is_none_or(|held| !gone(&held.account, &held.folder, held.uid)));
    }

    /* ---------- folders and lists ---------- */

    pub fn mail_folders(&self) -> Vec<MailFolderView> {
        let mail = self.mail_settings();
        if !mail.on {
            return Vec::new();
        }
        let runs = locked(&self.mail.runs);
        let mut folders = Vec::new();
        for account in mail.accounts.iter().filter(|account| account.on) {
            let Some(run) = runs.get(&account.id) else {
                continue;
            };
            folders.extend(run.folders.iter().map(|folder| MailFolderView {
                account: account.id.clone(),
                path: folder.path.clone(),
                name: folder.name.clone(),
                role: folder.role,
                depth: folder.depth,
                unread: run.counts.get(&folder.path).copied(),
                selectable: folder.selectable,
            }));
        }
        folders
    }

    /// A list: the INBOXes held (or searched on the servers, `query`), a role's folder of each
    /// account, a folder, a project's mail. An account that couldn't be read is named in `partial`.
    pub fn mail_list(&self, scope: MailScope, query: Option<&str>) -> Result<MailList, Problem> {
        let mail = self.mail_settings();
        if !mail.on {
            return Err(Problem::Refused);
        }
        let query = query.map(str::trim).filter(|query| !query.is_empty());
        let accounts: Vec<&MailAccount> = mail.accounts.iter().filter(|account| account.on).collect();
        let mut partial: Vec<Problem> = Vec::new();
        let mut read: Vec<(ItemId, Header)> = Vec::new();
        // Whether a folder of the list has messages below those read: its end asks for them.
        let mut more = false;

        let inbox_of = |id: &str| locked(&self.mail.runs).get(id).map(|run| (run.inbox_path(), run.inbox.clone()));
        let role_of = |id: &str, role: Role| {
            let runs = locked(&self.mail.runs);
            let run = runs.get(id)?;
            let folder = if role == Role::Archive { run.archive() } else { run.folder(role) };
            folder.map(|folder| folder.path.clone())
        };

        match &scope {
            MailScope::Inbox | MailScope::Project { .. } => {
                for account in &accounts {
                    let Some((path, page)) = inbox_of(&account.id) else {
                        continue;
                    };
                    match query {
                        Some(query) => match self.mail_search(&account.id, &path, query) {
                            Ok(found) => read.extend(found),
                            Err(problem) => partial.push(problem),
                        },
                        None => {
                            if let Some(page) = page {
                                let (headers, goes_on) = self.mail_with_older(&account.id, &page.path, page.validity, (page.exists, page.next), page.headers);
                                more |= goes_on;
                                read.extend(headers.into_iter().map(|header| (ItemId::new(&account.id, &page.path, page.validity, header.uid), header)));
                            }
                        }
                    }
                }
            }
            MailScope::Sent | MailScope::Drafts | MailScope::Archive => {
                let role = match scope {
                    MailScope::Sent => Role::Sent,
                    MailScope::Drafts => Role::Drafts,
                    _ => Role::Archive,
                };
                for account in &accounts {
                    let Some(path) = role_of(&account.id, role) else {
                        continue;
                    };
                    match self.mail_read_folder(&account.id, &path, query) {
                        Ok((found, goes_on)) => {
                            more |= goes_on;
                            read.extend(found);
                        }
                        Err(problem) => partial.push(problem),
                    }
                }
            }
            MailScope::Flagged => {
                for account in &accounts {
                    let found = match role_of(&account.id, Role::Flagged) {
                        Some(path) => self.mail_read_folder(&account.id, &path, query),
                        None => self.mail_flagged_inbox(&account.id, query).map(|found| (found, false)),
                    };
                    match found {
                        Ok((found, goes_on)) => {
                            more |= goes_on;
                            read.extend(found);
                        }
                        Err(problem) => partial.push(problem),
                    }
                }
            }
            MailScope::Folder { account, path } => {
                if !accounts.iter().any(|known| known.id == *account) {
                    return Err(Problem::NotFound);
                }
                let held = inbox_of(account).and_then(|(inbox, page)| page.filter(|_| inbox == *path && query.is_none()));
                let (found, goes_on) = match held {
                    Some(page) => {
                        let (headers, goes_on) = self.mail_with_older(account, &page.path, page.validity, (page.exists, page.next), page.headers);
                        (headers.into_iter().map(|header| (ItemId::new(account, &page.path, page.validity, header.uid), header)).collect(), goes_on)
                    }
                    None => self.mail_read_folder(account, path, query)?,
                };
                more |= goes_on;
                read.extend(found);
            }
        }

        let context = self.mail_context();
        let known = self.mail_known();
        let threads = Self::mail_threads(&known);
        let mut items: Vec<MailItem> = read.iter().map(|(id, header)| context.item(&id.account, &id.folder, id.validity, header, &threads)).collect();
        if let MailScope::Project { path } = &scope {
            items.retain(|item| item.project.as_deref().is_some_and(|bound| same_path(bound, path)));
        }
        items.sort_by_key(|item| std::cmp::Reverse(item.date));
        Ok(MailList { items, partial, more: more && query.is_none() })
    }

    /// The list's next page: each of its folders that goes on has the 200 messages below those
    /// held read (`older`), then the list is made again. A search's list has none.
    pub fn mail_list_more(&self, scope: MailScope) -> Result<MailList, Problem> {
        let mail = self.mail_settings();
        if !mail.on {
            return Err(Problem::Refused);
        }
        let folders: Vec<(String, String)> = {
            let runs = locked(&self.mail.runs);
            let on = |id: &str| mail.accounts.iter().any(|account| account.on && account.id == id);
            runs.iter()
                .filter(|(id, _)| on(id))
                .filter_map(|(id, run)| {
                    let path = match &scope {
                        MailScope::Inbox | MailScope::Project { .. } => Some(run.inbox_path()),
                        MailScope::Sent => run.folder(Role::Sent).map(|folder| folder.path.clone()),
                        MailScope::Drafts => run.folder(Role::Drafts).map(|folder| folder.path.clone()),
                        MailScope::Archive => run.archive().map(|folder| folder.path.clone()),
                        MailScope::Flagged => run.folder(Role::Flagged).map(|folder| folder.path.clone()),
                        MailScope::Folder { account, path } => (account == id).then(|| path.clone()),
                    };
                    path.map(|path| (id.clone(), path))
                })
                .collect()
        };
        let mut failed = None;
        for (account, path) in &folders {
            if let Err(problem) = self.mail_read_older(account, path) {
                failed.get_or_insert(problem);
            }
        }
        let list = self.mail_list(scope, None)?;
        match failed {
            // Nothing new came of it: the end says why.
            Some(problem) if list.more => Err(problem),
            _ => Ok(list),
        }
    }

    /// A folder's newest messages, or those a search finds there; held for what is opened next.
    /// With no search, what was read below the page (`older`) joins it, and whether the list goes
    /// on comes with it.
    fn mail_read_folder(&self, account: &str, path: &str, query: Option<&str>) -> Result<(Vec<(ItemId, Header)>, bool), Problem> {
        if let Some(query) = query {
            return Ok((self.mail_search(account, path, query)?, false));
        }
        let page = self.mail_work(account, |imap| imap.page(path, PAGE))?;
        for header in &page.headers {
            self.mail_keep_extra(&ItemId::new(account, path, page.uid_validity, header.uid).text(), header.clone());
        }
        let (headers, more) = self.mail_with_older(account, path, page.uid_validity, (Some(page.exists), page.uid_next), page.headers);
        let found: Vec<(ItemId, Header)> = headers.into_iter().map(|header| (ItemId::new(account, path, page.uid_validity, header.uid), header)).collect();
        Ok((found, more))
    }

    fn mail_search(&self, account: &str, path: &str, query: &str) -> Result<Vec<(ItemId, Header)>, Problem> {
        // The ids found carry the UIDVALIDITY the search's SELECT named.
        let (validity, headers) = self.mail_work(account, |imap| {
            let (validity, uids) = imap.search(path, query)?;
            if uids.is_empty() {
                return Ok((validity, Vec::new()));
            }
            Ok((validity, imap.headers(path, validity, &uids)?))
        })?;
        let found: Vec<(ItemId, Header)> = headers.into_iter().map(|header| (ItemId::new(account, path, validity, header.uid), header)).collect();
        for (id, header) in &found {
            self.mail_keep_extra(&id.text(), header.clone());
        }
        Ok(found)
    }

    /* ---------- a message opened ---------- */

    /// A message's body, held (20 at most) or read; the newest opened goes last.
    pub(super) fn mail_body(&self, id: &str) -> Result<Arc<engine::Body>, Problem> {
        if let Some(body) = self.mail_body_held(id) {
            return Ok(body);
        }
        let body = self.mail_body_read(id)?;
        let mut bodies = locked(&self.mail.bodies);
        bodies.retain(|(held, ..)| held != id);
        bodies.push_back((id.to_string(), Arc::clone(&body), Pictures::new()));
        while bodies.len() > BODIES {
            bodies.pop_front();
        }
        Ok(body)
    }

    /// A message's body for Delta: the one held, else read and handed over, never put among those
    /// the user opened.
    pub(super) fn mail_body_passing(&self, id: &str) -> Result<Arc<engine::Body>, Problem> {
        let held = locked(&self.mail.bodies).iter().find(|(held, ..)| held == id).map(|(_, body, _)| Arc::clone(body));
        held.map_or_else(|| self.mail_body_read(id), Ok)
    }

    /// The body held of a message opened before, which is the newest again.
    fn mail_body_held(&self, id: &str) -> Option<Arc<engine::Body>> {
        let mut bodies = locked(&self.mail.bodies);
        let at = bodies.iter().position(|(held, ..)| held == id)?;
        let entry = bodies.remove(at)?;
        let body = Arc::clone(&entry.1);
        bodies.push_back(entry);
        Some(body)
    }

    /// A message's body asked of its server (`BODY.PEEK[]`).
    fn mail_body_read(&self, id: &str) -> Result<Arc<engine::Body>, Problem> {
        let item = ItemId::parse(id).ok_or(Problem::NotFound)?;
        let body = Arc::new(self.mail_work(&item.account, |imap| imap.body(&item.folder, item.validity, item.uid))?);
        // An account switched off meanwhile keeps nothing of it.
        self.mail_account_on(&item.account)?;
        Ok(body)
    }

    /// A message opened: its body (its `cid:` pictures as data), its conversation among the held,
    /// a Git author's project to bind it to, the card made of it. It is marked seen.
    pub fn mail_open(&self, id: &str) -> Result<MailBody, Problem> {
        let item = ItemId::parse(id).ok_or(Problem::NotFound)?;
        self.mail_account_on(&item.account)?;
        let body = self.mail_body(id)?;
        let mut header = self.mail_header_known(id).unwrap_or_else(|| body.header.clone());
        if !header.seen && self.mail_work(&item.account, |imap| imap.mark(&item.folder, item.validity, &[item.uid], Flag::Seen, true)).is_ok() {
            header.seen = true;
            self.mail_flag_known(id, |known| known.seen = true);
            self.mail_recount();
        }

        let context = self.mail_context();
        let known = self.mail_known();
        let threads = Self::mail_threads(&known);
        let view = context.item(&item.account, &item.folder, item.validity, &header, &threads);
        let root = thread_root(&header);
        let mut conversation: Vec<(ItemId, Header)> =
            known.into_iter().filter(|(other, held)| root.is_some() && thread_root(held) == root && !(other.account == item.account && other.folder == item.folder && other.uid == item.uid)).collect();
        conversation.sort_by_key(|(_, held)| held.date);
        let conversation = conversation.iter().map(|(other, held)| context.item(&other.account, &other.folder, other.validity, held, &threads)).collect();

        if view.bind == Some(Why::Thread) {
            self.mail_bonds_touch(&header);
        }
        let suggest = if view.project.is_none() && view.clash.is_none() { self.mail_suggest(&header.from.address) } else { None };
        let card = header.message_id.as_deref().and_then(|message| {
            let board = self.board();
            board.cards.iter().find(|card| card.mail.as_ref().is_some_and(|bond| bond.account == item.account && bare(&bond.message_id) == bare(message))).map(|card| card.id.clone())
        });
        let html = body.html.as_deref().map(|html| engine::images::inline_cids(html, &body.inline));
        let (in_reply_to, references) = outbox::threading(&header);
        let references = references.into_iter().rev().take(THREAD_MOST).rev().collect();
        Ok(MailBody { item: view, reply_to: header.reply_to.clone(), in_reply_to, references, html, text: body.text.clone(), attachments: body.attachments.clone(), conversation, suggest, card })
    }

    /// The listed project whose Git history has the sender among its authors, when exactly one
    /// has: "X'e bağla?".
    fn mail_suggest(&self, address: &str) -> Option<Suggest> {
        let address = address.trim().to_ascii_lowercase();
        if address.is_empty() {
            return None;
        }
        let projects: Vec<String> = listed(&self.lock());
        let mut found: Vec<String> = Vec::new();
        for path in projects {
            if self.mail_authors(&path).contains(&address) {
                found.push(path);
                if found.len() > 1 {
                    return None;
                }
            }
        }
        let path = found.pop()?;
        Some(Suggest { name: self.project_name(&path), path })
    }

    /// A project's Git authors (`%ae`), read at most every half hour, held in memory only.
    fn mail_authors(&self, path: &str) -> HashSet<String> {
        if let Some((at, authors)) = locked(&self.mail.authors).get(path) {
            if at.elapsed() < AUTHORS_FOR {
                return authors.clone();
            }
        }
        let mut command = crate::git::read_command(path);
        command.args(["log", "--all", "--no-merges", "--format=%ae", "-n", AUTHORS_COMMITS]);
        let authors: HashSet<String> = crate::process::output_within(&mut command, crate::git::LOG_LIMIT)
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).lines().map(|line| line.trim().to_ascii_lowercase()).filter(|line| line.contains('@')).collect())
            .unwrap_or_default();
        locked(&self.mail.authors).insert(path.to_string(), (Instant::now(), authors.clone()));
        authors
    }

    /// The message's remote pictures as `data:` URLs: only those its HTML names, `IMAGES_MOST`
    /// at most. Those fetched for it while its body is held come from memory, the rest are fetched
    /// side by side; one that can't be fetched is left out.
    pub fn mail_images(&self, id: &str, urls: &[String]) -> Result<HashMap<String, String>, Problem> {
        let item = ItemId::parse(id).ok_or(Problem::NotFound)?;
        self.mail_account_on(&item.account)?;
        let body = self.mail_body(id)?;
        let named = body.html.as_deref().map(engine::images::remote_urls).unwrap_or_default();
        let asked = named_only(urls, &named);
        let mut known: Pictures = locked(&self.mail.bodies)
            .iter()
            .find(|(held, ..)| held == id)
            .map(|(_, _, pictures)| asked.iter().filter_map(|url| Some((url.clone(), pictures.get(url)?.clone()))).collect())
            .unwrap_or_default();
        let missing: Vec<String> = asked.into_iter().filter(|url| !known.contains_key(url)).collect();
        let mut came = Pictures::new();
        for (url, got) in engine::images::fetch_all(&missing) {
            match got {
                Ok(data) => {
                    came.insert(url, Some(data));
                }
                Err(Problem::NotFound | Problem::Refused | Problem::TooBig) => {
                    came.insert(url, None);
                }
                Err(_) => {}
            }
        }
        self.mail_keep_pictures(id, &came);
        known.extend(came);
        Ok(known.into_iter().filter_map(|(url, data)| Some((url, data?))).collect())
    }

    /// Pictures fetched for a held body, kept with it while it is held; the oldest bodies' are let
    /// go while they weigh more than `PICTURES_BYTES` together. A body let go meanwhile (its
    /// account switched off, its message gone) keeps none.
    fn mail_keep_pictures(&self, id: &str, came: &Pictures) {
        if came.is_empty() {
            return;
        }
        let mut bodies = locked(&self.mail.bodies);
        let Some((_, _, pictures)) = bodies.iter_mut().find(|(held, ..)| held == id) else {
            return;
        };
        pictures.extend(came.iter().map(|(url, data)| (url.clone(), data.clone())));
        let weight = |pictures: &Pictures| pictures.values().flatten().map(String::len).sum::<usize>();
        let mut total: usize = bodies.iter().map(|(_, _, pictures)| weight(pictures)).sum();
        for (_, _, pictures) in bodies.iter_mut() {
            if total <= PICTURES_BYTES {
                break;
            }
            total -= weight(pictures);
            pictures.clear();
        }
    }

    /// An attachment's name, as safe to save (`names::safe_file_name`).
    pub fn mail_attachment_name(&self, id: &str, index: usize) -> Result<String, Problem> {
        let body = self.mail_body(id)?;
        let part = body.attachments.iter().find(|part| part.index == index).ok_or(Problem::NotFound)?;
        Ok(engine::names::safe_file_name(&part.name))
    }

    pub fn mail_attachment_bytes(&self, id: &str, index: usize) -> Result<Vec<u8>, Problem> {
        let item = ItemId::parse(id).ok_or(Problem::NotFound)?;
        Ok(self.mail_work(&item.account, |imap| imap.attachment(&item.folder, item.validity, item.uid, index))?.1)
    }

    /// The file an attachment was saved to, for "Show in Finder"; memory only.
    pub fn mail_saved(&self, file: Option<PathBuf>) -> Option<PathBuf> {
        let mut saved = locked(&self.mail.saved);
        if file.is_some() {
            saved.clone_from(&file);
        }
        saved.clone()
    }

    /// The attachments of the mail forwarded, to go with the new one (one fetch of the message).
    pub(super) fn mail_forwarded_files(&self, id: &str) -> Result<Vec<engine::compose::Attachment>, Problem> {
        if let Some(held) = self.mail_forward_held(id) {
            return Ok(held);
        }
        let item = ItemId::parse(id).ok_or(Problem::NotFound)?;
        let files = self.mail_work(&item.account, |imap| imap.attachments(&item.folder, item.validity, item.uid))?;
        Ok(files.into_iter().map(|(part, data)| engine::compose::Attachment { name: engine::names::safe_file_name(&part.name), mime: part.mime, data }).collect())
    }

    /// A forward's attachments, taken into memory as its composer opens (`mail_attach_keep` and the
    /// hour's sweep hold them as picked files): the mail may leave its folder before the forward
    /// goes. Those that don't fit are read as it goes, as before.
    pub fn mail_forward_take(&self, id: &str) -> Result<(), Problem> {
        if self.mail_forward_held(id).is_some() {
            let mut picked = locked(&self.mail.picked);
            picked.iter_mut().filter(|(token, _)| forward_of(token) == Some(id)).for_each(|(_, file)| file.at = Instant::now());
            return Ok(());
        }
        let files = self.mail_forwarded_files(id)?;
        self.mail_forward_hold(id, files);
        Ok(())
    }

    /// The files held for the forward of `id`, all or (too big together with what is held) none.
    pub(super) fn mail_forward_hold(&self, id: &str, files: Vec<engine::compose::Attachment>) {
        let mut picked = locked(&self.mail.picked);
        let held: usize = picked.values().map(|file| file.data.len()).sum();
        let size: usize = files.iter().map(|file| file.data.len()).sum();
        if held.saturating_add(size) > PICKED_MOST {
            return;
        }
        let count = files.len();
        for (at, file) in files.into_iter().enumerate() {
            picked.insert(forward_key(id, at, count), Picked { name: file.name, mime: file.mime, data: file.data, at: Instant::now() });
        }
        // Says they are held whole, a mail's with no file too.
        picked.insert(forward_key(id, count, count), Picked { name: String::new(), mime: String::new(), data: Vec::new(), at: Instant::now() });
    }

    /// The files `mail_forward_take` holds of `id`, in their order; none while they aren't held.
    pub(super) fn mail_forward_held(&self, id: &str) -> Option<Vec<engine::compose::Attachment>> {
        let picked = locked(&self.mail.picked);
        let count = picked.keys().find_map(|token| (forward_of(token) == Some(id)).then(|| token.rsplit(FORWARD_MARK).next()?.parse::<usize>().ok()).flatten())?;
        picked.get(&forward_key(id, count, count))?;
        (0..count).map(|at| picked.get(&forward_key(id, at, count)).map(|file| engine::compose::Attachment { name: file.name.clone(), mime: file.mime.clone(), data: file.data.clone() })).collect()
    }

    /// Files picked to go with a message: read into memory under tokens of their own, 25 MB at
    /// most for all that are held. One that doesn't fit, or can't be read, is left out and named.
    pub fn mail_attach_take(&self, files: Vec<PathBuf>) -> AttachTaken {
        let mut picked = locked(&self.mail.picked);
        let mut held: usize = picked.values().map(|file| file.data.len()).sum();
        let (mut taken, mut left) = (Vec::new(), Vec::new());
        for file in files {
            let name = engine::names::safe_file_name(&file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default());
            let fits = std::fs::metadata(&file).is_ok_and(|meta| meta.is_file() && held.saturating_add(usize::try_from(meta.len()).unwrap_or(usize::MAX)) <= PICKED_MOST);
            let Some(data) = fits.then(|| std::fs::read(&file).ok()).flatten() else {
                left.push(name);
                continue;
            };
            held += data.len();
            let token = crate::start::new_uuid();
            taken.push(PickedView { token: token.clone(), name: name.clone(), size: data.len() });
            picked.insert(token, Picked { mime: mime_of(&name).to_string(), name, data, at: Instant::now() });
        }
        AttachTaken { taken, left }
    }

    /// Files a composer let go of (taken off the message, or the composer closed with its draft
    /// saved): out of memory at once, since every picked file shares its room. Never one a message
    /// in the outbox still names.
    pub fn mail_attach_drop(&self, tokens: &[String]) {
        let named = locked(&self.mail.outbox).tokens();
        locked(&self.mail.picked).retain(|token, _| !tokens.contains(token) || named.contains(token));
    }

    /// The files the open composers still hold (the page's word every few minutes, and as a forward's
    /// composer goes): held on, so that the hour's sweep never takes a file from a composer that is
    /// still open. A forward's that no composer and no waiting mail names go at once: they take of
    /// the room every picked file shares.
    pub fn mail_attach_keep(&self, tokens: &[String]) {
        let named = locked(&self.mail.outbox).tokens();
        let mut picked = locked(&self.mail.picked);
        picked.retain(|token, file| {
            let forwarded = forward_of(token);
            if tokens.iter().any(|kept| kept == token || forwarded == Some(kept)) {
                file.at = Instant::now();
                return true;
            }
            forwarded.is_none_or(|id| named.contains(id))
        });
    }

    /* ---------- flags and moves ---------- */

    /// Message ids grouped by account and folder.
    pub(super) fn mail_grouped(ids: &[String]) -> Result<Vec<Group>, Problem> {
        let mut groups: Vec<Group> = Vec::new();
        for id in ids {
            let item = ItemId::parse(id).ok_or(Problem::NotFound)?;
            let key = (item.account.clone(), item.folder.clone(), item.validity);
            match groups.iter_mut().find(|(known, _)| *known == key) {
                Some((_, items)) => items.push(item),
                None => groups.push((key, vec![item])),
            }
        }
        Ok(groups)
    }

    /// Read or unread, flagged or not.
    pub fn mail_mark(&self, ids: &[String], what: &str, on: bool) -> Result<(), Problem> {
        let flag = match what {
            "seen" => Flag::Seen,
            "flagged" => Flag::Flagged,
            _ => return Err(Problem::Refused),
        };
        for ((account, folder, validity), items) in Self::mail_grouped(ids)? {
            let uids: Vec<u32> = items.iter().map(|item| item.uid).collect();
            self.mail_work(&account, |imap| imap.mark(&folder, validity, &uids, flag, on))?;
            for item in &items {
                self.mail_flag_known(&item.text(), |header| match flag {
                    Flag::Seen => header.seen = on,
                    _ => header.flagged = on,
                });
            }
        }
        self.mail_recount();
        Ok(())
    }

    /* ---------- drafts ---------- */

    /// The composer's text kept in the account's Drafts, with its picked files and a forward's
    /// attachments (the older copy deleted, in whichever account it was kept): its new id.
    pub fn mail_draft_save(&self, draft: &MailDraft) -> Result<String, Problem> {
        let account = self.mail_account_on(&draft.account)?;
        let drafts = locked(&self.mail.runs).get(&account.id).and_then(|run| run.folder(Role::Drafts).map(|folder| folder.path.clone())).ok_or(Problem::NoFolder)?;
        let answered = draft.reply.as_ref().and_then(|reply| self.mail_header_known(&reply.id));
        let (in_reply_to, references) = outbox::thread_of(draft, answered.as_ref());
        let mut files = self.mail_picked_files(draft)?;
        if let Some(forwarded) = &draft.forward {
            files.extend(self.mail_forwarded_files(forwarded)?);
        }
        let built = engine::compose::build(&outbox::outgoing(&account, draft, files, in_reply_to, references), true)?;
        let (validity, uid) = self.mail_append(&account.id, &drafts, &built, true)?.ok_or(Problem::Server)?;
        if let Some(old) = draft.draft_id.as_deref().and_then(ItemId::parse) {
            if self.mail_work(&old.account, |imap| imap.delete(&old.folder, old.validity, &[old.uid])).is_ok() {
                self.mail_drop_known(&[old]);
            }
        }
        Ok(ItemId::new(&account.id, &drafts, validity, uid).text())
    }

    /// A draft of the Drafts folder, back in the composer.
    pub fn mail_draft_open(&self, id: &str) -> Result<MailDraft, Problem> {
        let item = ItemId::parse(id).ok_or(Problem::NotFound)?;
        let raw = self.mail_work(&item.account, |imap| imap.raw(&item.folder, item.validity, item.uid))?;
        let parsed = engine::compose::parse_draft(&raw).ok_or(Problem::Server)?;
        // Its attachments held again as picked files, under tokens of their own.
        let attachments = {
            let mut picked = locked(&self.mail.picked);
            let held: usize = picked.values().map(|file| file.data.len()).sum();
            let size: usize = parsed.attachments.iter().map(|file| file.data.len()).sum();
            if held.saturating_add(size) > PICKED_MOST {
                return Err(Problem::TooBig);
            }
            parsed
                .attachments
                .into_iter()
                .map(|file| {
                    let token = crate::start::new_uuid();
                    let view = outbox::DraftFile { token: token.clone(), name: file.name.clone(), size: file.data.len() };
                    picked.insert(token, Picked { name: file.name, mime: file.mime, data: file.data, at: Instant::now() });
                    view
                })
                .collect()
        };
        // What it answers, when that message is held; its thread carried in any case.
        let reply = parsed.in_reply_to.as_deref().and_then(|answered| {
            self.mail_known().into_iter().find(|(_, header)| header.message_id.as_deref().is_some_and(|known| bare(known) == bare(answered))).map(|(held, _)| outbox::ReplyTo { id: held.text(), all: false })
        });
        Ok(MailDraft {
            nonce: crate::start::new_uuid(),
            account: item.account.clone(),
            to: parsed.to,
            cc: parsed.cc,
            bcc: parsed.bcc,
            subject: parsed.subject,
            markdown: parsed.markdown,
            reply,
            forward: None,
            attachments,
            draft_id: Some(id.to_string()),
            message_id: None,
            in_reply_to: parsed.in_reply_to,
            references: parsed.references.into_iter().rev().take(THREAD_MOST).rev().collect(),
            archive: false,
        })
    }

    /// The composer closed without keeping it: its server draft deleted, its picked files dropped.
    pub fn mail_draft_discard(&self, draft: &MailDraft) -> Result<(), Problem> {
        self.mail_drop_picked(draft);
        if let Some(old) = draft.draft_id.as_deref().and_then(ItemId::parse) {
            self.mail_work(&old.account, |imap| imap.delete(&old.folder, old.validity, &[old.uid]))?;
            self.mail_drop_known(&[old]);
        }
        Ok(())
    }

    /* ---------- binding ---------- */

    /// The message as the windows have it, after a binding changed.
    fn mail_item(&self, id: &str) -> Result<MailItem, Problem> {
        let item = ItemId::parse(id).ok_or(Problem::NotFound)?;
        let header = self.mail_header(id)?;
        let context = self.mail_context();
        let threads = Self::mail_threads(&self.mail_known());
        Ok(context.item(&item.account, &item.folder, item.validity, &header, &threads))
    }

    /// "Projeye bağla ›": this conversation (a bond), the sender's address or its domain (a rule
    /// in the project's settings).
    pub fn mail_bind(&self, id: &str, scope: &str, path: &str) -> Result<MailItem, Problem> {
        let (path, _) = self.mail_project(path).ok_or(Problem::NotFound)?;
        let header = self.mail_header(id)?;
        match scope {
            "thread" => {
                locked(&self.mail.bonds).bonds.bind(&header, &path, now_ms());
                self.mail_bonds_changed();
            }
            "from" | "domain" => {
                let address = header.from.address.trim().to_ascii_lowercase();
                let value = if scope == "from" { address } else { address.rsplit_once('@').map(|(_, domain)| domain.to_string()).ok_or(Problem::Refused)? };
                let kind = if scope == "from" { RuleKind::From } else { RuleKind::Domain };
                self.mail_rule_change(&path, &Rule { kind, value }, true)?;
            }
            _ => return Err(Problem::Refused),
        }
        self.mail_recount();
        self.mail_item(id)
    }

    /// "Bağı kaldır": the bond, or the rule, that binds it.
    pub fn mail_unbind(&self, id: &str) -> Result<MailItem, Problem> {
        let header = self.mail_header(id)?;
        match self.mail_binder().bind(&header) {
            Bind::One { why: Why::Thread, .. } => {
                if locked(&self.mail.bonds).bonds.unbind(&header) {
                    self.mail_bonds_changed();
                }
            }
            Bind::One { path, .. } => {
                let rules = self.lock().settings.project(&path).mail;
                for rule in rules.iter().filter(|rule| engine::rules::matches(&header, rule)) {
                    self.mail_rule_change(&path, rule, false)?;
                }
            }
            Bind::Clash(_) | Bind::None => return Err(Problem::NotFound),
        }
        self.mail_recount();
        self.mail_item(id)
    }

    /// A rule added to (held to `rules::valid` first) or taken out of a listed project's settings.
    fn mail_rule_change(&self, path: &str, rule: &Rule, add: bool) -> Result<(), Problem> {
        let (path, _) = self.mail_project(path).ok_or(Problem::NotFound)?;
        let rule = if add { engine::rules::valid(rule)? } else { rule.clone() };
        {
            let mut inner = self.lock();
            let mut project = inner.settings.project(&path);
            project.mail.retain(|known| *known != rule);
            if add {
                project.mail.push(rule);
            }
            if project == crate::settings::ProjectSettings::default() {
                inner.settings.projects.remove(&path);
            } else {
                inner.settings.projects.insert(path.clone(), project);
            }
        }
        self.save_settings();
        Ok(())
    }

    pub fn mail_rule_add(&self, path: &str, rule: &Rule) -> Result<MailView, Problem> {
        self.mail_rule_change(path, rule, true)?;
        self.mail_recount();
        Ok(self.mail_view())
    }

    pub fn mail_rule_remove(&self, path: &str, rule: &Rule) -> Result<MailView, Problem> {
        self.mail_rule_change(path, rule, false)?;
        self.mail_recount();
        Ok(self.mail_view())
    }

    /* ---------- a card of a mail ---------- */

    /// "Karta çevir": a card at the end of the project's "Up next", titled with the subject, the
    /// mail's text in its note only when asked, bound to the mail by its Message-ID.
    pub fn mail_card(&self, id: &str, path: &str, with_text: bool) -> Result<super::super::Card, Problem> {
        let text = if with_text { Some(self.mail_text(id)?) } else { None };
        self.mail_card_of(id, path, text)
    }

    /// `mail_card` with the mail's text as it was read, if any.
    pub(super) fn mail_card_of(&self, id: &str, path: &str, text: Option<String>) -> Result<super::super::Card, Problem> {
        let item = ItemId::parse(id).ok_or(Problem::NotFound)?;
        let (path, _) = self.mail_project(path).ok_or(Problem::NotFound)?;
        let header = self.mail_header(id)?;
        let title = if header.subject.trim().is_empty() { t!("core.mail.noSubject") } else { header.subject.trim().to_string() };
        let note = text.map(|text| cut(&text, NOTE_MOST)).unwrap_or_default();
        let bond = header.message_id.as_deref().map(|message| CardMail { account: item.account.clone(), message_id: message.trim().to_string() }).and_then(CardMail::of_file);
        self.board_add_mail(&path, &title, &note, bond).map_err(|_| Problem::Refused)
    }

    /// A mail's text: its plain part, else its HTML as text.
    pub(super) fn mail_text(&self, id: &str) -> Result<String, Problem> {
        Ok(body_text(&*self.mail_body(id)?))
    }

    /// The mail a card was made of, looked for by its Message-ID in its account's INBOX, then its
    /// archive: its id, none when it isn't there.
    pub fn mail_card_open(&self, card: &str) -> Result<Option<String>, Problem> {
        let bond = self.board().cards.iter().find(|known| known.id == card).ok_or(Problem::NotFound)?.mail.clone().ok_or(Problem::NotFound)?;
        self.mail_account_on(&bond.account)?;
        let held = self.mail_known().into_iter().find(|(id, header)| id.account == bond.account && header.message_id.as_deref().is_some_and(|known| bare(known) == bare(&bond.message_id)));
        if let Some((id, _)) = held {
            return Ok(Some(id.text()));
        }
        let folders: Vec<String> = {
            let runs = locked(&self.mail.runs);
            let Some(run) = runs.get(&bond.account) else {
                return Ok(None);
            };
            std::iter::once(run.inbox_path()).chain(run.archive().map(|folder| folder.path.clone())).collect()
        };
        for folder in folders {
            if let Some((validity, uid)) = self.mail_work(&bond.account, |imap| imap.find(&folder, &bond.message_id))? {
                return Ok(Some(ItemId::new(&bond.account, &folder, validity, uid).text()));
            }
        }
        Ok(None)
    }
}

/// A body's text: its plain part, else its HTML as text.
pub(super) fn body_text(body: &engine::Body) -> String {
    match (&body.text, &body.html) {
        (Some(text), _) if !text.trim().is_empty() => text.clone(),
        (_, Some(html)) => html_text(html),
        _ => String::new(),
    }
}
