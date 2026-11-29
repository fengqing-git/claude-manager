//! A minimal SOCKS5 client (RFC 1928, RFC 1929): no authentication or username/password;
//! the proxy resolves domain names.

use std::net::IpAddr;

use secrecy::{ExposeSecret, SecretString};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use zeroize::Zeroizing;

use crate::error::Error;

const VERSION: u8 = 5;
const NO_AUTH: u8 = 0x00;
const USER_PASSWORD: u8 = 0x02;
const NO_ACCEPTABLE: u8 = 0xff;

/// Asks the proxy on `stream` to connect to `host:port`.
pub(crate) async fn handshake<S>(
    stream: &mut S,
    host: &str,
    port: u16,
    credentials: Option<&(String, SecretString)>,
) -> Result<(), Error>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let greeting: &[u8] = if credentials.is_some() {
        &[VERSION, 2, NO_AUTH, USER_PASSWORD]
    } else {
        &[VERSION, 1, NO_AUTH]
    };
    stream.write_all(greeting).await?;
    let mut choice = [0u8; 2];
    stream.read_exact(&mut choice).await?;
    if choice[0] != VERSION {
        return Err(proxy("not a SOCKS5 proxy"));
    }
    match (choice[1], credentials) {
        (NO_AUTH, _) => {}
        (USER_PASSWORD, Some((user, password))) => {
            authenticate(stream, user, password).await?;
        }
        (NO_ACCEPTABLE, None) => return Err(proxy("the proxy requires a username and password")),
        (NO_ACCEPTABLE, Some(_)) => return Err(proxy("the proxy accepts no offered sign-in")),
        _ => return Err(proxy("the proxy chose an unsupported sign-in method")),
    }
    stream.write_all(&connect_request(host, port)?).await?;
    read_reply(stream).await
}

async fn authenticate<S>(stream: &mut S, user: &str, password: &SecretString) -> Result<(), Error>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let password = password.expose_secret().as_bytes();
    let (Ok(user_len), Ok(password_len)) = (u8::try_from(user.len()), u8::try_from(password.len()))
    else {
        return Err(proxy(
            "the proxy username or password is longer than 255 bytes",
        ));
    };
    let mut message = Zeroizing::new(Vec::with_capacity(3 + user.len() + password.len()));
    message.push(1);
    message.push(user_len);
    message.extend_from_slice(user.as_bytes());
    message.push(password_len);
    message.extend_from_slice(password);
    stream.write_all(&message).await?;
    let mut status = [0u8; 2];
    stream.read_exact(&mut status).await?;
    if status[1] != 0 {
        return Err(proxy("the proxy rejected the username or password"));
    }
    Ok(())
}

fn connect_request(host: &str, port: u16) -> Result<Vec<u8>, Error> {
    let mut request = vec![VERSION, 1, 0];
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    match bare.parse::<IpAddr>() {
        Ok(IpAddr::V4(address)) => {
            request.push(1);
            request.extend_from_slice(&address.octets());
        }
        Ok(IpAddr::V6(address)) => {
            request.push(4);
            request.extend_from_slice(&address.octets());
        }
        Err(_) => {
            let Ok(length) = u8::try_from(host.len()) else {
                return Err(proxy("the host name is longer than 255 bytes"));
            };
            if host.is_empty() {
                return Err(proxy("the host name is empty"));
            }
            request.push(3);
            request.push(length);
            request.extend_from_slice(host.as_bytes());
        }
    }
    request.extend_from_slice(&port.to_be_bytes());
    Ok(request)
}

async fn read_reply<S>(stream: &mut S) -> Result<(), Error>
where
    S: AsyncRead + Unpin,
{
    let mut header = [0u8; 4];
    stream.read_exact(&mut header).await?;
    if header[0] != VERSION {
        return Err(proxy("malformed proxy reply"));
    }
    if header[1] != 0 {
        return Err(proxy(reply_text(header[1])));
    }
    let address_len = match header[3] {
        1 => 4,
        4 => 16,
        3 => {
            let mut length = [0u8; 1];
            stream.read_exact(&mut length).await?;
            usize::from(length[0])
        }
        _ => return Err(proxy("malformed proxy reply")),
    };
    // The bound address and port; we have no use for them.
    let mut rest = [0u8; 255 + 2];
    stream.read_exact(&mut rest[..address_len + 2]).await?;
    Ok(())
}

fn reply_text(code: u8) -> &'static str {
    match code {
        1 => "general proxy failure",
        2 => "the proxy's rules do not allow this connection",
        3 => "network unreachable from the proxy",
        4 => "host unreachable from the proxy",
        5 => "connection refused by the server",
        6 => "TTL expired",
        7 => "the proxy does not support CONNECT",
        8 => "the proxy does not support this address type",
        _ => "the proxy refused the connection",
    }
}

fn proxy(detail: impl Into<String>) -> Error {
    Error::Proxy {
        detail: detail.into(),
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::duplex;

    use super::*;

    #[test]
    fn connect_request_encodes_each_address_type() {
        assert_eq!(
            connect_request("10.0.0.1", 22).unwrap(),
            [5, 1, 0, 1, 10, 0, 0, 1, 0, 22]
        );
        let v6 = connect_request("[::1]", 2222).unwrap();
        assert_eq!(&v6[..4], &[5, 1, 0, 4]);
        assert_eq!(v6.len(), 4 + 16 + 2);
        assert_eq!(
            connect_request("ab.c", 80).unwrap(),
            [5, 1, 0, 3, 4, b'a', b'b', b'.', b'c', 0, 80]
        );
        assert!(connect_request(&"x".repeat(256), 22).is_err());
    }

    #[tokio::test]
    async fn signs_in_and_connects_through_the_proxy() {
        let (mut client, mut proxy_side) = duplex(1024);
        let proxy_task = tokio::spawn(async move {
            let mut greeting = [0u8; 4];
            proxy_side.read_exact(&mut greeting).await.unwrap();
            assert_eq!(greeting, [5, 2, 0, 2]);
            proxy_side.write_all(&[5, 2]).await.unwrap();
            let mut auth = [0u8; 1 + 1 + 3 + 1 + 6];
            proxy_side.read_exact(&mut auth).await.unwrap();
            assert_eq!(&auth[2..5], b"zoe");
            assert_eq!(&auth[6..], b"secret");
            proxy_side.write_all(&[1, 0]).await.unwrap();
            let mut request = [0u8; 4 + 1 + 11 + 2];
            proxy_side.read_exact(&mut request).await.unwrap();
            assert_eq!(&request[5..16], b"example.com");
            proxy_side
                .write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 1])
                .await
                .unwrap();
        });
        let credentials = ("zoe".to_owned(), SecretString::from("secret"));
        handshake(&mut client, "example.com", 22, Some(&credentials))
            .await
            .unwrap();
        proxy_task.await.unwrap();
    }

    #[tokio::test]
    async fn reports_a_refused_connection() {
        let (mut client, mut proxy_side) = duplex(1024);
        tokio::spawn(async move {
            let mut greeting = [0u8; 3];
            proxy_side.read_exact(&mut greeting).await.unwrap();
            proxy_side.write_all(&[5, 0]).await.unwrap();
            let mut request = [0u8; 10];
            proxy_side.read_exact(&mut request).await.unwrap();
            proxy_side
                .write_all(&[5, 5, 0, 1, 0, 0, 0, 0, 0, 0])
                .await
                .unwrap();
        });
        let error = handshake(&mut client, "10.1.2.3", 22, None)
            .await
            .unwrap_err();
        assert!(matches!(error, Error::Proxy { detail } if detail.contains("refused")));
    }
}
