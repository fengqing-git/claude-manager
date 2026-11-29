//! Byte-level encoding of RFC 1928 (SOCKS5) and RFC 1929 (username/password) messages.

use std::net::{SocketAddrV4, SocketAddrV6};

use zeroize::Zeroizing;

use super::error::{ConnectError, Rep};

pub(crate) const VERSION: u8 = 0x05;
const PASSWORD_AUTH_VERSION: u8 = 0x01;
pub(crate) const METHOD_NO_AUTH: u8 = 0x00;
pub(crate) const METHOD_PASSWORD: u8 = 0x02;
const NO_ACCEPTABLE_METHOD: u8 = 0xFF;
const CMD_CONNECT: u8 = 0x01;
const RESERVED: u8 = 0x00;
const ATYP_IPV4: u8 = 0x01;
const ATYP_DOMAIN: u8 = 0x03;
const ATYP_IPV6: u8 = 0x04;

/// Destination of a CONNECT request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target<'a> {
    V4(SocketAddrV4),
    V6(SocketAddrV6),
    /// A host name of 1 to 255 bytes, resolved by the proxy.
    Domain(&'a str, u16),
}

/// Length of BND.ADDR plus BND.PORT after the four-byte reply head.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BoundAddress {
    Fixed(usize),
    /// One length byte follows, then that many name bytes and the port.
    Domain,
}

pub(crate) fn greeting(method: u8) -> [u8; 3] {
    [VERSION, 1, method]
}

pub(crate) fn check_method_selection(reply: [u8; 2], offered: u8) -> Result<(), ConnectError> {
    if reply[0] != VERSION {
        return Err(ConnectError::ProxyProtocol(
            "unexpected version in method selection",
        ));
    }
    match reply[1] {
        NO_ACCEPTABLE_METHOD => Err(ConnectError::NoAcceptableMethod),
        method if method == offered => Ok(()),
        _ => Err(ConnectError::ProxyProtocol(
            "proxy selected a method that was not offered",
        )),
    }
}

/// RFC 1929 request. Credentials that cannot be encoded are treated as rejected.
pub(crate) fn password_request(
    username: &str,
    password: &str,
) -> Result<Zeroizing<Vec<u8>>, ConnectError> {
    let (user, pass) = (username.as_bytes(), password.as_bytes());
    let (Ok(user_len), Ok(pass_len)) = (u8::try_from(user.len()), u8::try_from(pass.len())) else {
        return Err(ConnectError::AuthRejected);
    };
    if user_len == 0 {
        return Err(ConnectError::AuthRejected);
    }
    // Exact capacity: a reallocation would leave a copy of the password behind.
    let mut request = Zeroizing::new(Vec::with_capacity(3 + user.len() + pass.len()));
    request.push(PASSWORD_AUTH_VERSION);
    request.push(user_len);
    request.extend_from_slice(user);
    request.push(pass_len);
    request.extend_from_slice(pass);
    Ok(request)
}

pub(crate) fn check_password_reply(reply: [u8; 2]) -> Result<(), ConnectError> {
    // Some proxies answer with the SOCKS version; only the status byte matters.
    if reply[0] != PASSWORD_AUTH_VERSION && reply[0] != VERSION {
        return Err(ConnectError::ProxyProtocol(
            "unexpected version in authentication reply",
        ));
    }
    if reply[1] == 0 {
        Ok(())
    } else {
        Err(ConnectError::AuthRejected)
    }
}

pub(crate) fn connect_request(target: Target<'_>) -> Result<Vec<u8>, ConnectError> {
    let mut request = vec![VERSION, CMD_CONNECT, RESERVED];
    let port = match target {
        Target::V4(addr) => {
            request.push(ATYP_IPV4);
            request.extend_from_slice(&addr.ip().octets());
            addr.port()
        }
        Target::V6(addr) => {
            request.push(ATYP_IPV6);
            request.extend_from_slice(&addr.ip().octets());
            addr.port()
        }
        Target::Domain(host, port) => {
            let len = u8::try_from(host.len()).ok().filter(|&len| len > 0).ok_or(
                ConnectError::ProxyProtocol("destination host name must be 1 to 255 bytes"),
            )?;
            request.push(ATYP_DOMAIN);
            request.push(len);
            request.extend_from_slice(host.as_bytes());
            port
        }
    };
    request.extend_from_slice(&port.to_be_bytes());
    Ok(request)
}

/// Validates VER, REP and ATYP of a CONNECT reply.
pub(crate) fn parse_reply_head(head: [u8; 4]) -> Result<BoundAddress, ConnectError> {
    if head[0] != VERSION {
        return Err(ConnectError::ProxyProtocol(
            "unexpected version in CONNECT reply",
        ));
    }
    if let Some(rep) = Rep::from_code(head[1]) {
        return Err(ConnectError::Reply(rep));
    }
    match head[3] {
        ATYP_IPV4 => Ok(BoundAddress::Fixed(4 + 2)),
        ATYP_IPV6 => Ok(BoundAddress::Fixed(16 + 2)),
        ATYP_DOMAIN => Ok(BoundAddress::Domain),
        _ => Err(ConnectError::ProxyProtocol(
            "unknown address type in CONNECT reply",
        )),
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, Ipv6Addr};

    use proptest::prelude::*;

    use super::*;

    #[test]
    fn greeting_offers_exactly_one_method() {
        assert_eq!(greeting(METHOD_NO_AUTH), [0x05, 0x01, 0x00]);
        assert_eq!(greeting(METHOD_PASSWORD), [0x05, 0x01, 0x02]);
    }

    #[test]
    fn method_selection_outcomes() {
        assert!(check_method_selection([0x05, 0x00], METHOD_NO_AUTH).is_ok());
        assert!(check_method_selection([0x05, 0x02], METHOD_PASSWORD).is_ok());
        assert!(matches!(
            check_method_selection([0x05, 0xFF], METHOD_PASSWORD),
            Err(ConnectError::NoAcceptableMethod)
        ));
        assert!(matches!(
            check_method_selection([0x05, 0x02], METHOD_NO_AUTH),
            Err(ConnectError::ProxyProtocol(_))
        ));
        assert!(matches!(
            check_method_selection([0x04, 0x00], METHOD_NO_AUTH),
            Err(ConnectError::ProxyProtocol(_))
        ));
    }

    #[test]
    fn password_request_matches_rfc_1929_layout() {
        let request = password_request("user", "pass").expect("valid credentials");
        assert_eq!(
            request.as_slice(),
            b"\x01\x04user\x04pass".as_slice(),
            "VER ULEN UNAME PLEN PASSWD"
        );
    }

    #[test]
    fn unencodable_credentials_are_rejected_locally() {
        assert!(password_request("", "pass").is_err());
        assert!(password_request(&"u".repeat(256), "pass").is_err());
        assert!(password_request("user", &"p".repeat(256)).is_err());
        assert!(password_request(&"u".repeat(255), &"p".repeat(255)).is_ok());
    }

    #[test]
    fn password_reply_status() {
        assert!(check_password_reply([0x01, 0x00]).is_ok());
        assert!(check_password_reply([0x05, 0x00]).is_ok());
        assert!(matches!(
            check_password_reply([0x01, 0x01]),
            Err(ConnectError::AuthRejected)
        ));
        assert!(matches!(
            check_password_reply([0x02, 0x00]),
            Err(ConnectError::ProxyProtocol(_))
        ));
    }

    #[test]
    fn connect_requests_match_rfc_1928_examples() {
        let v4 = connect_request(Target::V4(SocketAddrV4::new(
            Ipv4Addr::new(93, 184, 216, 34),
            443,
        )))
        .expect("encodable");
        assert_eq!(v4, [0x05, 0x01, 0x00, 0x01, 93, 184, 216, 34, 0x01, 0xBB]);

        let domain = connect_request(Target::Domain("example.com", 80)).expect("encodable");
        let mut expected = vec![0x05, 0x01, 0x00, 0x03, 11];
        expected.extend_from_slice(b"example.com");
        expected.extend_from_slice(&[0x00, 0x50]);
        assert_eq!(domain, expected);

        let v6 = connect_request(Target::V6(SocketAddrV6::new(
            Ipv6Addr::LOCALHOST,
            8080,
            0,
            0,
        )))
        .expect("encodable");
        assert_eq!(v6.len(), 4 + 16 + 2);
        assert_eq!(v6[3], 0x04);
        assert_eq!(&v6[20..], &[0x1F, 0x90]);
    }

    #[test]
    fn domain_targets_are_length_checked() {
        assert!(connect_request(Target::Domain("", 80)).is_err());
        assert!(connect_request(Target::Domain(&"a".repeat(256), 80)).is_err());
        assert!(connect_request(Target::Domain(&"a".repeat(255), 80)).is_ok());
    }

    #[test]
    fn reply_head_variants() {
        assert_eq!(
            parse_reply_head([0x05, 0x00, 0x00, 0x01]).ok(),
            Some(BoundAddress::Fixed(6))
        );
        assert_eq!(
            parse_reply_head([0x05, 0x00, 0x00, 0x04]).ok(),
            Some(BoundAddress::Fixed(18))
        );
        assert_eq!(
            parse_reply_head([0x05, 0x00, 0x00, 0x03]).ok(),
            Some(BoundAddress::Domain)
        );
        assert!(matches!(
            parse_reply_head([0x05, 0x00, 0x00, 0x02]),
            Err(ConnectError::ProxyProtocol(_))
        ));
        for code in 1..=8u8 {
            assert!(matches!(
                parse_reply_head([0x05, code, 0x00, 0x01]),
                Err(ConnectError::Reply(rep)) if rep.code() == code
            ));
        }
    }

    proptest! {
        #[test]
        fn reply_head_classification_is_total(head in any::<[u8; 4]>()) {
            match parse_reply_head(head) {
                Ok(_) => {
                    prop_assert_eq!(head[0], VERSION);
                    prop_assert_eq!(head[1], 0);
                    prop_assert!(matches!(head[3], ATYP_IPV4 | ATYP_DOMAIN | ATYP_IPV6));
                }
                Err(ConnectError::Reply(rep)) => {
                    prop_assert_eq!(head[0], VERSION);
                    prop_assert_eq!(rep.code(), head[1]);
                }
                Err(ConnectError::ProxyProtocol(_)) => {
                    prop_assert!(head[0] != VERSION || head[1] == 0);
                }
                Err(other) => prop_assert!(false, "unexpected error {:?}", other),
            }
        }

        #[test]
        fn ipv4_requests_encode_address_and_port(octets in any::<[u8; 4]>(), port in any::<u16>()) {
            let addr = SocketAddrV4::new(Ipv4Addr::from(octets), port);
            let request = connect_request(Target::V4(addr)).expect("always encodable");
            prop_assert_eq!(&request[..4], &[0x05, 0x01, 0x00, 0x01]);
            prop_assert_eq!(&request[4..8], &octets);
            prop_assert_eq!(&request[8..], &port.to_be_bytes());
        }
    }
}
