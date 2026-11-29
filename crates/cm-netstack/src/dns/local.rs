//! Questions answered by the gateway itself and never sent upstream.

use super::message::Query;

const TYPE_AAAA: u16 = 28;

/// Names that only make sense on a local network.
const LOCAL_ZONES: &[&[&[u8]]] = &[
    &[b"local"],
    &[b"internal"],
    &[b"home", b"arpa"],
    &[b"lan"],
    &[b"10", b"in-addr", b"arpa"],
    &[b"168", b"192", b"in-addr", b"arpa"],
    &[b"254", b"169", b"in-addr", b"arpa"],
    &[b"127", b"in-addr", b"arpa"],
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LocalAnswer {
    /// Name exists for no one: NXDOMAIN.
    NoSuchName,
    /// The guest has no IPv6 route, so IPv6 addresses are useless: NOERROR, no records.
    NoData,
}

pub(crate) fn answer(query: &Query) -> Option<LocalAnswer> {
    let labels: Vec<&[u8]> = query.labels().collect();
    if LOCAL_ZONES.iter().any(|zone| labels.ends_with(zone)) || in_reverse_172_16(&labels) {
        return Some(LocalAnswer::NoSuchName);
    }
    (query.key.qtype == TYPE_AAAA).then_some(LocalAnswer::NoData)
}

/// 16.172.in-addr.arpa through 31.172.in-addr.arpa (172.16.0.0/12).
fn in_reverse_172_16(labels: &[&[u8]]) -> bool {
    let suffix: &[&[u8]] = &[b"172", b"in-addr", b"arpa"];
    if !labels.ends_with(suffix) || labels.len() < 4 {
        return false;
    }
    std::str::from_utf8(labels[labels.len() - 4])
        .ok()
        .and_then(|octet| octet.parse::<u8>().ok())
        .is_some_and(|octet| (16..=31).contains(&octet))
}

#[cfg(test)]
mod tests {
    use hickory_proto::rr::RecordType;

    use super::*;
    use crate::dns::message::parse_query;
    use crate::dns::testutil::query_wire;

    fn local(name: &str, qtype: RecordType) -> Option<LocalAnswer> {
        answer(&parse_query(&query_wire(1, name, qtype, None)).expect("valid query"))
    }

    #[test]
    fn aaaa_is_answered_with_no_data() {
        assert_eq!(
            local("example.com.", RecordType::AAAA),
            Some(LocalAnswer::NoData)
        );
        assert_eq!(local("example.com.", RecordType::A), None);
        assert_eq!(local("example.com.", RecordType::HTTPS), None);
    }

    #[test]
    fn local_names_do_not_exist() {
        for name in [
            "printer.local.",
            "LOCAL.",
            "db.internal.",
            "router.home.arpa.",
            "nas.lan.",
            "1.0.0.10.in-addr.arpa.",
            "1.1.168.192.in-addr.arpa.",
            "1.1.254.169.in-addr.arpa.",
            "1.0.0.127.in-addr.arpa.",
            "1.0.16.172.in-addr.arpa.",
            "1.0.31.172.in-addr.arpa.",
        ] {
            assert_eq!(
                local(name, RecordType::PTR),
                Some(LocalAnswer::NoSuchName),
                "{name}"
            );
        }
    }

    #[test]
    fn similar_public_names_are_forwarded() {
        for name in [
            "local.example.com.",
            "localhost.dev.",
            "1.0.15.172.in-addr.arpa.",
            "1.0.32.172.in-addr.arpa.",
            "8.8.8.8.in-addr.arpa.",
            "arpa.",
        ] {
            assert_eq!(local(name, RecordType::PTR), None, "{name}");
        }
    }
}
