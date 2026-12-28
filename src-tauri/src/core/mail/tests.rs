//! What breaks without a sound and can't be taken back: a message sent twice (or sent after the
//! user undid it, or after a quit), and an address or a secret left in a file or a backup.
//! Nothing here reaches a server: the outbox's sending and parking are a stand-in (`Post`).

use std::path::Path;
use std::sync::mpsc;

use serde_json::Value;

use super::outbox::{DraftFile, MailDraft, OutState, ParkFailure, Parked, Post, WAIT_MS};
use super::*;
use crate::core::backup::BackupParts;
use crate::mail::Security;

const ACCOUNT: &str = "work-1";
const ADDRESS: &str = "ayse.private@example.org";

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

fn account() -> MailAccount {
    let server = |host: &str, port| Some(Server { host: host.into(), port, security: Security::Tls });
    MailAccount {
        id: ACCOUNT.into(),
        name: "İş".into(),
        sender: String::new(),
        address: ADDRESS.into(),
        provider: MailProvider::Imap,
        on: true,
        imap: server("imap.example.org", 993),
        smtp: server("smtp.example.org", 465),
        user: ADDRESS.into(),
        signature: String::new(),
    }
}

/// A core with Posta on and one account, its outbox sending through `post`.
fn posting(tmp: &Path, post: Arc<StandIn>) -> Arc<Core> {
    let core = core_in(tmp);
    {
        let mut inner = core.lock();
        inner.settings.integrations.mail.on = true;
        inner.settings.integrations.mail.accounts.push(account());
    }
    core.mail_post_with(post);
    core
}

fn draft(nonce: &str) -> MailDraft {
    MailDraft {
        nonce: nonce.into(),
        account: ACCOUNT.into(),
        to: vec![Addr { name: String::new(), address: "someone@example.com".into() }],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: "Teklif".into(),
        markdown: "Merhaba".into(),
        reply: None,
        forward: None,
        attachments: Vec::new(),
        draft_id: None,
        message_id: None,
        in_reply_to: None,
        references: Vec::new(),
        archive: false,
    }
}

/// Sends and parks nothing, counting each: a send may be held until the test lets it go, fail
/// once, and every park may fail.
#[derive(Default)]
struct StandIn {
    sent: Mutex<Vec<String>>,
    /// The Message-ID each send went under.
    ids: Mutex<Vec<Option<String>>>,
    parked: Mutex<Vec<String>>,
    /// While set, a send waits here for the test's word.
    gate: Mutex<Option<mpsc::Receiver<()>>>,
    began: Mutex<Option<mpsc::Sender<()>>>,
    /// The next send fails so, once.
    fail_once: Mutex<Option<Problem>>,
    /// The next send held by the gate fails so once it is let go.
    fail_held: Mutex<Option<Problem>>,
    /// Every park fails so.
    refuse_park: Option<Problem>,
    /// While set, a park waits here for the test's word.
    park_gate: Mutex<Option<mpsc::Receiver<()>>>,
}

impl StandIn {
    fn free() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// One whose sends wait for `release`; `began` hears each send as it starts.
    fn held() -> (Arc<Self>, mpsc::Sender<()>, mpsc::Receiver<()>) {
        let (release, gate) = mpsc::channel();
        let (told, began) = mpsc::channel();
        let post = Arc::new(Self { gate: Mutex::new(Some(gate)), began: Mutex::new(Some(told)), ..Self::default() });
        (post, release, began)
    }

    fn sent(&self) -> Vec<String> {
        locked(&self.sent).clone()
    }

    fn parked(&self) -> Vec<String> {
        locked(&self.parked).clone()
    }
}

impl Post for StandIn {
    fn send(&self, _core: &Arc<Core>, draft: &MailDraft) -> Result<(), Problem> {
        locked(&self.sent).push(draft.nonce.clone());
        locked(&self.ids).push(draft.message_id.clone());
        if let Some(problem) = locked(&self.fail_once).take() {
            return Err(problem);
        }
        if let Some(began) = locked(&self.began).as_ref() {
            let _ = began.send(());
        }
        if let Some(gate) = locked(&self.gate).as_ref() {
            let _ = gate.recv_timeout(Duration::from_secs(10));
        }
        locked(&self.fail_held).take().map_or(Ok(()), Err)
    }

    fn park(&self, parked: Parked) -> Result<(), Problem> {
        locked(&self.parked).push(parked.draft.nonce.clone());
        if let Some(gate) = locked(&self.park_gate).as_ref() {
            let _ = gate.recv_timeout(Duration::from_secs(10));
        }
        self.refuse_park.map_or(Ok(()), Err)
    }
}

fn state_of(core: &Core, nonce: &str) -> Option<OutState> {
    core.mail_outbox().into_iter().find(|view| view.nonce == nonce).map(|view| view.state)
}

/// Waits (5 s at most) until `done` holds.
fn until(done: impl Fn() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    done()
}

/// A double click on Gönder, a send now pressed twice, the 10 s running out after it: one nonce
/// is one message on the wire. Once it went, the same nonce is refused, never sent again.
#[test]
fn one_nonce_is_sent_once() {
    let tmp = tempfile::tempdir().unwrap();
    let post = StandIn::free();
    let core = posting(tmp.path(), Arc::clone(&post));

    let first = core.mail_send(draft("n-1")).unwrap();
    let again = core.mail_send(draft("n-1")).unwrap();
    assert_eq!(first, again, "the same nonce while it waits is the one that waits");
    assert_eq!(core.mail_outbox().len(), 1);

    core.mail_send_now("n-1").unwrap();
    core.mail_send_now("n-1").unwrap();
    assert!(until(|| state_of(&core, "n-1") == Some(OutState::Sent)));
    // The wait running out after it, and the composer sending the same draft again.
    assert!(locked(&core.mail.outbox).due(now_ms() + 60 * WAIT_MS).is_empty());
    assert_eq!(core.mail_send(draft("n-1")), Err(Problem::Refused));
    core.mail_outbox_due();

    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(post.sent(), vec!["n-1".to_string()]);
}

/// "Şimdi gönder" pressed again while the message goes does nothing: it isn't handed to SMTP a
/// second time, nor does the wait running out hand it over.
#[test]
fn send_now_while_it_goes_sends_nothing_more() {
    let tmp = tempfile::tempdir().unwrap();
    let (post, release, began) = StandIn::held();
    let core = posting(tmp.path(), Arc::clone(&post));

    core.mail_send(draft("n-2")).unwrap();
    core.mail_send_now("n-2").unwrap();
    began.recv_timeout(Duration::from_secs(5)).expect("the send began");

    let pressed = core.mail_send_now("n-2").unwrap();
    assert_eq!(pressed.state, OutState::Sending);
    assert!(locked(&core.mail.outbox).due(now_ms() + 60 * WAIT_MS).is_empty());
    core.mail_outbox_due();

    release.send(()).unwrap();
    assert!(until(|| state_of(&core, "n-2") == Some(OutState::Sent)));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(post.sent(), vec!["n-2".to_string()]);
}

/// "Geri al" takes back only what still waits. Once the send began it is refused: the composer
/// would show a draft that is on its way all the same.
#[test]
fn undo_after_the_send_began_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let (post, release, began) = StandIn::held();
    let core = posting(tmp.path(), Arc::clone(&post));

    // While it waits, it comes back and is gone from the outbox: nothing goes.
    core.mail_send(draft("n-3")).unwrap();
    assert_eq!(core.mail_send_undo("n-3").unwrap().nonce, "n-3");
    assert!(core.mail_outbox().is_empty());
    assert_eq!(core.mail_send_now("n-3").unwrap_err(), Problem::NotFound);
    assert!(locked(&core.mail.outbox).due(now_ms() + 60 * WAIT_MS).is_empty());

    core.mail_send(draft("n-4")).unwrap();
    core.mail_send_now("n-4").unwrap();
    began.recv_timeout(Duration::from_secs(5)).expect("the send began");
    assert_eq!(core.mail_send_undo("n-4").unwrap_err(), Problem::Busy);

    release.send(()).unwrap();
    assert!(until(|| state_of(&core, "n-4") == Some(OutState::Sent)));
    assert_eq!(core.mail_send_undo("n-4").unwrap_err(), Problem::Busy);
    assert_eq!(post.sent(), vec!["n-4".to_string()]);
}

/// A quit while a message waits puts it into the Drafts and never sends it: neither the quit nor
/// anything after it hands it to SMTP.
#[test]
fn a_quit_while_it_waits_parks_it_and_never_sends_it() {
    let tmp = tempfile::tempdir().unwrap();
    let post = StandIn::free();
    let core = posting(tmp.path(), Arc::clone(&post));

    core.mail_send(draft("n-5")).unwrap();
    core.dispose();

    assert_eq!(post.parked(), vec!["n-5".to_string()]);
    assert!(core.mail_outbox().is_empty());
    assert!(locked(&core.mail.outbox).due(now_ms() + 60 * WAIT_MS).is_empty());
    assert_eq!(core.mail_send_now("n-5").unwrap_err(), Problem::NotFound);
    core.mail_outbox_due();
    std::thread::sleep(Duration::from_millis(100));
    assert!(post.sent().is_empty());
}

/// A park that fails (the server down at the quit) loses nothing: the message stays in the
/// outbox, failed, never sent by itself, and comes back to the composer; the page is told which
/// one it was, to ask the user before the quit goes on, and told again at the next quit.
#[test]
fn a_park_that_fails_keeps_the_message_and_says_so() {
    let tmp = tempfile::tempdir().unwrap();
    let post = Arc::new(StandIn { refuse_park: Some(Problem::Offline), ..StandIn::default() });
    let core = posting(tmp.path(), Arc::clone(&post));

    core.mail_send(draft("n-6")).unwrap();
    let refused = vec![ParkFailure { nonce: "n-6".into(), problem: Some(Problem::Offline) }];
    assert_eq!(core.mail_outbox_park(), refused);
    assert_eq!(post.parked(), vec!["n-6".to_string()]);
    assert_eq!(state_of(&core, "n-6"), Some(OutState::Failed));

    // The dialog's Cancel, then a quit again: it is tried again and named again.
    assert_eq!(core.mail_outbox_park(), refused);
    assert_eq!(post.parked(), vec!["n-6".to_string(), "n-6".to_string()]);
    assert!(locked(&core.mail.outbox).due(now_ms() + 60 * WAIT_MS).is_empty());
    core.mail_outbox_due();
    std::thread::sleep(Duration::from_millis(100));
    assert!(post.sent().is_empty());
    assert_eq!(core.mail_send_undo("n-6").unwrap().nonce, "n-6");
}

/// A park still going when the quit is asked again (a slow server, the dialog's Cancel, a second
/// quit) is waited for and, unfinished, named again: never taken as kept while the quit may cut
/// its thread. Once it ends it is kept, once.
#[test]
fn a_park_still_going_is_never_taken_as_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let (release, gate) = mpsc::channel();
    let post = Arc::new(StandIn { park_gate: Mutex::new(Some(gate)), ..StandIn::default() });
    let core = posting(tmp.path(), Arc::clone(&post));

    core.mail_send(draft("n-9")).unwrap();
    let late = vec![ParkFailure { nonce: "n-9".into(), problem: Some(Problem::Timeout) }];
    assert_eq!(core.mail_park_all(None, Duration::from_millis(50)), late);
    assert_eq!(core.mail_park_all(None, Duration::from_millis(50)), late);

    release.send(()).unwrap();
    assert!(core.mail_outbox_park().is_empty());
    assert!(core.mail_outbox().is_empty());
    assert_eq!(post.parked(), vec!["n-9".to_string()]);
    assert!(post.sent().is_empty());
}

/// A quit while a message goes waits for it: one still going when the time is up is named (it may
/// have gone), never taken as kept, and one that fails on its way while the quit waits is put into
/// the Drafts with the rest, never lost with the app.
#[test]
fn a_quit_while_it_goes_waits_for_it() {
    let tmp = tempfile::tempdir().unwrap();
    let (release, gate) = mpsc::channel();
    let (told, began) = mpsc::channel();
    let post = Arc::new(StandIn { gate: Mutex::new(Some(gate)), began: Mutex::new(Some(told)), fail_held: Mutex::new(Some(Problem::Offline)), ..StandIn::default() });
    let core = posting(tmp.path(), Arc::clone(&post));

    core.mail_send(draft("n-11")).unwrap();
    core.mail_send_now("n-11").unwrap();
    began.recv_timeout(Duration::from_secs(5)).expect("the send began");
    assert_eq!(core.mail_park_all(None, Duration::from_millis(50)), vec![ParkFailure { nonce: "n-11".into(), problem: Some(Problem::Timeout) }]);
    assert!(post.parked().is_empty());

    let letting = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        release.send(()).unwrap();
    });
    assert!(core.mail_outbox_park().is_empty());
    letting.join().unwrap();
    assert_eq!(post.parked(), vec!["n-11".to_string()]);
    assert!(core.mail_outbox().is_empty());
    assert_eq!(post.sent(), vec!["n-11".to_string()]);
}

/// A picked file no longer held fails the park: the draft is never kept without a file the user
/// attached, and the page hears which message it was.
#[test]
fn a_park_never_leaves_an_attached_file_out() {
    let tmp = tempfile::tempdir().unwrap();
    let post = StandIn::free();
    let core = posting(tmp.path(), Arc::clone(&post));

    let attached = MailDraft { attachments: vec![DraftFile { token: "gone".into(), name: "teklif.pdf".into(), size: 10 }], ..draft("n-10") };
    core.mail_send(attached).unwrap();
    assert_eq!(core.mail_outbox_park(), vec![ParkFailure { nonce: "n-10".into(), problem: Some(Problem::NotFound) }]);
    assert!(post.parked().is_empty());
    assert_eq!(state_of(&core, "n-10"), Some(OutState::Failed));
}

/// A forward's files, held since its composer opened, go though the mail left its folder: nothing is
/// asked of a server for them, whole or not at all, and they go once the forward does.
#[test]
fn a_forwards_files_outlive_the_mail_they_came_from() {
    let tmp = tempfile::tempdir().unwrap();
    let core = core_in(tmp.path());
    let id = ItemId::new("gone", "INBOX", 7, 42).text();
    let file = |name: &str| engine::compose::Attachment { name: name.into(), mime: "text/plain".into(), data: name.as_bytes().to_vec() };
    let names = |core: &Core| core.mail_forward_held(&id).map(|files| files.into_iter().map(|file| file.name).collect::<Vec<_>>());

    assert!(core.mail_forwarded_files(&id).is_err(), "no such account to read it from");
    core.mail_forward_hold(&id, vec![file("b.txt"), file("a.txt")]);
    assert_eq!(core.mail_forwarded_files(&id).unwrap().len(), 2);
    assert_eq!(names(&core), Some(vec!["b.txt".to_string(), "a.txt".to_string()]));

    // One of them lost: none is offered, so that the forward never goes with a part of them.
    locked(&core.mail.picked).retain(|_, held| held.name != "a.txt");
    assert_eq!(names(&core), None);

    // Its composer closed: its files leave the room to others; a picked file isn't let go this way.
    core.mail_forward_hold(&id, vec![file("b.txt"), file("a.txt")]);
    locked(&core.mail.picked).insert("own".into(), Picked { name: "own".into(), mime: String::new(), data: Vec::new(), at: Instant::now() });
    core.mail_attach_keep(std::slice::from_ref(&id));
    assert_eq!(names(&core).map(|held| held.len()), Some(2));
    core.mail_attach_keep(&[]);
    assert_eq!((names(&core), locked(&core.mail.picked).remove("own").is_some()), (None, true));

    core.mail_forward_hold(&id, Vec::new());
    core.mail_drop_picked(&MailDraft { forward: Some(id.clone()), ..draft("n") });
    assert_eq!((names(&core), locked(&core.mail.picked).len()), (None, 0));
}

/// A file taken off a message, or left with a saved draft, is out of memory at once: the 25 MB are
/// every open message's together. One a waiting message still names stays.
#[test]
fn a_file_let_go_leaves_its_room_and_a_waiting_messages_stays() {
    let tmp = tempfile::tempdir().unwrap();
    let core = posting(tmp.path(), StandIn::free());
    let big = tmp.path().join("büyük.bin");
    std::fs::write(&big, vec![0u8; read::PICKED_MOST - 10]).unwrap();
    let small = tmp.path().join("küçük.txt");
    std::fs::write(&small, [0u8; 20]).unwrap();

    let first = core.mail_attach_take(vec![big.clone(), small.clone()]);
    assert_eq!((first.taken.len(), first.left), (1, vec!["küçük.txt".to_string()]), "what doesn't fit is named");
    core.mail_attach_drop(&[first.taken[0].token.clone()]);
    let second = core.mail_attach_take(vec![small]);
    assert_eq!((second.taken.len(), second.left.len()), (1, 0));

    let token = second.taken[0].token.clone();
    core.mail_send(MailDraft { attachments: vec![DraftFile { token: token.clone(), name: "küçük.txt".into(), size: 20 }], ..draft("n-file") }).unwrap();
    core.mail_attach_drop(std::slice::from_ref(&token));
    assert!(locked(&core.mail.picked).contains_key(&token));
}

/// The account's own name is the user's label for it ("İş") and never goes out: From holds the
/// sender's name they gave, or the address alone.
#[test]
fn the_accounts_label_never_goes_out() {
    let from = |account: &MailAccount| {
        let sent = engine::compose::build(&outbox::to_send(account, &draft("n"), Vec::new(), None, Vec::new()), false).unwrap();
        let text = String::from_utf8(sent.bytes).unwrap();
        text.lines().find(|line| line.starts_with("From:")).unwrap().trim().to_string()
    };
    let kept = account();
    assert_eq!(from(&kept), format!("From: {ADDRESS}"));
    assert_eq!(from(&MailAccount { sender: "Alex Doe".into(), ..kept }), format!("From: \"Alex Doe\" <{ADDRESS}>"));

    // Settings written before the field: nothing goes but the address.
    let old: MailAccount = serde_json::from_str(r#"{"id":"a","name":"İş","address":"a@example.org"}"#).unwrap();
    assert_eq!(old.sender, "");
}

/// An account removed while a message of it waits: into the Drafts first, and one that can't be
/// put there keeps the account.
#[test]
fn a_removed_accounts_waiting_message_is_never_lost() {
    let tmp = tempfile::tempdir().unwrap();
    let post = Arc::new(StandIn { refuse_park: Some(Problem::Offline), ..StandIn::default() });
    let core = posting(tmp.path(), Arc::clone(&post));
    core.mail_send(draft("n-gone")).unwrap();

    assert_eq!(core.mail_account_remove(ACCOUNT).err(), Some(Problem::Offline));
    assert!(core.mail_account(ACCOUNT).is_some());
    assert_eq!(core.mail_send_undo("n-gone").unwrap().nonce, "n-gone");
}

/// A send that failed where the server may have taken it goes again, by the user's word, as the
/// same message (one Message-ID, which the recipient's mail joins), and the message built for the
/// wire carries it. A Message-ID already sent is never given to another message.
#[test]
fn a_send_tried_again_goes_under_the_same_message_id() {
    let tmp = tempfile::tempdir().unwrap();
    let post = Arc::new(StandIn { fail_once: Mutex::new(Some(Problem::Timeout)), ..StandIn::default() });
    let core = posting(tmp.path(), Arc::clone(&post));

    core.mail_send(draft("n-7")).unwrap();
    core.mail_send_now("n-7").unwrap();
    assert!(until(|| state_of(&core, "n-7") == Some(OutState::Failed)));
    let back = core.mail_send_undo("n-7").unwrap();
    let id = back.message_id.clone().expect("it was given a Message-ID");

    core.mail_send(back.clone()).unwrap();
    core.mail_send_now("n-7").unwrap();
    assert!(until(|| state_of(&core, "n-7") == Some(OutState::Sent)));
    assert_eq!(*locked(&post.ids), vec![Some(id.clone()), Some(id.clone())]);
    let built = crate::mail::compose::build(&outbox::to_send(&account(), &back, Vec::new(), None, Vec::new()), false).unwrap();
    assert_eq!(built.message_id, id);

    let copy = MailDraft { message_id: Some(id.clone()), ..draft("n-8") };
    core.mail_send(copy).unwrap();
    assert_ne!(core.mail_send_undo("n-8").unwrap().message_id, Some(id));
}

/// Every key of a JSON value, at any depth, lower case.
fn keys(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::Object(fields) => {
            for (key, value) in fields {
                found.push(key.to_ascii_lowercase());
                keys(value, found);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| keys(item, found)),
        _ => {}
    }
}

fn secret_key(key: &str) -> bool {
    ["password", "secret", "token", "refresh", "access", "credential", "oauth"].iter().any(|word| key.contains(word))
}

/// A mail account's password and refresh token live in the system's keyring alone: no field of
/// the settings or of what the window is handed can hold one. And a backup, a file the user hands
/// around, carries nothing of the accounts: not the address, not the login, not the servers.
#[test]
fn no_secret_in_the_settings_and_no_account_in_a_backup() {
    let tmp = tempfile::tempdir().unwrap();
    let core = core_in(tmp.path());
    {
        let mut inner = core.lock();
        inner.settings.integrations.mail.on = true;
        inner.settings.integrations.mail.accounts.push(account());
        inner.settings.integrations.mail.accounts.push(MailAccount { id: "google-1".into(), address: "other.private@gmail.com".into(), provider: MailProvider::Google, ..account() });
    }
    core.save_settings();

    let written = std::fs::read_to_string(tmp.path().join("config").join("settings.json")).unwrap();
    let mut found = Vec::new();
    let settings: Value = serde_json::from_str(&written).unwrap();
    keys(&settings["integrations"]["mail"], &mut found);
    assert!(found.contains(&"address".to_string()), "the accounts are in the settings file");
    assert!(!found.iter().any(|key| secret_key(key)), "a key that could hold a secret: {found:?}");

    let view = serde_json::to_value(account_view(&account(), None, true, false)).unwrap();
    let mut found = Vec::new();
    keys(&view, &mut found);
    assert!(!found.iter().any(|key| secret_key(key)), "the window's view has a secret's key: {found:?}");

    let file = tmp.path().join("backup.json");
    core.backup_write(&file, BackupParts { settings: true, projects: true, board: true, activity: true, laps: true }).unwrap();
    let backup = std::fs::read_to_string(&file).unwrap();
    for kept_out in [ADDRESS, "other.private@gmail.com", "imap.example.org", "smtp.example.org", ACCOUNT, "google-1"] {
        assert!(!backup.contains(kept_out), "the backup holds {kept_out}");
    }
    let mut found = Vec::new();
    keys(&serde_json::from_str(&backup).unwrap(), &mut found);
    assert!(!found.iter().any(|key| secret_key(key) || key == "integrations" || key == "accounts"), "the backup has {found:?}");
}

/// A mail's remote pictures: only those its own HTML names are ever fetched, each once, and no
/// more than `IMAGES_MOST`. Any other address the window asks for (a tracker, the local network)
/// is dropped before anything is asked of the network.
#[test]
fn only_the_pictures_the_mail_names_are_fetched() {
    let named = vec!["https://cdn.example.com/a.png".to_string(), "https://cdn.example.com/b.png".to_string()];
    let asked = vec![
        "https://cdn.example.com/a.png".to_string(),
        "http://192.168.1.1/admin".to_string(),
        "https://tracker.example.net/open?id=1".to_string(),
        "https://cdn.example.com/a.png".to_string(),
        "file:///etc/passwd".to_string(),
        "https://cdn.example.com/b.png".to_string(),
    ];
    assert_eq!(read::named_only(&asked, &named), named);
    assert!(read::named_only(&asked, &[]).is_empty());

    let many: Vec<String> = (0..100).map(|n| format!("https://cdn.example.com/{n}.png")).collect();
    assert_eq!(read::named_only(&many, &many).len(), read::IMAGES_MOST);
}

/// The bonds' file is the one Posta writes to disk: readable by the user alone, holding each
/// conversation's hash and the project's path and nothing else; "Hepsini unut" takes it away.
#[test]
fn the_bonds_file_is_the_users_alone_and_holds_hashes() {
    use sha2::{Digest, Sha256};

    let tmp = tempfile::tempdir().unwrap();
    let core = core_in(tmp.path());
    let message_id = "CAF7x9-secret-thread@mail.example.org";
    let hash: String = Sha256::digest(message_id.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect();
    locked(&core.mail.bonds).bonds = crate::mail::bonds::Bonds { bonds: vec![crate::mail::bonds::Bond { hash: hash.clone(), path: "/work/site".into(), last: 1_790_000_000_000 }] };
    core.mail_bonds_changed();
    core.mail_bonds_flush();

    let file = tmp.path().join("config").join(bonds::FILE);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains(&hash));
    assert!(!text.contains(message_id) && !text.contains("example.org"));
    let mut found = Vec::new();
    keys(&serde_json::from_str(&text).unwrap(), &mut found);
    found.sort();
    found.dedup();
    assert_eq!(found, ["bonds", "hash", "last", "path"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    }

    // Its project's folder moved: the conversation goes with it, another project's stays.
    core.mail_bonds_rehome("/work/other", "/work/elsewhere");
    core.mail_bonds_rehome("/work/site", "/new/site");
    let moved: crate::mail::bonds::Bonds = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!((moved.bonds[0].hash.as_str(), moved.bonds[0].path.as_str()), (hash.as_str(), "/new/site"));

    locked(&core.mail.bonds).bonds = crate::mail::bonds::Bonds::default();
    core.mail_bonds_changed();
    core.mail_bonds_flush();
    assert!(!file.exists(), "no bond left, no file");
}
