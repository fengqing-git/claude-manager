//! A name looked up from this computer as an account's Linux would get it: by the same
//! resolvers, through the proxy, and IPv4 only.

use std::io;
use std::net::{Ipv4Addr, SocketAddrV4};

use hickory_proto::op::{Message, MessageType, OpCode, Query as Question};
use hickory_proto::rr::{Name, RecordType};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::timeout;

use super::TOTAL_TIMEOUT;
use super::message::{self, Query};
use super::upstream::HEAD_START;
use crate::config::{DnsConfig, ProxyConfig};
use crate::race::first_ok;
use crate::socks5::{ConnectError, Socks5};

#[derive(Debug, thiserror::Error)]
pub enum LookupError {
    #[error("the name cannot be looked up")]
    Name,
    #[error("could not reach the resolver through the proxy")]
    Connect(#[source] ConnectError),
    #[error("the resolver gave no usable answer")]
    Answer(#[source] io::Error),
    #[error("the resolver knows no IPv4 address of the name")]
    NoAddress,
    #[error("the resolvers did not answer in time")]
    Timeout,
}

/// The addresses an account behind `proxy` finds for `host`. Nothing is resolved here, and
/// nothing is kept.
pub async fn look_up(proxy: &ProxyConfig, host: &str) -> Result<Vec<Ipv4Addr>, LookupError> {
    let query = question(host).ok_or(LookupError::Name)?;
    let proxy = Socks5::new(proxy.clone());
    let attempts = DnsConfig::default()
        .resolvers
        .into_iter()
        .map(|resolver| (ask(&proxy, resolver, &query), HEAD_START))
        .collect();
    timeout(TOTAL_TIMEOUT, first_ok(attempts))
        .await
        .ok()
        .flatten()
        .unwrap_or(Err(LookupError::Timeout))
}

fn question(host: &str) -> Option<Query> {
    let name = Name::from_ascii(format!("{}.", host.trim_end_matches('.'))).ok()?;
    let mut message = Message::new(0, MessageType::Query, OpCode::Query);
    message.metadata.recursion_desired = true;
    message.add_query(Question::query(name, RecordType::A));
    message::parse_query(&message.to_vec().ok()?).ok()
}

async fn ask(
    proxy: &Socks5,
    resolver: SocketAddrV4,
    query: &Query,
) -> Result<Vec<Ipv4Addr>, LookupError> {
    let mut stream = proxy
        .connect(resolver)
        .await
        .map_err(LookupError::Connect)?;
    let exchange = async {
        let wire = query.wire();
        let length = u16::try_from(wire.len()).map_err(io::Error::other)?;
        stream
            .write_all(&[&length.to_be_bytes()[..], wire].concat())
            .await?;
        let mut answer = vec![0; usize::from(stream.read_u16().await?)];
        stream.read_exact(&mut answer).await?;
        message::parse_answer(answer, query).map_err(io::Error::other)
    };
    let addresses = exchange.await.map_err(LookupError::Answer)?.addresses;
    if addresses.is_empty() {
        return Err(LookupError::NoAddress);
    }
    Ok(addresses)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_for_the_ipv4_addresses_of_the_name_and_tells_nothing_else() {
        let query = question("Claude.ai").unwrap();
        assert_eq!(
            query.wire(),
            b"\0\0\x01\0\0\x01\0\0\0\0\0\0\x06Claude\x02ai\0\0\x01\0\x01"
        );
        assert_eq!(question("claude.ai.").unwrap().name_text(), "claude.ai");
        assert!(question("not a name").is_none());
    }
}
