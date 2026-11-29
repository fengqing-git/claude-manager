//! SOCKS5, dialed natively: `socks5://`, `socks5h://`, `socks://` (v2rayN puts base64
//! `user:pass` there) and the bare forms the app has always accepted. Passwords are taken
//! literally up to the last `@`, as the app's own parser does, so they may hold `?` or `#`.

use std::num::NonZeroU16;

use cm_model::{Host, ProxyCredentials};

use super::{Parsed, Socks};
use crate::LinkError;
use crate::text::{clean_name, decode_base64_text, percent_decode};
use crate::uri::{parse_host, parse_port, split_authority};

pub(super) fn read(rest: &str) -> Result<Parsed, LinkError> {
    let (body, name) = split_name(rest);
    // v2rayN's old form: socks://base64(user:pass@host:port)
    if !body.contains(['@', ':'])
        && let Some(decoded) = decode_base64_text(body)
    {
        return read_parts(&decoded, true, name);
    }
    read_parts(body, true, name)
}

/// `user:pass@host:port`, `host:port:user:pass` or `host:port`.
pub(super) fn read_bare(text: &str) -> Result<Parsed, LinkError> {
    let (body, name) = split_name(text);
    read_parts(body, false, name)
}

/// The `#name` after the address; a `#` before the last `@` belongs to the password.
fn split_name(text: &str) -> (&str, Option<String>) {
    let address_start = text.rfind('@').map_or(0, |at| at + 1);
    match text[address_start..].find('#') {
        Some(hash) => {
            let (body, name) = text.split_at(address_start + hash);
            (body, clean_name(&percent_decode(&name[1..])))
        }
        None => (text, None),
    }
}

fn read_parts(body: &str, has_scheme: bool, name: Option<String>) -> Result<Parsed, LinkError> {
    let body = body.trim_end_matches('/');
    if body.is_empty() || body.chars().any(char::is_whitespace) {
        return Err(LinkError::Malformed);
    }
    if let Some((userinfo, address)) = body.rsplit_once('@') {
        let (host, port) = address_of(address)?;
        return socks(host, port, Some(credentials(userinfo)?), name);
    }
    match address_of(body) {
        Ok((host, port)) => return socks(host, port, None, name),
        Err(error) if has_scheme => return Err(error),
        Err(_) => {}
    }
    if !has_scheme {
        let mut parts = body.splitn(4, ':');
        if let (Some(host), Some(port), Some(user), Some(password)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        {
            let credentials = make_credentials(user.to_owned(), password.to_owned())?;
            return socks(
                parse_host(host)?,
                parse_port(port)?,
                Some(credentials),
                name,
            );
        }
    }
    Err(LinkError::Malformed)
}

fn address_of(text: &str) -> Result<(Host, NonZeroU16), LinkError> {
    match split_authority(text)? {
        (host, Some(port)) => Ok((parse_host(host)?, parse_port(port)?)),
        (_, None) => Err(LinkError::Port),
    }
}

fn socks(
    host: Host,
    port: NonZeroU16,
    credentials: Option<ProxyCredentials>,
    name: Option<String>,
) -> Result<Parsed, LinkError> {
    Ok(Parsed::Socks(Socks {
        host,
        port,
        credentials,
        name,
    }))
}

/// `user:pass`, each part percent-decoded, or base64 of it.
fn credentials(userinfo: &str) -> Result<ProxyCredentials, LinkError> {
    if let Some((user, password)) = userinfo.split_once(':') {
        return make_credentials(percent_decode(user), percent_decode(password));
    }
    let decoded = decode_base64_text(&percent_decode(userinfo)).ok_or(LinkError::Credentials)?;
    let (user, password) = decoded.split_once(':').ok_or(LinkError::Credentials)?;
    make_credentials(user.to_owned(), password.to_owned())
}

fn make_credentials(username: String, password: String) -> Result<ProxyCredentials, LinkError> {
    let credentials = ProxyCredentials {
        username,
        password: password.into(),
    };
    credentials.validate().map_err(|_| LinkError::Credentials)?;
    Ok(credentials)
}
