//! Sending through SMTP (TLS or STARTTLS, PLAIN/LOGIN or XOAUTH2).

use std::net::Ipv4Addr;
use std::time::Duration;

use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::transport::smtp::client::{SmtpConnection, TlsParameters};
use lettre::transport::smtp::commands::{Data, Mail, Rcpt};
use lettre::transport::smtp::extension::{ClientId, Extension, MailBodyParameter, MailParameter};
use lettre::transport::smtp::response::Severity;
use lettre::Address;

use super::{Auth, Problem, Security, Server};

/// Each step of a send (connect, each command, the message's bytes) waits this long at most.
const SEND_TIMEOUT: Duration = Duration::from_secs(60);

/// A connection made secure and logged in as the account. It greets the server as `[127.0.0.1]`,
/// never by this machine's name: the first `Received` line of every message sent would carry that
/// name (often the user's own) to every recipient. Nothing of a message has gone over it yet, so
/// a failure here is never one that may have sent it.
fn connection(server: &Server, auth: &Auth, timeout: Duration) -> Result<SmtpConnection, Problem> {
    let host = server.host.trim();
    if host.is_empty() {
        return Err(Problem::Refused);
    }
    let tls = TlsParameters::new(host.to_string()).map_err(|_| Problem::Tls)?;
    let hello = ClientId::Ipv4(Ipv4Addr::LOCALHOST);
    let wrapped = server.security == Security::Tls;
    let mut connection = SmtpConnection::connect((host, server.port), Some(timeout), &hello, wrapped.then_some(&tls), None).map_err(|error| problem(&error))?;
    if !wrapped {
        connection.starttls(&tls, &hello).map_err(|error| problem(&error))?;
    }
    let (credentials, mechanisms) = match auth {
        Auth::Password { user, password } => (Credentials::new(user.clone(), password.clone()), vec![Mechanism::Plain, Mechanism::Login]),
        Auth::OAuth { user, token } => (Credentials::new(user.clone(), token.clone()), vec![Mechanism::Xoauth2]),
    };
    connection.auth(&mechanisms, &credentials).map_err(|error| problem(&error))?;
    Ok(connection)
}

/// What went wrong, as a reason: never the server's words.
fn problem(error: &lettre::transport::smtp::Error) -> Problem {
    if error.is_timeout() {
        return Problem::Timeout;
    }
    if error.is_tls() {
        return Problem::Tls;
    }
    if let Some(code) = error.status() {
        // 530 authentication required, 534 a stronger mechanism (an app password), 535 refused,
        // 538 encryption required for it.
        return match u16::from(code) {
            530 | 534 | 535 | 538 => Problem::Auth,
            552 => Problem::TooBig,
            _ => Problem::Server,
        };
    }
    if error.is_client() {
        // No login mechanism the server and this account share.
        return Problem::Auth;
    }
    if error.is_response() {
        return Problem::Server;
    }
    Problem::Offline
}

/// A failure before the server said 354 to DATA (MAIL FROM, RCPT, DATA itself): nothing of the
/// message went, so it is never `Timeout`. The server's refusal keeps its reason, Pitwall's own (a
/// line it wouldn't send) is `Refused`, and a connection that broke or ran out of time `Offline`.
fn before_data(error: &lettre::transport::smtp::Error) -> Problem {
    if error.is_permanent() || error.is_transient() {
        return problem(error);
    }
    if error.is_client() {
        return Problem::Refused;
    }
    if error.is_response() {
        return Problem::Server;
    }
    Problem::Offline
}

/// A failure once the message's bytes began to go, after DATA's 354. The server's own refusal (a
/// 4xx or 5xx code) says it wasn't taken; anything else (the time ran out, the connection broke,
/// an answer that makes no sense) may have come after the server took it: `Timeout`, so that the
/// window warns that it may have gone and a new try goes under the same Message-ID.
fn after_data(error: &lettre::transport::smtp::Error) -> Problem {
    if error.is_permanent() || error.is_transient() {
        return problem(error);
    }
    Problem::Timeout
}

/// MAIL FROM, a RCPT for each recipient, DATA and the message's bytes, step by step, so that only
/// a failure after DATA's 354 counts as one that may have sent it. Every recipient must be taken:
/// a message never goes to some of them alone.
fn transact(connection: &mut SmtpConnection, from: Address, to: Vec<Address>, message: &[u8]) -> Result<(), Problem> {
    let mut options = Vec::new();
    if std::iter::once(&from).chain(&to).any(|address| !AsRef::<str>::as_ref(address).is_ascii()) {
        if !connection.server_info().supports_feature(Extension::SmtpUtfEight) {
            return Err(Problem::Refused);
        }
        options.push(MailParameter::SmtpUtfEight);
    }
    if !message.is_ascii() {
        if !connection.server_info().supports_feature(Extension::EightBitMime) {
            return Err(Problem::Refused);
        }
        options.push(MailParameter::Body(MailBodyParameter::EightBitMime));
    }
    connection.command(Mail::new(Some(from), options)).map_err(|error| before_data(&error))?;
    for address in to {
        connection.command(Rcpt::new(address, Vec::new())).map_err(|error| before_data(&error))?;
    }
    let ready = connection.command(Data).map_err(|error| before_data(&error))?;
    if ready.code().severity != Severity::PositiveIntermediate {
        // Out of step with the server: the message's bytes would be read as commands.
        return Err(Problem::Server);
    }
    let taken = connection.message(message).map_err(|error| after_data(&error))?;
    if taken.code().severity != Severity::PositiveCompletion {
        return Err(Problem::Timeout);
    }
    Ok(())
}

/// Connects and logs in, sends nothing: an account being added is tested with it.
pub fn verify(server: &Server, auth: &Auth, timeout: Duration) -> Result<(), Problem> {
    let mut connection = connection(server, auth, timeout)?;
    let _ = connection.quit();
    Ok(())
}

/// Sends a built message (`compose::build`) to its envelope's recipients. `Timeout` only when the
/// message may have reached the server (`after_data`); a failure before anything of it went is
/// never `Timeout`.
pub fn send(server: &Server, auth: &Auth, from: &str, to: &[String], message: &[u8]) -> Result<(), Problem> {
    let from: Address = from.trim().parse().map_err(|_| Problem::Refused)?;
    let to = to.iter().map(|each| each.trim().parse::<Address>()).collect::<Result<Vec<_>, _>>().map_err(|_| Problem::Refused)?;
    if to.is_empty() {
        return Err(Problem::Refused);
    }
    let mut connection = connection(server, auth, SEND_TIMEOUT).map_err(|problem| if problem == Problem::Timeout { Problem::Offline } else { problem })?;
    let sent = transact(&mut connection, from, to, message);
    match &sent {
        Ok(()) => {
            let _ = connection.quit();
        }
        Err(_) => connection.abort(),
    }
    sent
}
