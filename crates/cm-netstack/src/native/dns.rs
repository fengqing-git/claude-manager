use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use hickory_proto::op::{Message, MessageType, OpCode, Query, ResponseCode};
use hickory_proto::rr::{Name, RData, RecordType};

use super::{NativeError, Session, admit, route};
use crate::dns::Transport;

pub(super) async fn resolve(session: &Session, host: &str) -> Result<Vec<Ipv4Addr>, NativeError> {
    let host = normalize(host)?;
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        // A LAN address the account may reach needs no proxy; anything else does.
        if session.shared.lan.admits(ip).is_none() {
            route(session)?;
        } else if session.cancelled.is_cancelled() {
            return Err(NativeError::Closed);
        }
        admit(&session.shared, &[ip])?;
        return Ok(vec![ip]);
    }
    let (_dialer, mut epoch, expected) = route(session)?;
    let _permit = Arc::clone(&session.shared.dns_permits)
        .try_acquire_owned()
        .map_err(|_| NativeError::Limit)?;
    let id = session.next_query.fetch_add(1, Ordering::Relaxed);
    let mut query = Message::new(id, MessageType::Query, OpCode::Query);
    query.metadata.recursion_desired = true;
    let name = Name::from_ascii(format!("{host}.")).map_err(NativeError::Dns)?;
    query.add_query(Query::query(name, RecordType::A));
    let bytes = query.to_vec().map_err(NativeError::Dns)?;
    let health = session.shared.health.current();
    let reply = tokio::select! {
        biased;
        () = session.cancelled.cancelled() => return Err(NativeError::Closed),
        changed = epoch.changed() => {
            let _ = changed;
            return Err(NativeError::Reset);
        }
        response = session.shared.dns.handle(&bytes, Transport::Tcp, health) => response,
    }
    .ok_or(NativeError::Unavailable)?;
    if session.cancelled.is_cancelled() {
        return Err(NativeError::Closed);
    }
    if *epoch.borrow() != expected {
        return Err(NativeError::Reset);
    }
    let response = Message::from_vec(&reply).map_err(NativeError::DnsDecode)?;
    if response.metadata.response_code != ResponseCode::NoError
        || response.metadata.message_type != MessageType::Response
        || response.metadata.id != id
        || response.queries != query.queries
    {
        return Err(NativeError::Unavailable);
    }
    let addresses: Vec<_> = response
        .answers
        .iter()
        .filter_map(|record| match &record.data {
            RData::A(ip) => Some(ip.0),
            _ => None,
        })
        .collect();
    if addresses.is_empty() {
        return Err(NativeError::Unavailable);
    }
    if addresses.len() > 16 {
        return Err(NativeError::Rejected);
    }
    admit(&session.shared, &addresses)?;
    Ok(addresses)
}

/// Accepts the names Chromium itself resolves: labels of letters, digits, `-` and `_`.
fn normalize(host: &str) -> Result<String, NativeError> {
    let host = host.strip_suffix('.').unwrap_or(host);
    if host.is_empty()
        || host.len() > 253
        || host.split('.').any(|label| {
            label.is_empty()
                || label.len() > 63
                || !label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        })
    {
        return Err(NativeError::InvalidHost);
    }
    Ok(host.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_the_names_chromium_resolves() {
        for (host, expected) in [
            ("a_b.Example.com", "a_b.example.com"),
            ("_dmarc.example.com.", "_dmarc.example.com"),
            ("r4---sn-abc.googlevideo.com", "r4---sn-abc.googlevideo.com"),
            ("-edge-.example.com", "-edge-.example.com"),
        ] {
            assert_eq!(normalize(host).unwrap(), expected, "{host}");
        }
        let long_label = format!("{}.com", "a".repeat(64));
        let long_name = format!("{}.com", vec!["a".repeat(60); 5].join("."));
        for host in [
            "",
            ".",
            "a..b",
            "a b.com",
            "a!b.com",
            "ex\u{e4}mple.com",
            "::1",
            long_label.as_str(),
            long_name.as_str(),
        ] {
            assert!(
                matches!(normalize(host), Err(NativeError::InvalidHost)),
                "{host:?}"
            );
        }
    }
}
