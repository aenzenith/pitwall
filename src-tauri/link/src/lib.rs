//! What Pitwall's phone door (`src-tauri/src/core/phone/`) and the phone app
//! (`~/projects/pitwall-mobile`) agree on: the Noise handshakes and the framing over them
//! (`noise`, `wire`), the bytes an act's signature covers (`act`), the pairing QR (`qr`), which
//! verb needs which right (`rights`) and the phone's view of the Mac (`view`). Both ends build on
//! this crate, so a change here is a change of protocol: `PROTO` goes up with one that an older
//! end can't read.

pub mod act;
pub mod noise;
pub mod qr;
pub mod rights;
pub mod view;
pub mod wire;

/// The protocol's version, said by both ends in `hello`.
pub const PROTO: u32 = 1;
/// The door's port on the Mac, unless Settings › Telefon gives another.
pub const PORT: u16 = 47631;
/// Mixed into every handshake, so that no other Noise protocol's messages pass for ours.
pub const PROLOGUE: &[u8] = b"pitwall-phone/1";
/// The news line's own prologue (`noise::MODE_NEWS`), so that its handshake never passes for a
/// daily one, nor a daily one for it.
pub const NEWS_PROLOGUE: &[u8] = b"pitwall-phone/1/news";

/// What can go wrong on a link, in words neither end shows the user as they are.
#[derive(Debug)]
pub enum LinkError {
    Io(std::io::Error),
    Noise(snow::Error),
    Json(serde_json::Error),
    /// A message over `wire::MAX_MESSAGE`, or a frame that can't be one.
    TooBig,
    /// What came isn't what this step of the protocol expects.
    Bad(&'static str),
}

impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LinkError::Io(error) => write!(f, "io: {error}"),
            LinkError::Noise(error) => write!(f, "noise: {error}"),
            LinkError::Json(error) => write!(f, "json: {error}"),
            LinkError::TooBig => write!(f, "message too big"),
            LinkError::Bad(what) => write!(f, "bad: {what}"),
        }
    }
}

impl std::error::Error for LinkError {}

impl From<std::io::Error> for LinkError {
    fn from(error: std::io::Error) -> Self {
        LinkError::Io(error)
    }
}

impl From<snow::Error> for LinkError {
    fn from(error: snow::Error) -> Self {
        LinkError::Noise(error)
    }
}

impl From<serde_json::Error> for LinkError {
    fn from(error: serde_json::Error) -> Self {
        LinkError::Json(error)
    }
}

pub type Result<T> = std::result::Result<T, LinkError>;

/// Base64 as both ends write it: standard alphabet with padding.
pub fn b64(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// Base64 read back, `None` for anything that isn't.
pub fn unb64(text: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(text.trim()).ok()
}

/// 32 random bytes from the system's generator.
pub fn random32() -> [u8; 32] {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("the system's random generator");
    bytes
}

/// Lowercase hex.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
