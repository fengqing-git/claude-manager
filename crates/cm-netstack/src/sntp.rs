//! Minimal SNTPv4 server (RFC 4330) answering from the host clock.

use std::net::Ipv4Addr;
use std::time::{SystemTime, UNIX_EPOCH};

const PACKET_LEN: usize = 48;
const MODE_CLIENT: u8 = 3;
const MODE_SERVER: u8 = 4;
const STRATUM: u8 = 3;
const PRECISION: i8 = -20;
/// One millisecond in NTP short format (16.16 fixed point).
const ROOT_DISPERSION: u32 = 66;
/// Seconds from 1900-01-01 (NTP era 0) to 1970-01-01.
const NTP_UNIX_OFFSET: u64 = 2_208_988_800;

/// Builds the reply to a client request, or `None` for anything that is not one.
pub(crate) fn reply(request: &[u8], refid: Ipv4Addr, now: SystemTime) -> Option<[u8; PACKET_LEN]> {
    if request.len() < PACKET_LEN {
        return None;
    }
    let version = (request[0] >> 3) & 0x07;
    if request[0] & 0x07 != MODE_CLIENT || !(1..=4).contains(&version) {
        return None;
    }
    let timestamp = ntp_timestamp(now);
    let mut reply = [0u8; PACKET_LEN];
    reply[0] = (version << 3) | MODE_SERVER;
    reply[1] = STRATUM;
    reply[2] = request[2];
    reply[3] = PRECISION.to_be_bytes()[0];
    reply[8..12].copy_from_slice(&ROOT_DISPERSION.to_be_bytes());
    reply[12..16].copy_from_slice(&refid.octets());
    reply[16..24].copy_from_slice(&timestamp);
    // Originate = the client's transmit timestamp, so it can match the reply.
    reply[24..32].copy_from_slice(&request[40..48]);
    reply[32..40].copy_from_slice(&timestamp);
    reply[40..48].copy_from_slice(&timestamp);
    Some(reply)
}

fn ntp_timestamp(time: SystemTime) -> [u8; 8] {
    let since_unix = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    // Era rollover in 2036 wraps the seconds field, as the protocol intends.
    let seconds = (since_unix.as_secs() + NTP_UNIX_OFFSET) as u32;
    let fraction = ((u64::from(since_unix.subsec_nanos()) << 32) / 1_000_000_000) as u32;
    let mut out = [0u8; 8];
    out[..4].copy_from_slice(&seconds.to_be_bytes());
    out[4..].copy_from_slice(&fraction.to_be_bytes());
    out
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn client_request(version: u8) -> [u8; PACKET_LEN] {
        let mut request = [0u8; PACKET_LEN];
        request[0] = (version << 3) | MODE_CLIENT;
        request[2] = 6;
        request[40..48].copy_from_slice(&[0xAB; 8]);
        request
    }

    #[test]
    fn reply_has_the_documented_header() {
        let now = UNIX_EPOCH + Duration::from_secs(1_700_000_000) + Duration::from_millis(500);
        let refid = Ipv4Addr::new(10, 98, 0, 1);
        let reply = reply(&client_request(4), refid, now).expect("client request");

        assert_eq!(reply[0], 0b00_100_100, "LI 0, VN 4, mode 4");
        assert_eq!(reply[1], 3, "stratum");
        assert_eq!(reply[2], 6, "poll copied");
        assert_eq!(reply[3] as i8, -20, "precision");
        assert_eq!(&reply[4..8], &[0; 4], "root delay");
        assert_eq!(
            u32::from_be_bytes(reply[8..12].try_into().expect("4 bytes")),
            66
        );
        assert_eq!(&reply[12..16], &[10, 98, 0, 1], "refid");
        assert_eq!(&reply[24..32], &[0xAB; 8], "originate");

        let seconds = u32::from_be_bytes(reply[40..44].try_into().expect("4 bytes"));
        assert_eq!(u64::from(seconds), 1_700_000_000 + NTP_UNIX_OFFSET);
        let fraction = u32::from_be_bytes(reply[44..48].try_into().expect("4 bytes"));
        assert_eq!(fraction, 1 << 31, "half a second");
        assert_eq!(&reply[16..24], &reply[40..48]);
        assert_eq!(&reply[32..40], &reply[40..48]);
    }

    #[test]
    fn echoes_the_client_version() {
        let reply =
            reply(&client_request(3), Ipv4Addr::LOCALHOST, SystemTime::now()).expect("v3 request");
        assert_eq!(reply[0], 0b00_011_100);
    }

    #[test]
    fn ignores_non_client_packets() {
        let refid = Ipv4Addr::LOCALHOST;
        let now = SystemTime::now();
        assert!(reply(&[0u8; 47], refid, now).is_none());
        let mut server = client_request(4);
        server[0] = (4 << 3) | MODE_SERVER;
        assert!(reply(&server, refid, now).is_none());
        assert!(reply(&client_request(0), refid, now).is_none());
    }
}
