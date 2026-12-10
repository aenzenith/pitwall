//! What an address's domain alone says about its servers; nothing is fetched.

use serde::Serialize;

use super::oauth::{self, Provider};
use super::{Security, Server};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preset {
    /// "google", "microsoft" or "imap".
    pub provider: &'static str,
    pub imap: Option<Server>,
    pub smtp: Option<Server>,
    /// "appPassword" (Gmail/Yahoo/iCloud over IMAP need one) or "icloud".
    pub note: Option<&'static str>,
}

fn server(host: &str, port: u16, security: Security) -> Option<Server> {
    Some(Server { host: host.to_string(), port, security })
}

/// A domain that is `<name>.<country or generic ending>`: `outlook.com`, `hotmail.co.uk`,
/// `yahoo.com.tr`; never `live.example.com`.
pub(super) fn branded(domain: &str, names: &[&str]) -> bool {
    let Some((first, rest)) = domain.split_once('.') else { return false };
    if !names.contains(&first) {
        return false;
    }
    let labels: Vec<&str> = rest.split('.').collect();
    (1..=2).contains(&labels.len()) && labels.iter().all(|label| (2..=3).contains(&label.len()) && label.chars().all(|c| c.is_ascii_alphabetic()))
}

pub fn preset(address: &str) -> Preset {
    let domain = address.rsplit_once('@').map_or("", |(_, domain)| domain).trim().trim_end_matches('.').to_lowercase();
    let imap = |imap: Option<Server>, smtp: Option<Server>, note| Preset { provider: "imap", imap, smtp, note };
    if domain.is_empty() || domain.contains(char::is_whitespace) {
        return imap(None, None, None);
    }
    match domain.as_str() {
        "gmail.com" | "googlemail.com" => Preset {
            provider: "google",
            imap: Some(oauth::imap_server(Provider::Google)),
            smtp: Some(oauth::smtp_server(Provider::Google, address)),
            // Only when the user takes the IMAP road instead of signing in with Google.
            note: Some("appPassword"),
        },
        "msn.com" => microsoft(address),
        "icloud.com" | "me.com" | "mac.com" => imap(server("imap.mail.me.com", 993, Security::Tls), server("smtp.mail.me.com", 587, Security::Starttls), Some("icloud")),
        "ymail.com" | "rocketmail.com" => yahoo(),
        "ya.ru" => yandex(),
        _ if branded(&domain, &["outlook", "hotmail", "live"]) => microsoft(address),
        _ if branded(&domain, &["yahoo"]) => yahoo(),
        _ if branded(&domain, &["yandex"]) => yandex(),
        // A guess the add dialog lets the user change.
        _ => imap(server(&format!("mail.{domain}"), 993, Security::Tls), server(&format!("mail.{domain}"), 465, Security::Tls), None),
    }
}

fn microsoft(address: &str) -> Preset {
    Preset {
        provider: "microsoft",
        imap: Some(oauth::imap_server(Provider::Microsoft)),
        smtp: Some(oauth::smtp_server(Provider::Microsoft, address)),
        note: None,
    }
}

fn yahoo() -> Preset {
    Preset {
        provider: "imap",
        imap: server("imap.mail.yahoo.com", 993, Security::Tls),
        smtp: server("smtp.mail.yahoo.com", 465, Security::Tls),
        note: Some("appPassword"),
    }
}

fn yandex() -> Preset {
    Preset {
        provider: "imap",
        imap: server("imap.yandex.com", 993, Security::Tls),
        smtp: server("smtp.yandex.com", 465, Security::Tls),
        // Yandex lets IMAP in with an app password alone.
        note: Some("appPassword"),
    }
}
