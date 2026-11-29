use std::fmt;
use std::io;

use crate::events::RejectReason;

/// Phase of a SOCKS5 connection attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// TCP connection to the proxy itself, including resolving its host name.
    ProxyTcp,
    /// Method negotiation and authentication.
    Handshake,
    /// Waiting for the proxy to answer the CONNECT request.
    ConnectReply,
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ProxyTcp => "proxy connection",
            Self::Handshake => "proxy handshake",
            Self::ConnectReply => "CONNECT reply",
        })
    }
}

/// Non-success REP codes of RFC 1928 §6.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rep {
    GeneralFailure,
    NotAllowed,
    NetworkUnreachable,
    HostUnreachable,
    ConnectionRefused,
    TtlExpired,
    CommandNotSupported,
    AddressTypeNotSupported,
    Unassigned(u8),
}

impl Rep {
    /// `None` for 0x00 (succeeded).
    pub fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            0x00 => return None,
            0x01 => Self::GeneralFailure,
            0x02 => Self::NotAllowed,
            0x03 => Self::NetworkUnreachable,
            0x04 => Self::HostUnreachable,
            0x05 => Self::ConnectionRefused,
            0x06 => Self::TtlExpired,
            0x07 => Self::CommandNotSupported,
            0x08 => Self::AddressTypeNotSupported,
            other => Self::Unassigned(other),
        })
    }

    pub fn code(self) -> u8 {
        match self {
            Self::GeneralFailure => 0x01,
            Self::NotAllowed => 0x02,
            Self::NetworkUnreachable => 0x03,
            Self::HostUnreachable => 0x04,
            Self::ConnectionRefused => 0x05,
            Self::TtlExpired => 0x06,
            Self::CommandNotSupported => 0x07,
            Self::AddressTypeNotSupported => 0x08,
            Self::Unassigned(code) => code,
        }
    }

    /// Codes that describe the proxy rather than the destination.
    fn is_proxy_fault(self) -> bool {
        matches!(
            self,
            Self::CommandNotSupported | Self::AddressTypeNotSupported | Self::Unassigned(_)
        )
    }
}

impl fmt::Display for Rep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::GeneralFailure => "general failure",
            Self::NotAllowed => "not allowed by ruleset",
            Self::NetworkUnreachable => "network unreachable",
            Self::HostUnreachable => "host unreachable",
            Self::ConnectionRefused => "connection refused",
            Self::TtlExpired => "TTL expired",
            Self::CommandNotSupported => "command not supported",
            Self::AddressTypeNotSupported => "address type not supported",
            Self::Unassigned(code) => return write!(f, "unassigned code {code:#04x}"),
        };
        f.write_str(text)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error("I/O error during {stage}")]
    ProxyIo {
        stage: Stage,
        #[source]
        source: io::Error,
    },
    #[error("proxy protocol violation: {0}")]
    ProxyProtocol(&'static str),
    #[error("proxy accepts none of the offered authentication methods")]
    NoAcceptableMethod,
    #[error("proxy rejected the credentials")]
    AuthRejected,
    #[error("proxy could not connect: {0}")]
    Reply(Rep),
    #[error("timed out during {0}")]
    Timeout(Stage),
}

/// What the guest is told about a failed connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestReject {
    /// TCP RST: the application sees "connection refused".
    Reset,
    /// ICMP 3/0.
    NetworkUnreachable,
    /// ICMP 3/1.
    HostUnreachable,
    /// ICMP 3/13.
    AdminProhibited,
}

impl ConnectError {
    pub(crate) fn io(stage: Stage) -> impl FnOnce(io::Error) -> Self {
        move |source| Self::ProxyIo { stage, source }
    }

    /// True when the failure says something about the proxy rather than the destination.
    /// Anything that happens after the CONNECT request was sent is the destination's doing.
    pub fn is_proxy_fault(&self) -> bool {
        match self {
            Self::ProxyIo { stage, .. } | Self::Timeout(stage) => *stage != Stage::ConnectReply,
            Self::ProxyProtocol(_) => true,
            Self::Reply(rep) => rep.is_proxy_fault(),
            Self::NoAcceptableMethod | Self::AuthRejected => false,
        }
    }

    pub fn is_auth_failure(&self) -> bool {
        matches!(self, Self::NoAcceptableMethod | Self::AuthRejected)
    }

    pub fn guest_reject(&self) -> GuestReject {
        match self {
            Self::Reply(Rep::ConnectionRefused) => GuestReject::Reset,
            Self::Reply(Rep::NotAllowed) => GuestReject::AdminProhibited,
            Self::Reply(Rep::NetworkUnreachable) => GuestReject::NetworkUnreachable,
            Self::Reply(Rep::GeneralFailure | Rep::HostUnreachable | Rep::TtlExpired) => {
                GuestReject::HostUnreachable
            }
            Self::ProxyIo {
                stage: Stage::ConnectReply,
                ..
            }
            | Self::Timeout(Stage::ConnectReply) => GuestReject::HostUnreachable,
            _ => GuestReject::NetworkUnreachable,
        }
    }

    pub(crate) fn reject_reason(&self) -> RejectReason {
        if self.is_auth_failure() {
            return RejectReason::ProxyAuthFailed;
        }
        if self.is_proxy_fault() {
            return RejectReason::ProxyError;
        }
        match self.guest_reject() {
            GuestReject::Reset => RejectReason::Refused,
            GuestReject::AdminProhibited => RejectReason::NotAllowed,
            GuestReject::NetworkUnreachable => RejectReason::NetworkUnreachable,
            GuestReject::HostUnreachable => RejectReason::HostUnreachable,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn io_error(stage: Stage) -> ConnectError {
        ConnectError::ProxyIo {
            stage,
            source: io::ErrorKind::ConnectionReset.into(),
        }
    }

    #[test]
    fn rep_codes_round_trip() {
        assert_eq!(Rep::from_code(0), None);
        for code in 1..=255u8 {
            let rep = Rep::from_code(code).expect("non-zero codes are failures");
            assert_eq!(rep.code(), code);
        }
    }

    #[test]
    fn maps_each_failure_to_the_documented_guest_signal() {
        use GuestReject::*;
        let cases = [
            (ConnectError::Reply(Rep::ConnectionRefused), Reset, false),
            (ConnectError::Reply(Rep::NotAllowed), AdminProhibited, false),
            (
                ConnectError::Reply(Rep::NetworkUnreachable),
                NetworkUnreachable,
                false,
            ),
            (
                ConnectError::Reply(Rep::GeneralFailure),
                HostUnreachable,
                false,
            ),
            (
                ConnectError::Reply(Rep::HostUnreachable),
                HostUnreachable,
                false,
            ),
            (ConnectError::Reply(Rep::TtlExpired), HostUnreachable, false),
            (
                ConnectError::Timeout(Stage::ConnectReply),
                HostUnreachable,
                false,
            ),
            (io_error(Stage::ConnectReply), HostUnreachable, false),
            (
                ConnectError::Timeout(Stage::ProxyTcp),
                NetworkUnreachable,
                true,
            ),
            (
                ConnectError::Timeout(Stage::Handshake),
                NetworkUnreachable,
                true,
            ),
            (io_error(Stage::ProxyTcp), NetworkUnreachable, true),
            (io_error(Stage::Handshake), NetworkUnreachable, true),
            (ConnectError::ProxyProtocol("bad"), NetworkUnreachable, true),
            (
                ConnectError::Reply(Rep::CommandNotSupported),
                NetworkUnreachable,
                true,
            ),
            (ConnectError::AuthRejected, NetworkUnreachable, false),
            (ConnectError::NoAcceptableMethod, NetworkUnreachable, false),
        ];
        for (error, reject, fault) in cases {
            assert_eq!(error.guest_reject(), reject, "{error:?}");
            assert_eq!(error.is_proxy_fault(), fault, "{error:?}");
        }
    }

    #[test]
    fn auth_failures_have_their_own_reason() {
        assert!(ConnectError::AuthRejected.is_auth_failure());
        assert_eq!(
            ConnectError::NoAcceptableMethod.reject_reason(),
            RejectReason::ProxyAuthFailed
        );
        assert_eq!(
            ConnectError::Reply(Rep::ConnectionRefused).reject_reason(),
            RejectReason::Refused
        );
        assert_eq!(
            ConnectError::Timeout(Stage::ProxyTcp).reject_reason(),
            RejectReason::ProxyError
        );
    }
}
