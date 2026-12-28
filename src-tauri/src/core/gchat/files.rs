//! Files: those picked, dropped or pasted for a message, held in memory until it goes; the
//! pictures of messages and people, held within a bound; and an attachment read for the place the
//! user picked. The access token goes to Google's API hosts alone (`Api`): a picture's own address
//! is asked without it, and only on Google's known picture hosts.

use base64::Engine;

use super::*;
use crate::gchat::api::FILE_BYTES;

/// Files are let go this long after the box last said it holds them.
const HELD_FOR: Duration = Duration::from_secs(60 * 60);
/// Pictures kept, together, and one shown at most.
const PICTURES_MOST: usize = 64 * 1024 * 1024;
const PICTURE_MOST: u64 = 25 * 1024 * 1024;
/// Every file held together.
const HELD_MOST: u64 = 2 * FILE_BYTES;

/// Where Google keeps faces, company emojis and the GIFs it hands out.
const HOSTS: [&str; 5] = ["googleusercontent.com", "ggpht.com", "gstatic.com", "media.tenor.com", "c.tenor.com"];

/// What came of the files picked: those held for the message, and the names of those left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Taken {
    pub held: Vec<HeldView>,
    pub left: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldView {
    pub token: String,
    pub name: String,
    pub kind: String,
    pub size: usize,
}

struct HeldFile {
    name: String,
    kind: String,
    bytes: Arc<Vec<u8>>,
    at: Instant,
}

#[derive(Default)]
pub(super) struct Files {
    held: HashMap<String, HeldFile>,
    /// Pictures as `data:` addresses, the latest last; an empty one couldn't be had.
    pictures: VecDeque<(String, String)>,
    /// The last file saved, for "Show in Finder".
    saved: Option<PathBuf>,
}

impl Files {
    pub fn held(&self, token: &str) -> Option<(String, String, Arc<Vec<u8>>)> {
        self.held.get(token).map(|file| (file.name.clone(), file.kind.clone(), Arc::clone(&file.bytes)))
    }

    pub fn sweep(&mut self) {
        self.held.retain(|_, file| file.at.elapsed() < HELD_FOR);
    }

    fn room(&self) -> u64 {
        HELD_MOST.saturating_sub(self.held.values().map(|file| file.bytes.len() as u64).sum())
    }

    fn put(&mut self, name: &str, kind: String, bytes: Vec<u8>) -> HeldView {
        self.hold(crate::mail::names::safe_file_name(name), kind, Arc::new(bytes))
    }

    pub fn hold(&mut self, name: String, kind: String, bytes: Arc<Vec<u8>>) -> HeldView {
        let token = crate::start::new_uuid();
        let view = HeldView { token: token.clone(), name: name.clone(), kind: kind.clone(), size: bytes.len() };
        self.held.insert(token, HeldFile { name, kind, bytes, at: Instant::now() });
        view
    }

    pub fn let_go(&mut self, token: &str) {
        self.held.remove(token);
    }

    fn picture(&self, key: &str) -> Option<String> {
        self.pictures.iter().find(|(known, _)| known == key).map(|(_, data)| data.clone())
    }

    fn keep_picture(&mut self, key: String, data: String) {
        self.pictures.retain(|(known, _)| *known != key);
        self.pictures.push_back((key, data));
        while self.pictures.iter().map(|(key, data)| key.len() + data.len()).sum::<usize>() > PICTURES_MOST {
            self.pictures.pop_front();
        }
    }
}

/// What a file is, told by its name.
pub(super) fn kind_of(name: &str) -> &'static str {
    let extension = name.rsplit_once('.').map(|(_, extension)| extension.to_ascii_lowercase()).unwrap_or_default();
    match extension.as_str() {
        "avif" => "image/avif",
        "heic" => "image/heic",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        _ => crate::core::mail::mime_of(name),
    }
}

/// A picture the page may draw, by its own first bytes: what the file says of itself isn't
/// believed.
fn picture_kind(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        [b'B', b'M', ..] => Some("image/bmp"),
        [_, _, _, _, b'f', b't', b'y', b'p', b'a', b'v', b'i', b'f' | b's', ..] => Some("image/avif"),
        _ => None,
    }
}

/// `url` when it is on one of Google's own picture hosts.
fn google_picture(url: &str) -> bool {
    let Some(host) = url.strip_prefix("https://").and_then(|rest| rest.split(['/', '?', '#']).next()) else { return false };
    HOSTS.iter().any(|known| host == *known || host.strip_suffix(known).is_some_and(|before| before.ends_with('.') && !before.contains(['@', ':', '\\'])))
}

impl Core {
    /// Files the user picked, read into memory for a message; one too big, or that can't be read,
    /// is named and holds none of the others back.
    pub fn gchat_attach(&self, paths: Vec<PathBuf>) -> Taken {
        let mut taken = Taken::default();
        for path in paths {
            let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            let fits = std::fs::metadata(&path).is_ok_and(|about| about.is_file() && about.len() <= FILE_BYTES.min(locked(&self.gchat.files).room()));
            match fits.then(|| crate::files::read_regular(&path, FILE_BYTES)).flatten() {
                Some(bytes) => taken.held.push(locked(&self.gchat.files).put(&name, kind_of(&name).into(), bytes)),
                None => taken.left.push(name),
            }
        }
        taken
    }

    /// A file the page was handed (pasted, or dropped on it).
    pub fn gchat_attach_bytes(&self, name: &str, data: &str) -> Result<HeldView, Problem> {
        if data.len() as u64 / 4 * 3 > FILE_BYTES {
            return Err(Problem::TooBig);
        }
        let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| Problem::Refused)?;
        let mut files = locked(&self.gchat.files);
        if bytes.is_empty() {
            return Err(Problem::Refused);
        }
        if bytes.len() as u64 > files.room() {
            return Err(Problem::TooBig);
        }
        let kind = picture_kind(&bytes).unwrap_or_else(|| kind_of(name));
        Ok(files.put(name, kind.into(), bytes))
    }

    /// The box still holds these; the others it named go.
    pub fn gchat_attach_keep(&self, tokens: &[String]) {
        for file in locked(&self.gchat.files).held.iter_mut().filter(|(token, _)| tokens.contains(token)).map(|(_, file)| file) {
            file.at = Instant::now();
        }
    }

    pub fn gchat_attach_drop(&self, token: &str) {
        locked(&self.gchat.files).let_go(token);
    }

    /// The picture of a file held for a message, small enough to show.
    pub fn gchat_attach_picture(&self, token: &str) -> Option<String> {
        let (_, _, bytes) = locked(&self.gchat.files).held(token)?;
        picture_url(&bytes)
    }

    fn gchat_file(&self, message: &str, index: usize) -> Result<FileView, Problem> {
        let file = self.gchat_message(message)?.files.get(index).cloned().ok_or(Problem::NotFound)?;
        if file.resource.is_empty() { Err(Problem::Refused) } else { Ok(file) }
    }

    /// A message's picture, as the page draws it.
    pub fn gchat_media(&self, message: &str, index: usize) -> Result<String, Problem> {
        let key = format!("{message}#{index}");
        if let Some(data) = locked(&self.gchat.files).picture(&key) {
            return if data.is_empty() { Err(Problem::Refused) } else { Ok(data) };
        }
        let file = self.gchat_file(message, index)?;
        let turn = self.gchat_turn();
        let (bytes, _) = self.gchat_ask(|api| api.download(&file.resource, PICTURE_MOST))?;
        let data = picture_kind(&bytes).map(|kind| data_url(kind, &bytes)).unwrap_or_default();
        if turn == self.gchat_turn() {
            locked(&self.gchat.files).keep_picture(key, data.clone());
        }
        if data.is_empty() { Err(Problem::Refused) } else { Ok(data) }
    }

    /// The name an attachment is offered to be saved under.
    pub fn gchat_file_name(&self, message: &str, index: usize) -> Result<String, Problem> {
        Ok(crate::mail::names::safe_file_name(&self.gchat_file(message, index)?.name))
    }

    /// An attachment written where the user picked in the save dialog.
    pub fn gchat_file_save(&self, message: &str, index: usize, to: &std::path::Path) -> Result<(), Problem> {
        let file = self.gchat_file(message, index)?;
        let (bytes, _) = self.gchat_ask(|api| api.download(&file.resource, FILE_BYTES))?;
        std::fs::write(to, bytes).map_err(|_| Problem::Denied)?;
        locked(&self.gchat.files).saved = Some(to.to_path_buf());
        Ok(())
    }

    /// The file saved last, for "Show in Finder"; memory only.
    pub fn gchat_saved(&self) -> Option<PathBuf> {
        locked(&self.gchat.files).saved.clone()
    }

    /// Someone's face.
    pub fn gchat_photo(&self, user: &str) -> Option<String> {
        let url = locked(&self.gchat.state).people.get(user).map(|known| known.photo.clone())?;
        self.gchat_picture_at(&url)
    }

    /// A GIF of a message's, by its place among the message's links.
    pub fn gchat_gif(&self, message: &str, index: usize) -> Option<String> {
        let msg = self.gchat_message(message).ok()?;
        let link = msg.links.get(index).filter(|link| link.kind == "gif")?;
        self.gchat_picture_at(&link.url)
    }

    /// A picture at one of Google's own addresses, none of the user's sent with it.
    pub(super) fn gchat_picture_at(&self, url: &str) -> Option<String> {
        if !google_picture(url) {
            return None;
        }
        if let Some(data) = locked(&self.gchat.files).picture(url) {
            return Some(data).filter(|data| !data.is_empty());
        }
        let came = crate::mail::images::fetch(url);
        // One that may be there the next time isn't kept as gone.
        if matches!(came, Err(crate::mail::Problem::Offline | crate::mail::Problem::Timeout | crate::mail::Problem::Server)) {
            return None;
        }
        let data = came.ok().filter(|data| !data.starts_with("data:image/svg")).unwrap_or_default();
        locked(&self.gchat.files).keep_picture(url.into(), data.clone());
        Some(data).filter(|data| !data.is_empty())
    }
}

/// `bytes` as the page draws them, when they are a picture small enough.
pub(super) fn picture_url(bytes: &[u8]) -> Option<String> {
    picture_kind(bytes).filter(|_| bytes.len() as u64 <= PICTURE_MOST).map(|kind| data_url(kind, bytes))
}

fn data_url(kind: &str, bytes: &[u8]) -> String {
    format!("data:{kind};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The addresses come with messages and people: only Google's own picture hosts are asked.
    #[test]
    fn a_picture_is_asked_of_googles_hosts_alone() {
        assert!(google_picture("https://lh3.googleusercontent.com/a/x") && google_picture("https://media.tenor.com/x.gif"));
        for url in ["http://lh3.googleusercontent.com/a", "https://evilgoogleusercontent.com/a", "https://lh3.googleusercontent.com.evil.io/a", "https://x@evil.io/.googleusercontent.com", "https://evil.io/lh3.googleusercontent.com", "https://a:b@lh3.googleusercontent.com/a"] {
            assert!(!google_picture(url), "{url}");
        }
    }
}
