//! A chat's stdout as NDJSON: one JSON object a line, as the chat's holder hands the lines on
//! (`core/hold.rs`, which splits what the process writes at its line breaks and cuts a line past
//! its cap). Blank lines and lines that don't start with `{` (`[SandboxDebug]` and the like) are
//! skipped; a line that starts with `{` and doesn't parse, or one the holder cut, ends the read
//! with what went wrong, so the tab says so instead of waiting on a process whose wire is lost.

use serde_json::Value;

/// How a read ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// The process closed its stdout.
    Eof,
    /// A line reached the holder's cap (`pitwall_hold::wire::LINE_CAP`): nothing more of it was
    /// held.
    TooLong,
    /// A line that starts with `{` doesn't parse.
    Broken,
    /// The pipe failed.
    Failed,
}

/// One line, without its line break (`cut`: the holder cut it at its cap): the object it holds,
/// none for a line skipped, or how the read ends.
pub fn line(bytes: &[u8], cut: bool) -> Result<Option<Value>, End> {
    if cut {
        return Err(End::TooLong);
    }
    let start = bytes.iter().position(|byte| !byte.is_ascii_whitespace());
    let Some(start) = start.filter(|&start| bytes[start] == b'{') else {
        return Ok(None);
    };
    match serde_json::from_slice::<Value>(&bytes[start..]) {
        Ok(value) if value.is_object() => Ok(Some(value)),
        _ => Err(End::Broken),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Test 6: a line the holder cut ends the read instead of growing; lines that aren't objects
    /// are skipped; a broken `{` line ends it with an error (a silent hang otherwise).
    #[test]
    fn a_wire_that_cant_be_read_ends_the_chat() {
        let mut seen = Vec::new();
        let mut end = End::Eof;
        for text in ["", "[SandboxDebug] hello", "  ", "{\"type\":\"a\"}", "not json", "{\"type\":\"b\"}"] {
            match line(text.as_bytes(), false) {
                Ok(Some(value)) => seen.push(value["type"].as_str().unwrap().to_string()),
                Ok(None) => {}
                Err(error) => end = error,
            }
        }
        assert_eq!((seen, end), (vec!["a".to_string(), "b".to_string()], End::Eof));

        assert_eq!(line(b"{\"type\": broken", false), Err(End::Broken));
        assert_eq!(line(b"[1]", false), Ok(None));
        assert_eq!(line(b"{\"type\":\"a\"}", true), Err(End::TooLong), "a cut line is never read as whole");
    }
}
