//! A message made from what the composer holds: Markdown as HTML and as plain text
//! (multipart/alternative), the signature below it, the answered thread's headers, attachments.

use std::sync::LazyLock;
use std::time::SystemTime;

use lettre::address::Envelope;
use lettre::message::header::ContentType;
use lettre::message::{Attachment as Part, Mailbox, MultiPart};
use lettre::{Address, Message};
use mail_parser::{AddressList, MessageParser};
use regex::Regex;

use super::{bare_id, hex, names, random_bytes, Addr, Problem};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    pub mime: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Outgoing {
    pub from: Addr,
    pub to: Vec<Addr>,
    pub cc: Vec<Addr>,
    pub bcc: Vec<Addr>,
    pub subject: String,
    pub markdown: String,
    /// The account's signature (Markdown), put once below `-- ` unless already there.
    pub signature: String,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub attachments: Vec<Attachment>,
    /// The Message-ID to send it under (bare, `message_id_of`): a message tried before goes again
    /// as the same message, so that a copy that did reach the server is the one the recipients
    /// keep. None, or one that isn't a Message-ID: a new one.
    pub message_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Built {
    pub bytes: Vec<u8>,
    /// Its Message-ID, made on the sender's domain.
    pub message_id: String,
    /// The envelope's recipients: To, Cc and Bcc.
    pub recipients: Vec<String>,
}

/// A header's text on one line: no line break or other control character can start a header of
/// its own.
fn one_line(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn mailbox(addr: &Addr) -> Result<Mailbox, Problem> {
    let address: Address = addr.address.trim().parse().map_err(|_| Problem::Refused)?;
    let name = one_line(&addr.name);
    Ok(Mailbox::new((!name.is_empty()).then_some(name), address))
}

/// Line ends as `\n` alone, whatever the composer or a server gave.
fn lf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// A link as Markdown writes it, its words apart.
static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\[\]]*)\]\([^()]*\)").unwrap());
/// A signature's `-- `, as it is or as the composer's editor writes it into a heading.
static SIGN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(--|#+ --( .*)?)$").unwrap());

/// A text's letters and digits, a link's words alone counted.
fn letters(text: &str) -> String {
    LINK.replace_all(text, "$1").chars().filter(|c| c.is_alphanumeric()).collect()
}

/// The signature already stands at the text's end or below its `-- `. There it is told by its
/// letters and digits alone: the composer's editor writes the marks around them its own way
/// (`_Ada_` as `*Ada*`, an address as a link, the `-- ` as `\--`). The page tells it the same way
/// (lib/mail `signedIn`).
fn signed(body: &str, signature: &str) -> bool {
    let plain = |text: &str| text.lines().map(|line| line.trim_end().replace('\\', "")).collect::<Vec<_>>().join("\n");
    let (body, signature) = (plain(body.trim_end()), plain(signature));
    if body.ends_with(&signature) {
        return true;
    }
    let said = letters(&signature);
    if said.is_empty() {
        return format!("\n{body}").contains(&format!("\n--\n{signature}"));
    }
    let lines: Vec<&str> = body.lines().collect();
    (0..lines.len()).any(|at| SIGN.is_match(lines[at]) && letters(&lines[at..].join("\n")).starts_with(&said))
}

/// The HTML part's page around what the Markdown made.
fn page(body: &str) -> String {
    format!("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"></head><body>\n{body}</body></html>\n")
}

/// A Message-ID as a message is sent under one: bare (no `<>`), printable ASCII with no space and
/// none of `<>`, one `@` between two parts, 250 bytes at most. None for anything else.
pub fn message_id_of(text: &str) -> Option<String> {
    let id = bare_id(text);
    let (left, right) = id.split_once('@')?;
    let fits = !left.is_empty() && !right.is_empty() && !right.contains('@') && id.len() <= 250 && id.bytes().all(|byte| byte.is_ascii_graphic() && byte != b'<' && byte != b'>');
    fits.then(|| id.to_string())
}

/// A new Message-ID on the sender's domain (`localhost` for one that isn't plain ASCII).
pub fn new_message_id(from: &str) -> Result<String, Problem> {
    let domain = from.trim().rsplit_once('@').map(|(_, domain)| domain).unwrap_or("");
    let plain = !domain.is_empty() && domain.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-');
    let domain = if plain { domain.to_ascii_lowercase() } else { "localhost".to_string() };
    Ok(format!("{}@{domain}", hex(&random_bytes::<16>()?)))
}

/// Builds the message. A draft keeps its Bcc header (so it comes back when opened again) and no
/// signature is added to it; a message to send has none.
pub fn build(out: &Outgoing, draft: bool) -> Result<Built, Problem> {
    let from = mailbox(&out.from)?;
    let message_id = match out.message_id.as_deref().and_then(message_id_of) {
        Some(id) => id,
        None => new_message_id(from.email.as_ref())?,
    };

    let mut builder = Message::builder().from(from.clone()).subject(one_line(&out.subject)).message_id(Some(format!("<{message_id}>"))).date(SystemTime::now());
    let mut recipients: Vec<Address> = Vec::new();
    let mut note = |address: &Address| {
        if !recipients.iter().any(|each| AsRef::<str>::as_ref(each).eq_ignore_ascii_case(address.as_ref())) {
            recipients.push(address.clone());
        }
    };
    for addr in &out.to {
        let mailbox = mailbox(addr)?;
        note(&mailbox.email);
        builder = builder.to(mailbox);
    }
    for addr in &out.cc {
        let mailbox = mailbox(addr)?;
        note(&mailbox.email);
        builder = builder.cc(mailbox);
    }
    for addr in &out.bcc {
        let mailbox = mailbox(addr)?;
        note(&mailbox.email);
        builder = builder.bcc(mailbox);
    }
    if draft {
        builder = builder.keep_bcc();
    }

    // The thread: what it answers, and References as the original's own and the original after them.
    let in_reply_to = out.in_reply_to.as_deref().map(bare_id).filter(|id| !id.is_empty() && !id.chars().any(char::is_whitespace));
    let mut references: Vec<&str> = out.references.iter().map(|id| bare_id(id)).filter(|id| !id.is_empty() && !id.chars().any(char::is_whitespace)).collect();
    if let Some(answered) = in_reply_to {
        references.retain(|id| *id != answered);
        references.push(answered);
        builder = builder.in_reply_to(format!("<{answered}>"));
    }
    if !references.is_empty() {
        builder = builder.references(references.iter().map(|id| format!("<{id}>")).collect::<Vec<_>>().join(" "));
    }

    let body = lf(&out.markdown);
    let signature = lf(&out.signature).trim().to_string();
    let (plain, html) = if draft || signature.is_empty() || signed(&body, &signature) {
        (body.clone(), markdown_html(&body))
    } else {
        let plain = format!("{}\n\n-- \n{signature}\n", body.trim_end());
        let html = format!("{}<div class=\"signature\">-- <br>\n{}</div>\n", markdown_html(&body), markdown_html(&signature));
        (plain, html)
    };

    // The envelope is ours, not worked out of the headers: a draft may have no recipient yet.
    let to = match (recipients.is_empty(), draft) {
        (false, _) => recipients.clone(),
        (true, true) => vec![from.email.clone()],
        (true, false) => return Err(Problem::Refused),
    };
    builder = builder.envelope(Envelope::new(Some(from.email.clone()), to).map_err(|_| Problem::Refused)?);

    let alternative = MultiPart::alternative_plain_html(plain, page(&html));
    let message = if out.attachments.is_empty() {
        builder.multipart(alternative)
    } else {
        let mut mixed = MultiPart::mixed().multipart(alternative);
        for attachment in &out.attachments {
            let mime = ContentType::parse(attachment.mime.trim()).unwrap_or_else(|_| ContentType::parse("application/octet-stream").unwrap());
            mixed = mixed.singlepart(Part::new(names::safe_file_name(&attachment.name)).body(attachment.data.clone(), mime));
        }
        builder.multipart(mixed)
    }
    .map_err(|_| Problem::Refused)?;

    Ok(Built { bytes: message.formatted(), message_id, recipients: recipients.iter().map(|address| address.to_string()).collect() })
}

/// An address a link may lead to in a message: the web or mail, nothing else (no `javascript:`,
/// `data:`, `file:`, nor a path of the sender's machine).
fn safe_link(url: &str, image: bool) -> bool {
    let url = url.trim().to_ascii_lowercase();
    url.starts_with("https://") || url.starts_with("http://") || (!image && url.starts_with("mailto:"))
}

/// Markdown as HTML, its raw HTML escaped (never passed through).
pub fn markdown_html(markdown: &str) -> String {
    use pulldown_cmark::{html, Event, LinkType, Options, Parser, Tag, TagEnd};

    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    // Whether each link or picture opened was kept, so that its end is kept with it.
    let mut links: Vec<bool> = Vec::new();
    let mut images: Vec<bool> = Vec::new();
    let events = Parser::new_ext(markdown, options).filter_map(|event| match event {
        // What looks like HTML is shown as the text it is.
        Event::Html(text) | Event::InlineHtml(text) => Some(Event::Text(text)),
        Event::Start(Tag::HtmlBlock) => Some(Event::Start(Tag::Paragraph)),
        Event::End(TagEnd::HtmlBlock) => Some(Event::End(TagEnd::Paragraph)),
        // A line break typed in a mail is a line break in it.
        Event::SoftBreak => Some(Event::HardBreak),
        Event::Start(Tag::Link { link_type, ref dest_url, .. }) => {
            let keep = link_type == LinkType::Email || safe_link(dest_url, false);
            links.push(keep);
            keep.then_some(event)
        }
        Event::End(TagEnd::Link) => links.pop().unwrap_or(false).then_some(event),
        // A picture that isn't on the web leaves its words in its place.
        Event::Start(Tag::Image { ref dest_url, .. }) => {
            let keep = safe_link(dest_url, true);
            images.push(keep);
            keep.then_some(event)
        }
        Event::End(TagEnd::Image) => images.pop().unwrap_or(false).then_some(event),
        other => Some(other),
    });
    let mut out = String::with_capacity(markdown.len() * 3 / 2);
    html::push_html(&mut out, events);
    out
}

/// A draft read back (`Imap::raw`): what the composer shows of it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Parsed {
    pub to: Vec<Addr>,
    pub cc: Vec<Addr>,
    pub bcc: Vec<Addr>,
    pub subject: String,
    /// Its plain part (the Markdown source as written).
    pub markdown: String,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    /// Its attachments, bytes and all (names made safe for a file), so that a draft saved again
    /// keeps them.
    pub attachments: Vec<Attachment>,
}

pub(super) fn addrs(list: Option<AddressList>) -> Vec<Addr> {
    list.map(|list| {
        list.mailboxes()
            .filter_map(|mailbox| {
                let address = mailbox.address()?.trim();
                (!address.is_empty()).then(|| Addr { name: one_line(mailbox.name().unwrap_or("")), address: address.to_string() })
            })
            .collect()
    })
    .unwrap_or_default()
}

/// A signature's `-- ` right under a line of words, as another app may write it, would make that
/// line a heading in Markdown: an empty line goes between them. Code between fences stays as it is.
fn parted(text: &str) -> String {
    let mut lines: Vec<&str> = Vec::new();
    // The mark and the length of the fence the lines stand in.
    let mut code: Option<(char, usize)> = None;
    for line in text.split('\n') {
        let mark = line.trim_start().chars().next().filter(|c| matches!(c, '`' | '~'));
        let fence = mark.map(|mark| (mark, line.trim_start().chars().take_while(|c| *c == mark).count())).filter(|(_, many)| *many >= 3);
        match (code, fence) {
            (None, _) => code = fence,
            (Some((open, least)), Some((mark, many))) if mark == open && many >= least => code = None,
            _ => {}
        }
        if code.is_none() && line == "-- " && lines.last().is_some_and(|above| !above.trim().is_empty()) {
            lines.push("");
        }
        lines.push(line);
    }
    lines.join("\n")
}

pub fn parse_draft(raw: &[u8]) -> Option<Parsed> {
    let message = MessageParser::new().parse(raw)?;
    let plain = message.text_body().find(|part| part.is_content_type("text", "plain")).and_then(|part| part.text());
    let markdown = match plain {
        Some(text) => lf(&text),
        None => message.body_text(0).map(|text| lf(&text)).unwrap_or_default(),
    };
    Some(Parsed {
        to: addrs(message.to()),
        cc: addrs(message.cc()),
        bcc: addrs(message.bcc()),
        subject: message.subject().unwrap_or("").to_string(),
        markdown: parted(markdown.strip_suffix('\n').unwrap_or(&markdown)),
        in_reply_to: message.in_reply_to().and_then(|list| list.first().map(|id| bare_id(id).to_string())),
        references: message.references().map(|list| list.iter().map(|id| bare_id(id).to_string()).collect()).unwrap_or_default(),
        attachments: super::imap::files_of(&message).into_iter().map(|(part, data)| Attachment { name: names::safe_file_name(&part.name), mime: part.mime, data }).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(name: &str, address: &str) -> Addr {
        Addr { name: name.to_string(), address: address.to_string() }
    }

    fn outgoing() -> Outgoing {
        Outgoing {
            from: addr("Ada", "ada@acme.com"),
            to: vec![addr("Bob", "bob@example.org")],
            bcc: vec![addr("Hidden", "hidden@secret.example")],
            subject: "Plan".to_string(),
            markdown: "Hi Bob,\n\n<script>alert(1)</script> and <b>bold</b>\n\n[x](javascript:alert(1)) [ok](https://acme.com)".to_string(),
            signature: "Ada".to_string(),
            ..Outgoing::default()
        }
    }

    fn header_block(bytes: &[u8]) -> String {
        let text = String::from_utf8_lossy(bytes);
        text.split("\r\n\r\n").next().unwrap_or("").to_string()
    }

    #[test]
    fn bcc_goes_in_the_envelope_never_the_headers_but_a_drafts() {
        let sent = build(&outgoing(), false).unwrap();
        assert!(sent.recipients.iter().any(|each| each == "hidden@secret.example"));
        assert!(!String::from_utf8_lossy(&sent.bytes).contains("hidden@secret.example"));
        assert!(!header_block(&sent.bytes).to_ascii_lowercase().contains("bcc:"));

        let draft = build(&outgoing(), true).unwrap();
        let parsed = parse_draft(&draft.bytes).unwrap();
        assert_eq!(parsed.bcc, vec![addr("Hidden", "hidden@secret.example")]);
        assert!(parsed.markdown.starts_with("Hi Bob,"));
        assert!(!parsed.markdown.contains("-- \nAda"), "a draft takes no signature");
    }

    /// The sender's name is the user's own text: no line of it becomes a header, and letters past
    /// ASCII come through as written.
    #[test]
    fn a_senders_name_adds_no_header() {
        let sent = |name: &str| build(&Outgoing { from: addr(name, "ada@acme.com"), ..outgoing() }, false).unwrap().bytes;
        for name in ["Ada\r\nBcc: spy@example.org", "Ada\nBcc: spy@example.org", "Ada\u{0}\rBcc: spy@example.org", "Ada\" <spy@example.org>, \"x"] {
            let bytes = sent(name);
            assert!(!header_block(&bytes).lines().any(|line| line.to_ascii_lowercase().starts_with("bcc:")), "{name:?}");
            let message = MessageParser::new().parse(&bytes).unwrap();
            let from: Vec<_> = message.from().unwrap().mailboxes().filter_map(|each| each.address()).collect();
            assert_eq!(from, ["ada@acme.com"], "{name:?}");
        }
        let bytes = sent("Mustafa Sarı 🏁");
        assert!(header_block(&bytes).is_ascii());
        assert_eq!(MessageParser::new().parse(&bytes).unwrap().from().unwrap().first().unwrap().name(), Some("Mustafa Sarı 🏁"));
    }

    #[test]
    fn raw_html_in_markdown_is_escaped_in_the_html_part() {
        let sent = build(&outgoing(), false).unwrap();
        let message = MessageParser::new().parse(&sent.bytes).unwrap();
        let html = message.body_html(0).unwrap().to_string();
        assert!(!html.contains("<script"), "{html}");
        assert!(!html.contains("<b>"), "{html}");
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"), "{html}");
        assert!(!html.contains("javascript:"), "{html}");
        assert!(html.contains("href=\"https://acme.com\""), "{html}");
        // The plain part is the Markdown as typed, the signature below it.
        let plain = message.body_text(0).unwrap().replace("\r\n", "\n");
        assert!(plain.contains("<script>alert(1)</script>") && plain.trim_end().ends_with("-- \nAda"), "{plain}");
    }

    /// A draft another app wrote, opened and sent: no line of it becomes a heading for the `-- `
    /// under it, and a signature it holds isn't put a second time, edited here or not.
    #[test]
    fn a_draft_with_a_signature_goes_as_it_was_written() {
        let parsed = parse_draft(b"From: ada@acme.com\r\nSubject: Plan\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHello Bob\r\n-- \r\nAda\r\n").unwrap();
        assert_eq!(parsed.markdown, "Hello Bob\n\n-- \nAda");
        assert!(!markdown_html(&parsed.markdown).contains("<h"), "{}", markdown_html(&parsed.markdown));

        let code = "```\nfoo\n-- \nbar\n```";
        assert_eq!(parted(code), code);

        // Each signature, and the lines the editor makes of its `-- ` and it.
        for (signature, edited) in [
            ("Ada", "-- \nAda"),
            ("Ada", "\\--\nAda"),
            ("_Ada_", "\\--\n*Ada*"),
            ("Ada\n* one\n* two", "\\--\nAda\n\n- one\n- two"),
            ("Ada <ada@acme.com>", "\\--\nAda [ada@acme.com](mailto:ada@acme.com)"),
            ("Ada\n---\nAcme", "## -- Ada\n\nAcme"),
        ] {
            let body = format!("Hello Bob\n\n{edited}\n\n> hi");
            let sent = build(&Outgoing { markdown: body.clone(), signature: signature.to_string(), ..outgoing() }, false).unwrap();
            let message = MessageParser::new().parse(&sent.bytes).unwrap();
            assert_eq!(message.body_text(0).unwrap().replace("\r\n", "\n").trim_end(), body, "{signature}");
        }
        assert!(!signed("Hello Bob\n\n-- \nBob", "Ada") && !signed("Hello Bob, Ada here\n\n> hi", "Ada"));
    }
}
