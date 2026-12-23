//! Which project a message belongs to: the user's rules and conversation bonds, nothing by itself
//! (`docs/MAIL.md` §1).

use serde::{Deserialize, Serialize};

use super::bonds::Bonds;
use super::{Header, Problem};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RuleKind {
    From,
    To,
    Domain,
    Subject,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub kind: RuleKind,
    pub value: String,
}

/// Mail domains anyone can have an address on: a `domain` rule on one would bind strangers.
const PUBLIC: &[&str] = &[
    "gmail.com", "googlemail.com", "outlook.com", "hotmail.com", "hotmail.com.tr", "live.com", "msn.com", "icloud.com", "me.com",
    "mac.com", "yahoo.com", "ymail.com", "yandex.com", "yandex.ru", "proton.me", "protonmail.com", "aol.com", "gmx.com", "gmx.de",
    "gmx.net", "mail.com", "zoho.com",
];

/// The longest value a rule takes.
const VALUE_MOST: usize = 254;

fn public(domain: &str) -> bool {
    PUBLIC.iter().any(|each| domain == *each || domain.strip_suffix(each).is_some_and(|head| head.ends_with('.')))
}

/// A host name: two labels at least, each of letters (any script), digits and inner hyphens.
fn domain_like(domain: &str, underscore: bool) -> bool {
    let labels: Vec<&str> = domain.split('.').collect();
    labels.len() >= 2
        && labels.iter().all(|label| {
            !label.is_empty()
                && label.chars().count() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_alphanumeric() || c == '-' || (underscore && c == '_'))
        })
}

fn address_like(address: &str) -> bool {
    let Some((local, domain)) = address.rsplit_once('@') else { return false };
    !local.is_empty() && !local.chars().any(|c| c.is_whitespace() || "<>()[],;:\"@\\".contains(c)) && domain_like(domain, false)
}

/// A rule as kept: trimmed, lower case for addresses and domains; a public mail domain, an empty
/// value or one that isn't an address/domain is `Refused`.
pub fn valid(rule: &Rule) -> Result<Rule, Problem> {
    let value = rule.value.trim();
    if value.is_empty() || value.len() > VALUE_MOST || value.chars().any(char::is_control) {
        return Err(Problem::Refused);
    }
    let value = match rule.kind {
        RuleKind::From => {
            let address = value.to_lowercase();
            address_like(&address).then_some(address)
        }
        RuleKind::Domain => {
            let domain = value.trim_start_matches('@').trim_start_matches("*.").trim_end_matches('.').to_lowercase();
            (domain_like(&domain, false) && !public(&domain)).then_some(domain)
        }
        // A recipient's address, or a list's id (`dev.lists.example.org`, as its List-Id has it).
        RuleKind::To => {
            let to = value.trim_start_matches('<').trim_end_matches('>').trim().to_lowercase();
            let fits = if to.contains('@') { address_like(&to) } else { domain_like(&to, true) };
            fits.then_some(to)
        }
        RuleKind::Subject => Some(value.split_whitespace().collect::<Vec<_>>().join(" ")),
    };
    value.map(|value| Rule { kind: rule.kind, value }).ok_or(Problem::Refused)
}

/// Why a message is bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Why {
    Thread,
    From,
    To,
    Domain,
    Subject,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Bind {
    None,
    One { path: String, why: Why },
    /// Two or more projects tie at the best level.
    Clash(Vec<String>),
}

/// Whether `word` stands in `text` as a whole word (or words), in any case and any script.
fn whole_word(text: &str, word: &str) -> bool {
    let text = text.to_lowercase();
    let word = word.to_lowercase();
    if word.is_empty() {
        return false;
    }
    let inside = |c: char| c.is_alphanumeric() || c == '_';
    let starts_inside = word.chars().next().is_some_and(inside);
    let ends_inside = word.chars().next_back().is_some_and(inside);
    text.match_indices(&word).any(|(at, found)| {
        let before = text[..at].chars().next_back();
        let after = text[at + found.len()..].chars().next();
        !(starts_inside && before.is_some_and(inside)) && !(ends_inside && after.is_some_and(inside))
    })
}

fn domain_of(address: &str) -> Option<String> {
    address.rsplit_once('@').map(|(_, domain)| domain.trim().trim_end_matches('.').to_lowercase())
}

/// Whether `rule` binds `header`: the one word on it, for a bond made and one taken away.
pub(crate) fn matches(header: &Header, rule: &Rule) -> bool {
    let value = rule.value.trim().to_lowercase();
    if value.is_empty() {
        return false;
    }
    match rule.kind {
        RuleKind::From => header.from.address.trim().to_lowercase() == value,
        RuleKind::To => {
            header.to.iter().chain(&header.cc).any(|each| each.address.trim().to_lowercase() == value)
                || header.list_id.as_deref().is_some_and(|list| list.trim().trim_start_matches('<').trim_end_matches('>').to_lowercase() == value)
        }
        RuleKind::Domain => domain_of(&header.from.address).is_some_and(|domain| domain == value || domain.strip_suffix(&value).is_some_and(|head| head.ends_with('.'))),
        RuleKind::Subject => whole_word(&header.subject, rule.value.trim()),
    }
}

/// The binding of a message: its conversation's bond first, then the most specific rule
/// (from > to > domain > subject). `rules` pairs each rule with its project's path.
pub fn bind(header: &Header, bonds: &Bonds, rules: &[(String, Rule)]) -> Bind {
    if let Some(path) = bonds.find(header) {
        return Bind::One { path: path.to_string(), why: Why::Thread };
    }
    for (kind, why) in [(RuleKind::From, Why::From), (RuleKind::To, Why::To), (RuleKind::Domain, Why::Domain), (RuleKind::Subject, Why::Subject)] {
        let mut paths: Vec<&str> = rules.iter().filter(|(_, rule)| rule.kind == kind && matches(header, rule)).map(|(path, _)| path.as_str()).collect();
        paths.sort_unstable();
        paths.dedup();
        match paths.as_slice() {
            [] => continue,
            [path] => return Bind::One { path: path.to_string(), why },
            many => return Bind::Clash(many.iter().map(|path| path.to_string()).collect()),
        }
    }
    Bind::None
}
