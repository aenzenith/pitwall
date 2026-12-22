//! How both ends of a line to the running app talk (the radio's, `mcp.rs`, and the command
//! line's, `cli.rs`): JSON, a message a line, over a port on 127.0.0.1, once each end showed the
//! other its secret. Shared with the `pitwall` command's own program on Windows (`command/`), so
//! nothing here needs the rest of the app.

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// The longest line either end reads: a card's note fits many times over.
pub(crate) const LINE_MAX: usize = 256 * 1024;
/// The app is there or it isn't: a local port answers at once.
const CONNECT_LIMIT: Duration = Duration::from_secs(2);
const GREETING_LIMIT: Duration = Duration::from_secs(5);

/// This end's first line: that it can read the endpoint's file.
#[derive(Serialize, Deserialize)]
pub(crate) struct Hello {
    /// `ENDPOINT_VERSION` as this end has it; none counts as another.
    #[serde(default)]
    pub v: u32,
    pub key: String,
}

/// The app's line back: that it wrote that file.
#[derive(Serialize, Deserialize)]
pub(crate) struct Welcome {
    pub answer: String,
}

/// Whether two secrets are the same, in the same time whatever they hold.
pub(crate) fn same_secret(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |differs, (x, y)| differs | (x ^ y)) == 0
}

/// One line of `reader`, without its end; `None` at the end of the stream. A line longer than
/// `LINE_MAX` (what is left of it is skipped) or one that isn't UTF-8 is an error.
pub(crate) fn read_line(reader: &mut impl BufRead) -> std::io::Result<Option<String>> {
    let mut line = Vec::new();
    if reader.by_ref().take(LINE_MAX as u64 + 1).read_until(b'\n', &mut line)? == 0 {
        return Ok(None);
    }

    if line.len() > LINE_MAX && line.last() != Some(&b'\n') {
        loop {
            let rest = reader.fill_buf()?;
            let (skip, done) = match rest.iter().position(|byte| *byte == b'\n') {
                Some(at) => (at + 1, true),
                None => (rest.len(), rest.is_empty()),
            };
            reader.consume(skip);
            if done {
                return Err(ErrorKind::InvalidData.into());
            }
        }
    }

    while matches!(line.last(), Some(b'\n' | b'\r')) {
        line.pop();
    }
    String::from_utf8(line).map(Some).map_err(|_| ErrorKind::InvalidData.into())
}

/// The next line as `T`; an error at the end of the stream and for anything that isn't one.
pub(crate) fn receive<T: DeserializeOwned>(reader: &mut impl BufRead) -> std::io::Result<T> {
    let line = read_line(reader)?.ok_or(ErrorKind::UnexpectedEof)?;
    serde_json::from_str(&line).map_err(|_| ErrorKind::InvalidData.into())
}

pub(crate) fn send(writer: &mut impl Write, message: &impl Serialize) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    writer.write_all(&line)?;
    writer.flush()
}

/// A stream read against one deadline: its other end has until then for all it is to say,
/// however slowly it says it. Each read gets what is left of the time.
pub(crate) struct Timed {
    stream: TcpStream,
    until: Instant,
}

impl Timed {
    pub(crate) fn new(stream: TcpStream, limit: Duration) -> Self {
        Self { stream, until: Instant::now() + limit }
    }

    /// A new deadline, `limit` from now: what comes next may take that long.
    pub(crate) fn extend(&mut self, limit: Duration) {
        self.until = Instant::now() + limit;
    }
}

impl Read for Timed {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        // A socket shut both ways (the command line shuts its side at ^C, then the app's end
        // comes) takes no option on macOS (EINVAL), and needs none: a read of it never waits,
        // and what it still holds is read all the same.
        let _ = self.stream.set_read_timeout(Some(left));
        self.stream.read(buffer)
    }
}

/// Greets the app on `port`, as both of its lines begin (the radio's, the command
/// line's): this end shows `key` and its version `v`, and takes the app for the app only
/// when it shows `answer` back.
pub(crate) fn greet(port: u16, v: u32, key: &str, answer: &str) -> std::io::Result<(BufReader<Timed>, TcpStream)> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let stream = TcpStream::connect_timeout(&address, CONNECT_LIMIT)?;
    stream.set_write_timeout(Some(GREETING_LIMIT))?;
    let mut reader = BufReader::new(Timed::new(stream.try_clone()?, GREETING_LIMIT));
    let mut writer = stream;

    send(&mut writer, &Hello { v, key: key.to_string() })?;
    let welcome: Welcome = receive(&mut reader)?;
    // Something else on a port the app once had: it is told nothing more.
    if !same_secret(&welcome.answer, answer) {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok((reader, writer))
}
