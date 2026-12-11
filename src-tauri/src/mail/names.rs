//! A file name a message gives, made safe to save: no folder, no `..`, no control character, no
//! name Windows reserves, at most 255 bytes, never empty.

/// What a name becomes when nothing of it is left.
const FALLBACK: &str = "attachment";
/// The most a name may take, in bytes (APFS, ext4 and NTFS all stop near it).
pub const MOST: usize = 255;
/// An extension longer than this is no extension worth keeping when a name is cut.
const EXTENSION_MOST: usize = 32;

/// Names Windows keeps for its devices, with or without an extension.
const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "COM0", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "COM¹", "COM²", "COM³", "LPT0", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9", "LPT¹",
    "LPT²", "LPT³",
];

/// Characters that turn text around (a name that reads `…txt.exe` backwards).
fn bidi(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

pub fn safe_file_name(name: &str) -> String {
    // Of whatever path it names, its last part only.
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = last
        .chars()
        .filter(|c| !c.is_control() && !bidi(*c))
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') { '_' } else { c })
        .collect();
    // Leading dots hide a file (or make `..`); Windows drops trailing dots and spaces.
    let mut out = clean.trim_matches(|c: char| c == '.' || c.is_whitespace()).to_string();
    if out.is_empty() {
        out = FALLBACK.to_string();
    }
    let stem = out.split('.').next().unwrap_or("").trim_end().to_uppercase();
    if RESERVED.contains(&stem.as_str()) {
        out.insert(0, '_');
    }
    if out.len() > MOST {
        out = shorten(&out);
    }
    out
}

/// Cut to `MOST` bytes on a character's edge, the extension kept when it is short.
fn shorten(name: &str) -> String {
    let extension = name.rfind('.').filter(|at| *at > 0 && name.len() - at <= EXTENSION_MOST).map(|at| &name[at..]).unwrap_or("");
    let room = MOST - extension.len();
    let stem = &name[..name.len() - extension.len()];
    let mut end = room.min(stem.len());
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    let stem = stem[..end].trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    let stem = if stem.is_empty() { FALLBACK } else { stem };
    format!("{stem}{extension}")
}

#[cfg(test)]
mod tests {
    use super::safe_file_name;

    #[test]
    fn a_name_never_leaves_the_folder_it_is_saved_in() {
        assert_eq!(safe_file_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_file_name("/etc/passwd"), "passwd");
        assert_eq!(safe_file_name("C:\\Windows\\System32\\cmd.exe"), "cmd.exe");
        assert_eq!(safe_file_name("..\\..\\x.bat"), "x.bat");
        assert_eq!(safe_file_name(".."), "attachment");
        assert_eq!(safe_file_name("dir/"), "attachment");
        assert_eq!(safe_file_name(""), "attachment");
        assert_eq!(safe_file_name(".bashrc"), "bashrc");
        assert_eq!(safe_file_name("C:report.pdf"), "C_report.pdf");
        assert_eq!(safe_file_name("a\u{0}b\nc\r.txt"), "abc.txt");
        assert_eq!(safe_file_name("invoice\u{202E}fdp.exe"), "invoicefdp.exe");
        assert_eq!(safe_file_name("con.txt"), "_con.txt");
        assert_eq!(safe_file_name("LPT1"), "_LPT1");
        assert_eq!(safe_file_name("report. "), "report");
        assert_eq!(safe_file_name("Rapor Şubat.pdf"), "Rapor Şubat.pdf");

        let long = format!("{}.pdf", "ğ".repeat(300));
        let cut = safe_file_name(&long);
        assert!(cut.len() <= 255 && cut.ends_with(".pdf") && cut.starts_with('ğ'));
        let bare = "x".repeat(400);
        assert_eq!(safe_file_name(&bare).len(), 255);
    }
}
