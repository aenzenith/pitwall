//! An app's card (`cardsV2`) as it is read here: its words, pictures' addresses and links. Its
//! buttons that act on the app are left out: Google gives another program no way to press them.

use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Part {
    Title { text: String, sub: String },
    Text { text: String },
    /// A line with a small word over and under it.
    Row { label: String, text: String, note: String, link: Option<String> },
    Link { text: String, url: String },
    Picture { url: String, alt: String },
    Rule,
}

/// The parts one message's cards hand over at most.
const MOST: usize = 60;

/// A card's text, whose markup is a small HTML: tags off, `<br>` a new line, entities undone.
fn plain(value: Option<&Value>) -> String {
    let text = value.and_then(Value::as_str).unwrap_or_default();
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let Some(end) = rest[at..].find('>') else {
            out.push_str(&rest[at..]);
            rest = "";
            break;
        };
        if rest[at + 1..at + end].trim_start_matches('/').to_ascii_lowercase().starts_with("br") {
            out.push('\n');
        }
        rest = &rest[at + end + 1..];
    }
    out.push_str(rest);
    out.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&nbsp;", " ").replace("&amp;", "&").trim().to_string()
}

/// A web address a button or a line opens; an action of the app's is none.
fn link(on_click: Option<&Value>) -> Option<String> {
    let url = on_click?.pointer("/openLink/url")?.as_str()?;
    url.starts_with("https://").then(|| url.to_string())
}

fn widget(widget: &Value, parts: &mut Vec<Part>) {
    if let Some(text) = widget.get("textParagraph") {
        parts.push(Part::Text { text: plain(text.get("text")) });
    }
    if let Some(row) = widget.get("decoratedText") {
        parts.push(Part::Row { label: plain(row.get("topLabel")), text: plain(row.get("text")), note: plain(row.get("bottomLabel")), link: link(row.get("onClick")).or_else(|| link(row.pointer("/button/onClick"))) });
    }
    if let Some(image) = widget.get("image") {
        if let Some(url) = image.get("imageUrl").and_then(Value::as_str).filter(|url| url.starts_with("https://")) {
            parts.push(Part::Picture { url: url.to_string(), alt: plain(image.get("altText")) });
        }
    }
    for button in widget.pointer("/buttonList/buttons").and_then(Value::as_array).into_iter().flatten() {
        if let Some(url) = link(button.get("onClick")) {
            let text = plain(button.get("text"));
            parts.push(Part::Link { text: if text.is_empty() { plain(button.get("altText")) } else { text }, url });
        }
    }
    if widget.get("divider").is_some() {
        parts.push(Part::Rule);
    }
    for column in widget.pointer("/columns/columnItems").and_then(Value::as_array).into_iter().flatten() {
        for inner in column.get("widgets").and_then(Value::as_array).into_iter().flatten() {
            self::widget(inner, parts);
        }
    }
}

pub fn read(cards: &[Value]) -> Vec<Part> {
    let mut parts = Vec::new();
    for card in cards {
        let card = card.get("card").unwrap_or(card);
        if let Some(header) = card.get("header") {
            parts.push(Part::Title { text: plain(header.get("title")), sub: plain(header.get("subtitle")) });
        }
        for section in card.get("sections").and_then(Value::as_array).into_iter().flatten() {
            if section.get("header").is_some() {
                parts.push(Part::Title { text: plain(section.get("header")), sub: String::new() });
            }
            for one in section.get("widgets").and_then(Value::as_array).into_iter().flatten() {
                widget(one, &mut parts);
            }
        }
    }
    parts.retain(|part| !matches!(part, Part::Text { text } | Part::Title { text, .. } if text.is_empty()));
    parts.truncate(MOST);
    parts
}
