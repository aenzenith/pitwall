//! The pairing QR: `pitwall:` and base64url of a small JSON. It carries the Mac's static public
//! key and a one-time secret; whoever photographs it within its two minutes can start a pairing,
//! which is why the user still compares six digits on both screens before the Mac says yes.

use base64::Engine;
use serde::{Deserialize, Serialize};

pub const PREFIX: &str = "pitwall:";
/// How long a QR's secret is good for.
pub const VALID_SECS: u64 = 120;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Qr {
    pub v: u32,
    /// The Mac's name, as Pitwall shows it.
    pub mac: String,
    /// The Mac's static X25519 public key, base64.
    pub key: String,
    /// The one-time secret, base64 of 32 bytes.
    pub psk: String,
    /// The pairing's id.
    pub pair: String,
    pub port: u16,
    /// Addresses the phone may reach the Mac at: its LAN ones and its Tailscale one.
    pub hosts: Vec<String>,
    /// When the secret stops being good, in seconds since the epoch.
    pub exp: u64,
}

impl Qr {
    pub fn encode(&self) -> String {
        let json = serde_json::to_vec(self).unwrap_or_default();
        format!("{PREFIX}{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(json))
    }

    /// The QR read back, refused when it isn't one of ours or its keys aren't 32 bytes.
    pub fn decode(text: &str) -> Option<Qr> {
        let body = text.trim().strip_prefix(PREFIX)?;
        let json = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(body).ok()?;
        let qr: Qr = serde_json::from_slice(&json).ok()?;
        (qr.v == 1 && qr.key().is_some() && qr.psk().is_some() && !qr.hosts.is_empty() && qr.hosts.len() <= 8).then_some(qr)
    }

    pub fn key(&self) -> Option<[u8; 32]> {
        crate::unb64(&self.key)?.try_into().ok()
    }

    pub fn psk(&self) -> Option<[u8; 32]> {
        crate::unb64(&self.psk)?.try_into().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_refusals() {
        let qr = Qr { v: 1, mac: "Mac".into(), key: crate::b64(&[1u8; 32]), psk: crate::b64(&[2u8; 32]), pair: "p".into(), port: 47631, hosts: vec!["192.168.1.2".into()], exp: 10 };
        assert_eq!(Qr::decode(&qr.encode()), Some(qr.clone()));
        assert_eq!(Qr::decode("https://example.com"), None);
        let short = Qr { key: crate::b64(&[1u8; 31]), ..qr };
        assert_eq!(Qr::decode(&short.encode()), None);
    }
}
