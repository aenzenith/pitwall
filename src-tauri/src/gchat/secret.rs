//! The sign-in's refresh token and, when the user runs their own Google client, its id and secret:
//! in the system's keyring alone, each an item of its own under `Pitwall Google Chat`.

use super::Problem;
use crate::mail::oauth::Client;
use crate::mail::secret as keyring;

const SERVICE: &str = "Pitwall Google Chat";
const REFRESH: &str = "refresh";
const CLIENT_ID: &str = "client-id";
const CLIENT_SECRET: &str = "client-secret";

pub fn refresh() -> Result<Option<String>, Problem> {
    Ok(keyring::get_in(SERVICE, REFRESH)?)
}

pub fn put_refresh(token: &str) -> Result<(), Problem> {
    Ok(keyring::put_in(SERVICE, REFRESH, token)?)
}

pub fn forget_refresh() -> Result<(), Problem> {
    Ok(keyring::forget_in(SERVICE, REFRESH)?)
}

pub fn client() -> Result<Option<Client>, Problem> {
    let (Some(id), secret) = (keyring::get_in(SERVICE, CLIENT_ID)?, keyring::get_in(SERVICE, CLIENT_SECRET)?) else { return Ok(None) };
    Ok(Some(Client { id, secret }))
}

pub fn put_client(client: &Client) -> Result<(), Problem> {
    keyring::put_in(SERVICE, CLIENT_ID, &client.id)?;
    match &client.secret {
        Some(secret) => Ok(keyring::put_in(SERVICE, CLIENT_SECRET, secret)?),
        None => Ok(keyring::forget_in(SERVICE, CLIENT_SECRET)?),
    }
}

pub fn forget_client() -> Result<(), Problem> {
    keyring::forget_in(SERVICE, CLIENT_ID)?;
    Ok(keyring::forget_in(SERVICE, CLIENT_SECRET)?)
}
