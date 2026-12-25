//! A ClickUp comment's words: its parts (`comment` of an answer: each a text with its marks, or a
//! person named) as Markdown the window draws and the user edits, and back. A comment that holds
//! something Markdown here doesn't say (a picture, a file, an embed) is shown without it and never
//! edited, so that nothing of it is lost.

use serde_json::{json, Value};

use super::text_of;

/// A person as ClickUp names one: the account's id and name, never an address or a picture.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Person {
    pub id: u64,
    pub name: String,
}

/// A user object of an answer: none without an id.
pub(super) fn person_of(value: Option<&Value>) -> Option<Person> {
    let value = value?;
    let id = value.get("id")?;
    Some(Person { id: id.as_u64().or_else(|| id.as_str()?.parse().ok())?, name: text_of(value.get("username")) })
}

/// A comment as read: its Markdown, whom it names (each as `@Name` in the text), and whether it is
/// said whole, so that it can be edited.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Words {
    pub(super) text: String,
    pub(super) named: Vec<Person>,
    pub(super) whole: bool,
}

/// The kind of list a line's end marks (`list`, a word or an object holding one).
fn list_of(marks: Option<&Value>) -> Option<&str> {
    let list = marks?.get("list")?;
    list.as_str().or_else(|| list.get("list")?.as_str())
}

fn marked(marks: Option<&Value>, name: &str) -> bool {
    marks.and_then(|marks| marks.get(name)).is_some_and(|mark| mark.as_bool() == Some(true) || mark.is_object())
}

/// `text` between its marks, the spaces at its ends left outside them.
fn dressed(text: &str, marks: Option<&Value>) -> String {
    let core = text.trim();
    if core.is_empty() {
        return text.to_string();
    }
    let at = text.find(core).unwrap_or(0);
    let (head, tail) = (&text[..at], &text[at + core.len()..]);
    let mut said = core.to_string();
    if marked(marks, "code") {
        said = format!("`{said}`");
    } else {
        for (mark, sign) in [("strike", "~~"), ("italic", "*"), ("bold", "**")] {
            if marked(marks, mark) {
                said = format!("{sign}{said}{sign}");
            }
        }
    }
    if let Some(link) = marks.and_then(|marks| marks.get("link")).and_then(Value::as_str).filter(|link| *link != core) {
        said = format!("[{said}]({link})");
    }
    format!("{head}{said}{tail}")
}

/// The names of the tags that come without any (ClickUp gives some mentions as a bare `tag`), in their
/// order: its plain text of the comment ends with them, after all its words ("words@Ada Lo@Bob").
/// None that doesn't add up to those tags is guessed at.
fn told_names(parts: &[Value], plain: &str) -> Vec<String> {
    let tags: Vec<&Value> = parts.iter().filter(|part| part.get("type").and_then(Value::as_str) == Some("tag")).collect();
    if tags.is_empty() || tags.iter().any(|tag| tag.get("user").is_some() || !text_of(tag.get("text")).is_empty()) {
        return Vec::new();
    }
    let mut rest = plain.chars();
    let spoken = parts.iter().filter_map(|part| part.get("text").and_then(Value::as_str)).flat_map(str::chars).filter(|c| !c.is_whitespace());
    for said in spoken {
        if rest.by_ref().find(|c| !c.is_whitespace()) != Some(said) {
            return Vec::new();
        }
    }
    let Some(names) = rest.as_str().trim_start().strip_prefix('@') else { return Vec::new() };
    let names: Vec<String> = names.split('@').map(|name| name.trim().to_string()).collect();
    if names.len() == tags.len() && names.iter().all(|name| !name.is_empty()) { names } else { Vec::new() }
}

/// A comment's parts as Markdown, `plain` being ClickUp's own plain text of it.
pub(super) fn words_of(parts: Option<&Value>, plain: &str) -> Words {
    let parts = parts.and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let mut told = told_names(parts, plain).into_iter();
    let mut tagged = false;
    let mut words = Words { whole: true, ..Words::default() };
    let mut line = String::new();
    let mut fenced = false;
    let mut count = 0;
    let end = |line: &mut String, marks: Option<&Value>, text: &mut String, fenced: &mut bool, count: &mut u32| {
        let code = marks.is_some_and(|marks| marks.get("code-block").is_some_and(|mark| !mark.is_null() && mark.as_bool() != Some(false)));
        if code != *fenced {
            text.push_str("```\n");
            *fenced = code;
        }
        let list = list_of(marks);
        *count = if list == Some("ordered") { *count + 1 } else { 0 };
        match list {
            Some("ordered") => text.push_str(&format!("{count}. ")),
            Some("checked") => text.push_str("- [x] "),
            Some("unchecked") => text.push_str("- [ ] "),
            Some(_) => text.push_str("- "),
            None if marked(marks, "blockquote") => text.push_str("> "),
            None => {}
        }
        text.push_str(line);
        text.push('\n');
        line.clear();
    };
    for part in parts {
        let marks = part.get("attributes");
        let said = part.get("text").and_then(Value::as_str).unwrap_or_default();
        // A space alone after a mention comes back as an empty part.
        let said = if tagged && said.is_empty() { " " } else { said };
        tagged = part.get("type").and_then(Value::as_str) == Some("tag");
        match part.get("type").and_then(Value::as_str) {
            Some("tag") => {
                let person = person_of(part.get("user"));
                let name = person.as_ref().map(|person| person.name.clone()).filter(|name| !name.is_empty()).or_else(|| told.next()).unwrap_or_else(|| said.trim().trim_start_matches('@').to_string());
                line.push('@');
                line.push_str(&name);
                match person {
                    Some(person) if !words.named.contains(&person) => words.named.push(Person { name, ..person }),
                    Some(_) => {}
                    // Named without saying who: written back it would name no one.
                    None => words.whole = false,
                }
            }
            kind => {
                // An emoji is its text; anything else than text is left out, and said to be.
                if kind.is_some_and(|kind| kind != "text" && kind != "emoticon") {
                    words.whole = false;
                }
                let mut pieces = said.split('\n').peekable();
                while let Some(piece) = pieces.next() {
                    line.push_str(&dressed(piece, marks));
                    if pieces.peek().is_some() {
                        end(&mut line, marks, &mut words.text, &mut fenced, &mut count);
                    }
                }
            }
        }
    }
    if !line.is_empty() {
        end(&mut line, None, &mut words.text, &mut fenced, &mut count);
    }
    if fenced {
        words.text.push_str("```\n");
    }
    words.text = words.text.trim_end().to_string();
    words
}

/// The body that says `text` in ClickUp: Markdown as it is while it names no one, else its parts,
/// each `@Name` of `named` a person told of it, with the few marks a comment is written with here
/// (`**`, `` ` ``, lists).
pub(super) fn body_of(text: &str, named: &[Person]) -> Value {
    let text = text.trim();
    // The longest name first: "@Ada Lo" is no "@Ada".
    let mut named: Vec<&Person> = named.iter().filter(|person| !person.name.is_empty() && text.contains(&format!("@{}", person.name))).collect();
    if named.is_empty() {
        return json!({ "comment_markdown": text });
    }
    named.sort_by_key(|person| std::cmp::Reverse(person.name.len()));
    let mut parts: Vec<Value> = Vec::new();
    let mut lines = text.split('\n').peekable();
    while let Some(line) = lines.next() {
        let (line, list) = if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            (rest, Some("bullet"))
        } else if let Some(rest) = line.find(". ").filter(|at| *at > 0 && line[..*at].bytes().all(|byte| byte.is_ascii_digit())).map(|at| &line[at + 2..]) {
            (rest, Some("ordered"))
        } else {
            (line, None)
        };
        parts_of_line(line, &named, &mut parts);
        if lines.peek().is_some() || list.is_some() {
            parts.push(match list {
                Some(list) => json!({ "text": "\n", "attributes": { "list": { "list": list } } }),
                None => json!({ "text": "\n" }),
            });
        }
    }
    json!({ "comment": parts })
}

/// One line's parts: the names first, then `code` and **bold** in what is between them.
fn parts_of_line(line: &str, named: &[&Person], parts: &mut Vec<Value>) {
    let mut rest = line;
    while !rest.is_empty() {
        let next = named.iter().filter_map(|person| rest.find(&format!("@{}", person.name)).map(|at| (at, *person))).min_by_key(|(at, person)| (*at, std::cmp::Reverse(person.name.len())));
        let Some((at, person)) = next else {
            marks_of(rest, parts);
            return;
        };
        marks_of(&rest[..at], parts);
        parts.push(json!({ "type": "tag", "user": { "id": person.id } }));
        rest = &rest[at + 1 + person.name.len()..];
    }
}

fn marks_of(text: &str, parts: &mut Vec<Value>) {
    let mut rest = text;
    while !rest.is_empty() {
        let next = [("**", "bold"), ("`", "code")]
            .into_iter()
            .filter_map(|(sign, mark)| {
                let at = rest.find(sign)?;
                let inner = &rest[at + sign.len()..];
                let end = inner.find(sign).filter(|end| *end > 0)?;
                Some((at, end, sign, mark))
            })
            .min_by_key(|(at, ..)| *at);
        let Some((at, end, sign, mark)) = next else {
            parts.push(json!({ "text": rest }));
            return;
        };
        if at > 0 {
            parts.push(json!({ "text": &rest[..at] }));
        }
        let start = at + sign.len();
        parts.push(json!({ "text": &rest[start..start + end], "attributes": { mark: true } }));
        rest = &rest[start + end + sign.len()..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A comment edited here is written back whole, whom it names named again: what Pitwall reads
    /// of its own parts is what was written.
    #[test]
    fn a_comment_comes_back_as_it_was_written() {
        let ada = Person { id: 7, name: "Ada Lo".into() };
        let ada_short = Person { id: 8, name: "Ada".into() };
        let text = "Hi @Ada Lo, see `cap` and **this**\n- one\n- two for @Ada\ndone";
        let body = body_of(text, &[ada_short.clone(), ada.clone()]);
        let mut parts = body["comment"].as_array().unwrap().clone();
        // As ClickUp answers it: the person whole.
        for part in &mut parts {
            if part["type"] == "tag" {
                let name = if part["user"]["id"] == 7 { "Ada Lo" } else { "Ada" };
                part["user"]["username"] = json!(name);
            }
        }
        let words = words_of(Some(&Value::Array(parts)), "");
        assert_eq!(words.text, text);
        assert_eq!(words.named, vec![ada, ada_short]);
        assert!(words.whole);
        assert_eq!(body_of("no one", &[Person { id: 7, name: "Ada".into() }]), json!({ "comment_markdown": "no one" }));
    }

    /// What Markdown here can't say is never offered for an edit that would drop it.
    #[test]
    fn a_mention_that_comes_back_bare_takes_its_name_from_the_plain_text() {
        let bare = json!([{ "text": "look " }, { "type": "tag" }, { "text": "" }, { "text": "now", "attributes": { "bold": true } }]);
        let read = words_of(Some(&bare), "look  now@Ada Lo");
        assert_eq!((read.text.as_str(), read.whole, read.named.len()), ("look @Ada Lo **now**", false, 0));
        let two = json!([{ "type": "tag" }, { "text": " and " }, { "type": "tag" }]);
        assert_eq!(words_of(Some(&two), " and @Ada Lo@Bob").text, "@Ada Lo and @Bob");
        // What doesn't add up names nobody.
        assert_eq!(words_of(Some(&two), " and @Ada Lo").text, "@ and @");
    }

    #[test]
    fn a_comment_with_more_than_words_is_not_whole() {
        assert!(!words_of(Some(&json!([{ "text": "look" }, { "type": "image", "text": "a.png", "image": {} }])), "").whole);
        assert!(!words_of(Some(&json!([{ "type": "tag", "text": "@Ada" }])), "").whole);
        assert!(words_of(Some(&json!([{ "text": "a" }, { "text": "\n", "attributes": { "list": "bullet" } }])), "").whole);
    }
}
