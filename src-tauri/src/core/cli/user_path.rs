//! One folder on and off the user's `Path` in the Windows registry (`HKCU\Environment`), as its
//! value is written there. Everything else in it is the user's and stays to the letter: other
//! folders and their order, `%NAME%`s, quotes, empty entries, what ends it. Plain text work, so
//! that it is tested on every system.

const SEPARATOR: u16 = b';' as u16;

/// Windows takes no longer an environment variable.
const VALUE_MAX: usize = 32_000;

/// The value without the zeros that end it, and those.
fn body(value: &[u16]) -> (&[u16], &[u16]) {
    let end = value.iter().rposition(|unit| *unit != 0).map_or(0, |last| last + 1);
    value.split_at(end)
}

/// A folder as two are compared: Windows' names in any letter case, with or without quotes around
/// them and a separator at the end.
fn plain(folder: &[u16]) -> String {
    String::from_utf16_lossy(folder).trim().trim_matches('"').trim_end_matches(['\\', '/']).to_lowercase()
}

/// Whether `folder` is one of the value's own.
pub(super) fn has(value: &[u16], folder: &str) -> bool {
    let folder = plain(&folder.encode_utf16().collect::<Vec<_>>());
    body(value).0.split(|unit| *unit == SEPARATOR).any(|entry| plain(entry) == folder)
}

/// The value with `folder` after everything in it. None when it can't be put there as a folder:
/// its name would be read as something else, the value isn't plain text, or it would be too long.
pub(super) fn with(value: &[u16], folder: &str) -> Option<Vec<u16>> {
    let (body, end) = body(value);
    if folder.is_empty() || folder.contains([';', '"', '%', '\0']) || body.contains(&0) {
        return None;
    }
    let mut new = body.to_vec();
    let closed = body.last() == Some(&SEPARATOR);
    if !body.is_empty() && !closed {
        new.push(SEPARATOR);
    }
    new.extend(folder.encode_utf16());
    if closed {
        new.push(SEPARATOR);
    }
    if end.is_empty() {
        new.push(0);
    }
    new.extend(end);
    (new.len() <= VALUE_MAX).then_some(new)
}

/// The value without `folder`, each time it is there, and one separator with it. The value `with`
/// made is what it was before.
pub(super) fn without(value: &[u16], folder: &str) -> Vec<u16> {
    let folder = plain(&folder.encode_utf16().collect::<Vec<_>>());
    let (body, end) = body(value);
    let mut entries: Vec<&[u16]> = body.split(|unit| *unit == SEPARATOR).collect();
    entries.retain(|entry| plain(entry) != folder);
    let mut new = entries.join(&SEPARATOR);
    new.extend(end);
    new
}

#[cfg(test)]
mod tests {
    use super::*;

    const OURS: &str = r"C:\Users\Ayşe Gül\AppData\Local\Pitwall\cli";

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    /// A lost or rewritten entry breaks the user's other programs without a word: whatever the
    /// value holds, our folder goes in after it and comes out leaving it as it was.
    #[test]
    fn our_folder_comes_and_goes_and_the_rest_stays_to_the_letter() {
        for before in [
            "\0",
            "C:\\Tools\0",
            "C:\\Tools;\0",
            "C:\\Tools;;%USERPROFILE%\\bin; D:\\Ş ;\0",
            "\"C:\\a b\";%JAVA_HOME%\\bin\0",
            ";C:\\Tools\0",
            ";\0",
            "C:\\Tools\0\0",
            "C:\\Pitwall\\cli;C:\\Users\\Ayşe Gül\\AppData\\Local\\Pitwall\0",
        ] {
            let value = wide(before);
            assert!(!has(&value, OURS), "{before:?}");
            let on = with(&value, OURS).unwrap();
            assert!(has(&on, OURS), "{before:?}");
            assert!(String::from_utf16(&on).unwrap().starts_with(before.trim_end_matches('\0')), "{before:?}");
            assert_eq!(on.last(), Some(&0));
            assert_eq!(without(&on, OURS), value, "{before:?}");
        }
        // No zero at its end, as some programs write it: one is put there.
        assert_eq!(with(&wide("C:\\Tools"), "D:\\x"), Some(wide("C:\\Tools;D:\\x\0")));
    }

    #[test]
    fn it_goes_from_wherever_the_user_moved_it_and_however_it_is_written() {
        let value = wide(&format!("C:\\a;\"{}\\\";%B%;{};C:\\c\0", OURS.to_uppercase(), OURS.to_lowercase()));
        assert_eq!(without(&value, OURS), wide("C:\\a;%B%;C:\\c\0"));
        assert_eq!(without(&wide(&format!("{OURS};C:\\a\0")), OURS), wide("C:\\a\0"));
        // Nothing of ours in it: the very same value.
        let other = wide("C:\\a;;C:\\b;\0");
        assert_eq!(without(&other, OURS), other);
    }

    #[test]
    fn a_folder_or_a_value_that_would_be_misread_is_refused() {
        for folder in ["", "C:\\a;b", "C:\\%x%", "C:\\\"a"] {
            assert_eq!(with(&wide("C:\\Tools\0"), folder), None, "{folder:?}");
        }
        assert_eq!(with(&wide("C:\\a\0C:\\b\0"), OURS), None);
        assert_eq!(with(&vec![b'a' as u16; VALUE_MAX], OURS), None);
    }
}
