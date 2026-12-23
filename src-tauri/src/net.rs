//! How Pitwall's own HTTP requests are set up: the system's TLS and trust store, so a company
//! proxy's root installed on the computer is honoured, and nothing kept between two requests but
//! an open connection.

use std::time::Duration;

use ureq::config::ConfigBuilder;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::typestate::AgentScope;

pub type Config = ConfigBuilder<AgentScope>;

/// The TLS alone; what follows redirects (a file of a release) begins here.
pub fn base() -> Config {
    let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
    ureq::Agent::config_builder().tls_config(tls)
}

/// What asks or tells a service something: every status read rather than turned into an error, and
/// no redirect followed, so the request goes to the address it was made for or nowhere.
pub fn config(timeout: Duration, user_agent: &str) -> Config {
    base().timeout_global(Some(timeout)).http_status_as_error(false).max_redirects(0).max_redirects_will_error(false).user_agent(user_agent)
}

pub fn agent(timeout: Duration, user_agent: &str) -> ureq::Agent {
    config(timeout, user_agent).build().into()
}
