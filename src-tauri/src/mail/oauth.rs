//! Signing in with Google or Microsoft: OAuth 2.0 with PKCE (S256) and a loopback redirect on
//! 127.0.0.1, the browser opened by the core. The client ids (and Google's secret, which a desktop
//! app can't keep secret) come at compile time (`docs/MAIL.md` §1). Tokens never leave this module
//! but to the caller; nothing is logged.

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{http_problem, now_ms, presets, random_bytes, Problem, Security, Server};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Google,
    Microsoft,
}

const GOOGLE_AUTHORIZE: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const GOOGLE_TOKEN: &str = "https://oauth2.googleapis.com/token";
const GOOGLE_SCOPE: &str = "https://mail.google.com/ openid email";
const MICROSOFT_AUTHORIZE: &str = "https://login.microsoftonline.com/common/oauth2/v2.0/authorize";
const MICROSOFT_TOKEN: &str = "https://login.microsoftonline.com/common/oauth2/v2.0/token";
const MICROSOFT_SCOPE: &str = "https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send offline_access openid email";

/// A token request waits this long at most.
const TOKEN_TIMEOUT: Duration = Duration::from_secs(20);
/// The most of a token endpoint's answer that is read.
const ANSWER_BYTES: u64 = 64 * 1024;
/// The most of a request to the loopback listener that is read.
const REQUEST_BYTES: usize = 8 * 1024;
/// How often the listener looks for a connection and at `cancel`.
const POLL: Duration = Duration::from_millis(100);
/// A connection that sends nothing for this long is dropped.
const READ_WAIT: Duration = Duration::from_millis(200);
const READ_TRIES: usize = 10;
const USER_AGENT: &str = "Pitwall";

/// The client a build carries: its id, and for Google the secret an installed app is given. Google
/// Chat's sign-in (`gchat/`) runs with the same one, or with one the user gave.
#[derive(Clone, PartialEq, Eq)]
pub struct Client {
    pub id: String,
    pub secret: Option<String>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Client(•••)")
    }
}

/// A value given at compile time, or in a debug build from the environment as it runs. Never logged.
fn given(built: Option<&'static str>, name: &str) -> Option<String> {
    let built = built.map(str::trim).filter(|value| !value.is_empty()).map(String::from);
    #[cfg(debug_assertions)]
    let built = built.or_else(|| std::env::var(name).ok().map(|value| value.trim().to_string()).filter(|value| !value.is_empty()));
    #[cfg(not(debug_assertions))]
    let _ = name;
    built
}

pub fn client(provider: Provider) -> Option<Client> {
    match provider {
        Provider::Google => Some(Client {
            id: given(option_env!("PITWALL_GOOGLE_CLIENT_ID"), "PITWALL_GOOGLE_CLIENT_ID")?,
            secret: given(option_env!("PITWALL_GOOGLE_CLIENT_SECRET"), "PITWALL_GOOGLE_CLIENT_SECRET"),
        }),
        Provider::Microsoft => Some(Client { id: given(option_env!("PITWALL_MICROSOFT_CLIENT_ID"), "PITWALL_MICROSOFT_CLIENT_ID")?, secret: None }),
    }
}

/// This build carries the provider's client id.
pub fn configured(provider: Provider) -> bool {
    client(provider).is_some()
}

/// What a sign-in or a refresh gives. Its `Debug` never shows a token.
#[derive(Clone, PartialEq, Eq)]
pub struct Tokens {
    pub access: String,
    /// A refresh token, when one came (Microsoft rotates it: keep the newest).
    pub refresh: Option<String>,
    /// When `access` lapses, Unix ms.
    pub expires_at: u64,
    /// The signed-in address, from the ID token (`email`, `preferred_username`).
    pub email: Option<String>,
    /// The signed-in user's name and id at the provider, from the ID token (`name`, `sub`).
    pub name: Option<String>,
    pub subject: Option<String>,
    /// The permissions the user really gave (`scope`), when the answer names them.
    pub scope: Option<String>,
    /// The Drive files picked, when the sign-in was a pick (`Flow::pick`).
    pub picked: Vec<String>,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Tokens(•••, expires_at {}, {:?})", self.expires_at, self.email)
    }
}

/// A sign-in under way: the loopback listener, the PKCE verifier and the state.
pub struct Flow {
    provider: Provider,
    client: Client,
    /// 127.0.0.1, and for Microsoft's `localhost` also ::1 on the same port when it is free.
    listeners: Vec<TcpListener>,
    redirect: String,
    url: String,
    verifier: String,
    state: String,
}

// The core moves a `Flow` into a blocking task and hands `Tokens` back across threads.
const _: fn() = || {
    fn send<T: Send>() {}
    send::<Flow>();
    send::<Tokens>();
    send::<Problem>();
};

/// Percent-encodes all but RFC 3986's unreserved characters.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// A query's value as sent: `+` for a space, `%XX` undone.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let digit = |byte: u8| (byte as char).to_digit(16).map(|digit| digit as u8);
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'+' => out.push(b' '),
            b'%' => match (bytes.get(at + 1).and_then(|byte| digit(*byte)), bytes.get(at + 2).and_then(|byte| digit(*byte))) {
                (Some(high), Some(low)) => {
                    out.push(high * 16 + low);
                    at += 3;
                    continue;
                }
                _ => out.push(b'%'),
            },
            byte => out.push(byte),
        }
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// PKCE's S256 challenge of a verifier (RFC 7636 §4.2).
fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// Two secrets compared without telling by the time taken where they differ.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |differ, (x, y)| differ | (x ^ y)) == 0
}

/// What a request to the listener comes to.
#[derive(Debug, PartialEq, Eq)]
enum Judged {
    /// Not the redirect (another path, another method, a state that isn't this sign-in's): a 404,
    /// and the listener waits on.
    NotFound,
    /// The code, and the Drive files picked with it (`picked_file_ids`).
    Code(String, Vec<String>),
    /// The provider sent the user back with an error: the sign-in is over.
    Failed(Problem),
}

/// Judges a request's head: only `GET /?…` with this sign-in's `state` is the redirect.
fn judge(head: &str, state: &str) -> Judged {
    let mut words = head.lines().next().unwrap_or("").split(' ');
    let (Some(method), Some(target)) = (words.next(), words.next()) else { return Judged::NotFound };
    if method != "GET" {
        return Judged::NotFound;
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != "/" {
        return Judged::NotFound;
    }
    let params: Vec<(String, String)> = query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(key), decode(value))
        })
        .collect();
    let param = |name: &str| params.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str());
    if !param("state").is_some_and(|given| same(given, state)) {
        return Judged::NotFound;
    }
    if let Some(error) = param("error") {
        return Judged::Failed(if error == "access_denied" { Problem::Cancelled } else { Problem::Auth });
    }
    match param("code") {
        Some(code) if !code.is_empty() => {
            let picked = param("picked_file_ids").unwrap_or("").split(',').map(str::trim).filter(|id| !id.is_empty()).map(String::from).collect();
            Judged::Code(code.to_string(), picked)
        }
        _ => Judged::NotFound,
    }
}

fn respond(stream: &mut TcpStream, status: &str, page: &str) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
        page.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(page.as_bytes());
    let _ = stream.flush();
}

impl Flow {
    /// Binds 127.0.0.1 on a free port and makes the authorization address.
    pub fn begin(provider: Provider, hint: Option<&str>) -> Result<Flow, Problem> {
        let client = client(provider).ok_or(Problem::NoOAuth)?;
        Flow::open(provider, client, hint)
    }

    /// Google's sign-in for `scope` with `client` (Google Chat's, `gchat/`).
    pub fn begin_google(client: Client, scope: &str, hint: Option<&str>) -> Result<Flow, Problem> {
        Flow::open_for(Provider::Google, client, scope, &[], hint)
    }

    /// Google's file picker, in the browser: a sign-in for the picked files alone (`drive.file`),
    /// whose redirect names them.
    pub fn pick(client: Client, hint: Option<&str>) -> Result<Flow, Problem> {
        Flow::open_for(Provider::Google, client, "https://www.googleapis.com/auth/drive.file", &[("trigger_onepick", "true"), ("allow_multiple", "true")], hint)
    }

    fn open(provider: Provider, client: Client, hint: Option<&str>) -> Result<Flow, Problem> {
        let scope = match provider {
            Provider::Google => GOOGLE_SCOPE,
            Provider::Microsoft => MICROSOFT_SCOPE,
        };
        Flow::open_for(provider, client, scope, &[], hint)
    }

    fn open_for(provider: Provider, client: Client, scope: &str, more: &[(&'static str, &str)], hint: Option<&str>) -> Result<Flow, Problem> {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).map_err(|_| Problem::Busy)?;
        let port = listener.local_addr().map_err(|_| Problem::Busy)?.port();
        let mut listeners = vec![listener];
        let redirect = match provider {
            Provider::Google => format!("http://127.0.0.1:{port}"),
            // Microsoft takes `localhost` for a public client's loopback; a browser may try ::1 first.
            Provider::Microsoft => {
                if let Ok(v6) = TcpListener::bind(SocketAddr::from((Ipv6Addr::LOCALHOST, port))) {
                    listeners.push(v6);
                }
                format!("http://localhost:{port}")
            }
        };
        for listener in &listeners {
            listener.set_nonblocking(true).map_err(|_| Problem::Busy)?;
        }
        let verifier = URL_SAFE_NO_PAD.encode(random_bytes::<64>()?);
        let state = URL_SAFE_NO_PAD.encode(random_bytes::<24>()?);
        let mut params: Vec<(&str, String)> = vec![
            ("client_id", client.id.clone()),
            ("redirect_uri", redirect.clone()),
            ("response_type", "code".to_string()),
            ("code_challenge", challenge(&verifier)),
            ("code_challenge_method", "S256".to_string()),
            ("state", state.clone()),
        ];
        let authorize = match provider {
            Provider::Google => {
                params.push(("scope", scope.to_string()));
                params.push(("access_type", "offline".to_string()));
                params.push(("prompt", "consent".to_string()));
                GOOGLE_AUTHORIZE
            }
            Provider::Microsoft => {
                params.push(("scope", scope.to_string()));
                params.push(("prompt", "select_account".to_string()));
                params.push(("response_mode", "query".to_string()));
                MICROSOFT_AUTHORIZE
            }
        };
        params.extend(more.iter().map(|(key, value)| (*key, value.to_string())));
        if let Some(hint) = hint.map(str::trim).filter(|hint| !hint.is_empty()) {
            params.push(("login_hint", hint.to_string()));
        }
        let query: Vec<String> = params.iter().map(|(key, value)| format!("{key}={}", encode(value))).collect();
        let url = format!("{authorize}?{}", query.join("&"));
        Ok(Flow { provider, client, listeners, redirect, url, verifier, state })
    }

    /// The address the browser is to open.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Waits for the browser's redirect (answering it with `page`, a short HTML page the core
    /// words in the user's language: go back to Pitwall), checks the state, trades the code for
    /// tokens. Any other request to the listener gets a 404 and is otherwise ignored.
    pub fn finish(self, timeout: Duration, cancel: &AtomicBool, page: &str) -> Result<Tokens, Problem> {
        let (code, picked) = self.wait_code(timeout, cancel, page)?;
        Ok(Tokens { picked, ..self.exchange(&code)? })
    }

    /// The loopback half of `finish`: the code the redirect brought, nothing asked of anyone.
    fn wait_code(&self, timeout: Duration, cancel: &AtomicBool, page: &str) -> Result<(String, Vec<String>), Problem> {
        let until = Instant::now() + timeout;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(Problem::Cancelled);
            }
            if Instant::now() >= until {
                return Err(Problem::Timeout);
            }
            let mut took = false;
            for listener in &self.listeners {
                match listener.accept() {
                    Ok((stream, _)) => {
                        took = true;
                        if let Some(ended) = self.answer(stream, cancel, page) {
                            return ended;
                        }
                    }
                    Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                    Err(_) => {}
                }
            }
            if !took {
                std::thread::sleep(POLL);
            }
        }
    }

    /// Reads one request and answers it; what it ended, when it was the redirect.
    fn answer(&self, mut stream: TcpStream, cancel: &AtomicBool, page: &str) -> Option<Result<(String, Vec<String>), Problem>> {
        stream.set_nonblocking(false).ok()?;
        stream.set_read_timeout(Some(READ_WAIT)).ok()?;
        stream.set_write_timeout(Some(Duration::from_secs(2))).ok()?;
        let mut head = Vec::with_capacity(1024);
        let mut chunk = [0u8; 1024];
        let mut tries = 0;
        while !head.windows(4).any(|window| window == b"\r\n\r\n") {
            if head.len() >= REQUEST_BYTES || tries >= READ_TRIES || cancel.load(Ordering::Relaxed) {
                return None;
            }
            match stream.read(&mut chunk) {
                Ok(0) => return None,
                Ok(read) => head.extend_from_slice(&chunk[..read]),
                Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => tries += 1,
                Err(_) => return None,
            }
        }
        match judge(&String::from_utf8_lossy(&head), &self.state) {
            Judged::NotFound => {
                respond(&mut stream, "404 Not Found", "");
                None
            }
            Judged::Code(code, picked) => {
                respond(&mut stream, "200 OK", page);
                Some(Ok((code, picked)))
            }
            Judged::Failed(problem) => {
                respond(&mut stream, "200 OK", page);
                Some(Err(problem))
            }
        }
    }

    /// Trades the code for tokens at the provider's token endpoint.
    fn exchange(&self, code: &str) -> Result<Tokens, Problem> {
        let mut form: Vec<(&str, &str)> = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &self.redirect),
            ("client_id", &self.client.id),
            ("code_verifier", &self.verifier),
        ];
        if let Some(secret) = &self.client.secret {
            form.push(("client_secret", secret));
        }
        token(self.provider, &form, false)
    }
}

/// The signed-in address the ID token carries. Its signature isn't checked: it came straight from
/// the provider's token endpoint over TLS, in answer to this app's own request (OpenID Connect
/// Core §3.1.3.7 lets a client take such a token's claims as they are).
fn claims_of(id_token: &str) -> Option<Value> {
    let payload = id_token.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn email_of(claims: &Value) -> Option<String> {
    let email = claims.get("email").and_then(Value::as_str).or_else(|| claims.get("preferred_username").and_then(Value::as_str).filter(|name| name.contains('@')))?;
    Some(email.trim().to_string()).filter(|email| !email.is_empty())
}

/// One request to the token endpoint and what it gave. `refreshing`: a refused grant means the
/// sign-in no longer holds (`Expired`), not a code that didn't take (`Auth`).
fn token(provider: Provider, form: &[(&str, &str)], refreshing: bool) -> Result<Tokens, Problem> {
    let endpoint = match provider {
        Provider::Google => GOOGLE_TOKEN,
        Provider::Microsoft => MICROSOFT_TOKEN,
    };
    let mut answer = crate::net::agent(TOKEN_TIMEOUT, USER_AGENT).post(endpoint).header("accept", "application/json").send_form(form.iter().copied()).map_err(|error| http_problem(&error))?;
    let status = answer.status().as_u16();
    let body = answer.body_mut().with_config().limit(ANSWER_BYTES).read_to_string().map_err(|error| http_problem(&error))?;
    let json: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        let error = json.get("error").and_then(Value::as_str).unwrap_or("");
        return Err(match error {
            "invalid_grant" | "interaction_required" | "consent_required" if refreshing => Problem::Expired,
            "invalid_grant" | "invalid_client" | "unauthorized_client" | "invalid_request" | "access_denied" => Problem::Auth,
            _ if status >= 500 => Problem::Server,
            _ if refreshing && status == 400 => Problem::Expired,
            _ => Problem::Auth,
        });
    }
    let access = json.get("access_token").and_then(Value::as_str).filter(|token| !token.is_empty()).ok_or(Problem::Server)?;
    let expires_in = match json.get("expires_in") {
        Some(Value::Number(number)) => number.as_u64(),
        Some(Value::String(text)) => text.trim().parse().ok(),
        _ => None,
    }
    .unwrap_or(3600);
    let claims = json.get("id_token").and_then(Value::as_str).and_then(claims_of).unwrap_or(Value::Null);
    let claim = |name: &str| claims.get(name).and_then(Value::as_str).map(str::trim).filter(|value| !value.is_empty()).map(String::from);
    Ok(Tokens {
        access: access.to_string(),
        refresh: json.get("refresh_token").and_then(Value::as_str).filter(|token| !token.is_empty()).map(String::from),
        expires_at: now_ms() + expires_in.saturating_mul(1000),
        email: email_of(&claims),
        name: claim("name"),
        subject: claim("sub"),
        scope: json.get("scope").and_then(Value::as_str).map(String::from),
        picked: Vec::new(),
    })
}

/// A new access token from a refresh token; `Expired` when the provider refuses it.
pub fn refresh(provider: Provider, refresh_token: &str) -> Result<Tokens, Problem> {
    refresh_as(provider, &client(provider).ok_or(Problem::NoOAuth)?, refresh_token)
}

/// The same with the client the sign-in was made with.
pub fn refresh_as(provider: Provider, client: &Client, refresh_token: &str) -> Result<Tokens, Problem> {
    let mut form: Vec<(&str, &str)> = vec![("grant_type", "refresh_token"), ("refresh_token", refresh_token), ("client_id", &client.id)];
    if let Some(secret) = &client.secret {
        form.push(("client_secret", secret));
    }
    if provider == Provider::Microsoft {
        form.push(("scope", MICROSOFT_SCOPE));
    }
    token(provider, &form, true)
}

/// A Google sign-in taken back at Google. It takes every token of the same client and account with
/// it, so it is asked only where no other sign-in of the user's shares them (`core/gchat/`).
pub fn revoke_google(refresh_token: &str) -> Result<(), Problem> {
    let answer = crate::net::agent(TOKEN_TIMEOUT, USER_AGENT).post("https://oauth2.googleapis.com/revoke").send_form([("token", refresh_token)]).map_err(|error| http_problem(&error))?;
    if answer.status().is_success() || answer.status().as_u16() == 400 { Ok(()) } else { Err(Problem::Server) }
}

pub fn imap_server(provider: Provider) -> Server {
    let host = match provider {
        Provider::Google => "imap.gmail.com",
        Provider::Microsoft => "outlook.office365.com",
    };
    Server { host: host.to_string(), port: 993, security: Security::Tls }
}

/// Microsoft's SMTP host differs for its consumer addresses (outlook.com, hotmail.*, live.*,
/// msn.com: smtp-mail.outlook.com) and work ones (smtp.office365.com).
pub fn smtp_server(provider: Provider, address: &str) -> Server {
    match provider {
        Provider::Google => Server { host: "smtp.gmail.com".to_string(), port: 465, security: Security::Tls },
        Provider::Microsoft => {
            let domain = address.rsplit_once('@').map_or("", |(_, domain)| domain).trim().trim_end_matches('.').to_lowercase();
            let consumer = domain == "msn.com" || presets::branded(&domain, &["outlook", "hotmail", "live"]);
            let host = if consumer { "smtp-mail.outlook.com" } else { "smtp.office365.com" };
            Server { host: host.to_string(), port: 587, security: Security::Starttls }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenge_is_rfc_7636s() {
        // RFC 7636 appendix B.
        assert_eq!(challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        let flow = Flow::open(Provider::Google, Client { id: "test".into(), secret: None }, None).unwrap();
        assert!((43..=128).contains(&flow.verifier.len()));
        assert!(flow.verifier.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-._~".contains(&byte)));
        assert!(flow.url.contains(&format!("code_challenge={}", challenge(&flow.verifier))) && flow.url.contains("code_challenge_method=S256"));
    }

    #[test]
    fn only_this_sign_ins_redirect_ends_the_wait() {
        let state = "S3cr3t";
        assert_eq!(judge("GET /?code=4%2F0Ab&state=S3cr3t HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n", state), Judged::Code("4/0Ab".into(), Vec::new()));
        assert_eq!(judge("GET /?code=abc&picked_file_ids=1a%2C2b&state=S3cr3t HTTP/1.1", state), Judged::Code("abc".into(), vec!["1a".into(), "2b".into()]));
        assert_eq!(judge("GET /?code=abc&state=other HTTP/1.1", state), Judged::NotFound);
        assert_eq!(judge("GET /?code=abc HTTP/1.1", state), Judged::NotFound);
        assert_eq!(judge("GET /favicon.ico HTTP/1.1", state), Judged::NotFound);
        assert_eq!(judge("GET /cb?code=abc&state=S3cr3t HTTP/1.1", state), Judged::NotFound);
        assert_eq!(judge("POST /?code=abc&state=S3cr3t HTTP/1.1", state), Judged::NotFound);
        // A page can't end someone's sign-in with an error it makes up: the state must hold.
        assert_eq!(judge("GET /?error=access_denied HTTP/1.1", state), Judged::NotFound);
        assert_eq!(judge("GET /?error=access_denied&state=S3cr3t HTTP/1.1", state), Judged::Failed(Problem::Cancelled));
        assert_eq!(judge("GET /?error=server_error&state=S3cr3t HTTP/1.1", state), Judged::Failed(Problem::Auth));
    }

    fn ask(port: u16, request: &str) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    #[test]
    fn the_loopback_listener_takes_only_the_redirect() {
        let flow = Flow::open(Provider::Microsoft, Client { id: "test".into(), secret: None }, Some("ada@example.org")).unwrap();
        assert!(flow.url.starts_with(MICROSOFT_AUTHORIZE) && flow.url.contains("login_hint=ada%40example.org"));
        let port = flow.listeners[0].local_addr().unwrap().port();
        let state = flow.state.clone();
        let browser = std::thread::spawn(move || {
            let favicon = ask(port, "GET /favicon.ico HTTP/1.1\r\nHost: localhost\r\n\r\n");
            let forged = ask(port, "GET /?code=evil&state=guess HTTP/1.1\r\nHost: localhost\r\n\r\n");
            let real = ask(port, &format!("GET /?code=the-code&state={state} HTTP/1.1\r\nHost: localhost\r\n\r\n"));
            (favicon, forged, real)
        });
        let cancel = AtomicBool::new(false);
        let code = flow.wait_code(Duration::from_secs(10), &cancel, "<p>Back to Pitwall</p>");
        let (favicon, forged, real) = browser.join().unwrap();
        assert_eq!(code, Ok(("the-code".to_string(), Vec::new())));
        assert!(favicon.starts_with("HTTP/1.1 404") && forged.starts_with("HTTP/1.1 404"));
        assert!(real.starts_with("HTTP/1.1 200") && real.ends_with("<p>Back to Pitwall</p>"));

        cancel.store(true, Ordering::Relaxed);
        assert_eq!(flow.wait_code(Duration::from_secs(10), &cancel, ""), Err(Problem::Cancelled));
    }
}
