//! A connection between a holder and its client, whatever carries it: a Unix socket, a named pipe
//! (`link_win.rs`) or, in-process, a pair made for the purpose.

use std::io::{self, Read, Write};
use std::sync::Arc;
use std::time::Duration;

/// What every carrier can do besides reading and writing.
pub trait Wire: Send + Sync {
    /// Ends the connection, waking a read or write blocked on it.
    fn close(&self);
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
    /// How long a write may wait for the other end to take it; a carrier that can't say waits
    /// as long as it takes.
    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        let _ = timeout;
        Ok(())
    }
}

pub struct Link {
    pub read: Box<dyn Read + Send>,
    pub write: Box<dyn Write + Send>,
    pub wire: Arc<dyn Wire>,
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::net::Shutdown;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::Path;

    struct UnixWire(UnixStream);

    impl Wire for UnixWire {
        fn close(&self) {
            let _ = self.0.shutdown(Shutdown::Both);
        }
        fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
            self.0.set_read_timeout(timeout)
        }
        fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
            self.0.set_write_timeout(timeout)
        }
    }

    impl Link {
        pub fn unix(stream: UnixStream) -> io::Result<Link> {
            Ok(Link {
                read: Box::new(stream.try_clone()?),
                write: Box::new(stream.try_clone()?),
                wire: Arc::new(UnixWire(stream)),
            })
        }
    }

    pub struct Listener(UnixListener);

    impl Listener {
        /// Binds `path`, readable and writable by the user alone (its folder is 0700 already).
        pub fn bind(path: &Path) -> io::Result<Listener> {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::remove_file(path);
            let listener = UnixListener::bind(path)?;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
            Ok(Listener(listener))
        }

        pub fn accept(&self) -> io::Result<Link> {
            let (stream, _) = self.0.accept()?;
            Link::unix(stream)
        }
    }

    pub fn connect(path: &Path) -> io::Result<Link> {
        Link::unix(UnixStream::connect(path)?)
    }

    /// Two ends of one connection, for an in-process holder.
    pub fn pair() -> io::Result<(Link, Link)> {
        let (a, b) = UnixStream::pair()?;
        Ok((Link::unix(a)?, Link::unix(b)?))
    }
}

#[cfg(unix)]
pub use unix::{connect, pair, Listener};

#[cfg(windows)]
pub use crate::link_win::{connect, pair, Listener};

/// Binds an endpoint as a meta names it: a socket's path, or a pipe's name.
pub fn bind(endpoint: &str) -> io::Result<Listener> {
    #[cfg(unix)]
    return Listener::bind(std::path::Path::new(endpoint));
    #[cfg(windows)]
    return Listener::bind(endpoint);
}

/// Connects to an endpoint as a meta names it.
pub fn dial(endpoint: &str) -> io::Result<Link> {
    #[cfg(unix)]
    return connect(std::path::Path::new(endpoint));
    #[cfg(windows)]
    return connect(endpoint);
}
