use hickory_proto::rr::RecordType;
use proptest::prelude::*;

use super::*;
use crate::dns::testutil::*;

fn query(id: u16, qname: &str, qtype: RecordType, edns: Option<(u16, bool)>) -> Query {
    parse_query(&query_wire(id, qname, qtype, edns)).expect("valid query")
}

fn decoded(wire: &[u8]) -> Message {
    Message::from_vec(wire).expect("valid message")
}

#[test]
fn keys_ignore_case_but_not_type_class_or_dnssec_bits() {
    let a = query(1, "Example.COM.", RecordType::A, None);
    let b = query(2, "example.com.", RecordType::A, None);
    assert_eq!(a.key, b.key);
    assert_ne!(a.key, query(3, "example.com.", RecordType::MX, None).key);
    assert_ne!(
        a.key,
        query(4, "example.com.", RecordType::A, Some((1232, true))).key
    );
    assert_eq!(
        a.key,
        query(5, "example.com.", RecordType::A, Some((1232, false))).key
    );
    assert_eq!(a.name_text(), "example.com");
    assert_eq!(a.labels().count(), 2);
}

#[test]
fn recursive_and_non_recursive_questions_never_share_a_key() {
    let recursive = query(1, "example.com.", RecordType::A, None);
    let mut wire = query_wire(2, "example.com.", RecordType::A, None);
    wire[2] &= !FLAG_RD;
    let non_recursive = parse_query(&wire).expect("valid query");
    assert_ne!(recursive.key, non_recursive.key);
    assert!(non_recursive.is_shareable);
}

#[test]
fn queries_with_edns_options_or_versions_are_not_shared() {
    assert!(query(1, "a.", RecordType::A, None).is_shareable);
    assert!(query(1, "a.", RecordType::A, Some((1232, true))).is_shareable);
    let subnet = parse_query(&subnet_query_wire(3, "a.")).expect("valid query");
    assert!(!subnet.is_shareable);

    let mut message = Message::from_vec(&query_wire(4, "a.", RecordType::A, Some((1232, false))))
        .expect("valid message");
    if let Some(edns) = message.edns.as_mut() {
        edns.set_version(1);
    }
    let newer = parse_query(&message.to_vec().expect("encodable")).expect("valid query");
    assert!(!newer.is_shareable);
}

#[test]
fn udp_limit_follows_edns() {
    assert_eq!(query(1, "a.", RecordType::A, None).udp_limit(), 512);
    assert_eq!(
        query(1, "a.", RecordType::A, Some((4096, false))).udp_limit(),
        4096
    );
    assert_eq!(
        query(1, "a.", RecordType::A, Some((100, false))).udp_limit(),
        512
    );
}

#[test]
fn rejects_malformed_and_unsupported_queries() {
    assert_eq!(parse_query(&[0; 11]).unwrap_err(), Rejected::Ignore);

    let mut response = query_wire(7, "a.", RecordType::A, None);
    response[2] |= 0x80;
    assert_eq!(parse_query(&response).unwrap_err(), Rejected::Ignore);

    let mut garbage = vec![0x12, 0x34, 0x01, 0x00, 0x00, 0x01];
    garbage.extend_from_slice(&[0xff; 20]);
    let Rejected::Reply(reply) = parse_query(&garbage).unwrap_err() else {
        panic!("expected FORMERR");
    };
    assert_eq!(&reply[..2], &[0x12, 0x34]);
    assert_eq!(reply[3] & 0x0f, ResponseCode::FormErr.low());

    let mut two = Message::new(9, MessageType::Query, OpCode::Query);
    two.add_query(hickory_proto::op::Query::query(name("a."), RecordType::A));
    two.add_query(hickory_proto::op::Query::query(name("b."), RecordType::A));
    let Rejected::Reply(reply) = parse_query(&two.to_vec().expect("encodable")).unwrap_err() else {
        panic!("expected FORMERR");
    };
    assert_eq!(
        decoded(&reply).metadata.response_code,
        ResponseCode::FormErr
    );

    let mut notify = Message::new(10, MessageType::Query, OpCode::Notify);
    notify.add_query(hickory_proto::op::Query::query(name("a."), RecordType::SOA));
    let Rejected::Reply(reply) = parse_query(&notify.to_vec().expect("encodable")).unwrap_err()
    else {
        panic!("expected NOTIMP");
    };
    let reply = decoded(&reply);
    assert_eq!(reply.metadata.response_code, ResponseCode::NotImp);
    assert_eq!(reply.metadata.op_code, OpCode::Notify);
}

#[test]
fn local_replies_echo_question_flags_and_opt() {
    let q = query(
        0xBEEF,
        "Host.Example.",
        RecordType::AAAA,
        Some((4096, true)),
    );
    let wire = reply(&q, ResponseCode::NoError);
    let message = decoded(&wire);
    assert_eq!(message.metadata.id, 0xBEEF);
    assert_eq!(message.metadata.message_type, MessageType::Response);
    assert!(message.metadata.recursion_desired);
    assert!(message.metadata.recursion_available);
    assert!(message.answers.is_empty());
    assert_eq!(message.queries[0].name().to_ascii(), "Host.Example.");
    let edns = message.edns.expect("OPT echoed");
    assert!(edns.flags().dnssec_ok);
    assert_eq!(edns.max_payload(), 1232);

    let without_edns = reply(
        &query(1, "a.", RecordType::AAAA, None),
        ResponseCode::NXDomain,
    );
    let message = decoded(&without_edns);
    assert!(message.edns.is_none());
    assert_eq!(message.metadata.response_code, ResponseCode::NXDomain);
}

#[test]
fn renders_answers_for_each_asker_with_aged_ttls() {
    let leader = query(1, "example.com.", RecordType::A, Some((1232, false)));
    let upstream = response_wire(
        leader.wire(),
        ResponseCode::NoError,
        vec![
            a_record("example.com.", 300, Ipv4Addr::new(93, 184, 216, 34)),
            a_record("example.com.", 120, Ipv4Addr::new(93, 184, 216, 35)),
        ],
        vec![],
    );
    let answer = parse_answer(upstream, &leader).expect("valid answer");
    assert_eq!(answer.cache_ttl, Some(Duration::from_secs(120)));
    assert_eq!(answer.addresses.len(), 2);

    let follower = query(0x5151, "eXaMpLe.CoM.", RecordType::A, Some((1232, false)));
    let wire = answer.render(&follower, Duration::from_secs(20), Some(1232));
    let message = decoded(&wire);
    assert_eq!(message.metadata.id, 0x5151);
    assert_eq!(message.queries[0].name().to_ascii(), "eXaMpLe.CoM.");
    let ttls: Vec<u32> = message.answers.iter().map(|record| record.ttl).collect();
    assert_eq!(ttls, [280, 100]);
    assert!(message.edns.is_some(), "OPT passes through untouched");
}

#[test]
fn oversized_udp_answers_are_truncated_to_the_question() {
    let q = query(3, "big.example.", RecordType::TXT, None);
    let records = (0..20)
        .map(|i| txt_record("big.example.", 60, &format!("{i:0>60}")))
        .collect();
    let answer = parse_answer(
        response_wire(q.wire(), ResponseCode::NoError, records, vec![]),
        &q,
    )
    .expect("valid answer");

    let truncated = decoded(&answer.render(&q, Duration::ZERO, Some(q.udp_limit())));
    assert!(truncated.metadata.truncation);
    assert!(truncated.answers.is_empty());
    assert_eq!(truncated.queries.len(), 1);

    let full = decoded(&answer.render(&q, Duration::ZERO, None));
    assert!(!full.metadata.truncation);
    assert_eq!(full.answers.len(), 20);
}

#[test]
fn negative_answers_use_the_soa_minimum_within_bounds() {
    let q = query(4, "missing.example.", RecordType::A, None);
    let cases = [
        (soa_record("example.", 3600, 900), Some(300)),
        (soa_record("example.", 3600, 2), Some(5)),
        (soa_record("example.", 30, 900), Some(30)),
    ];
    for (soa, expected) in cases {
        let wire = response_wire(q.wire(), ResponseCode::NXDomain, vec![], vec![soa]);
        let answer = parse_answer(wire, &q).expect("valid answer");
        assert_eq!(answer.cache_ttl, expected.map(Duration::from_secs));
    }
    let nodata = response_wire(q.wire(), ResponseCode::NoError, vec![], vec![]);
    assert_eq!(
        parse_answer(nodata, &q).expect("valid").cache_ttl,
        Some(Duration::from_secs(60))
    );
}

#[test]
fn failures_and_zero_ttls_are_not_cached() {
    let q = query(5, "example.com.", RecordType::A, None);
    let servfail = response_wire(q.wire(), ResponseCode::ServFail, vec![], vec![]);
    assert_eq!(parse_answer(servfail, &q).expect("valid").cache_ttl, None);
    let zero = response_wire(
        q.wire(),
        ResponseCode::NoError,
        vec![a_record("example.com.", 0, Ipv4Addr::new(1, 2, 3, 4))],
        vec![],
    );
    assert_eq!(parse_answer(zero, &q).expect("valid").cache_ttl, None);
    let huge = response_wire(
        q.wire(),
        ResponseCode::NoError,
        vec![a_record(
            "example.com.",
            u32::MAX / 2,
            Ipv4Addr::new(1, 2, 3, 4),
        )],
        vec![],
    );
    assert_eq!(
        parse_answer(huge, &q).expect("valid").cache_ttl,
        Some(Duration::from_secs(86_400))
    );
}

#[test]
fn answers_for_another_question_are_refused() {
    let q = query(6, "example.com.", RecordType::A, None);
    let other = query_wire(6, "example.org.", RecordType::A, None);
    let wire = response_wire(&other, ResponseCode::NoError, vec![], vec![]);
    assert_eq!(parse_answer(wire, &q).unwrap_err(), AnswerError::Mismatch);
    assert_eq!(
        parse_answer(vec![0; 5], &q).unwrap_err(),
        AnswerError::Malformed
    );
}

proptest! {
    #[test]
    fn arbitrary_queries_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
        let _ = parse_query(&bytes);
    }

    #[test]
    fn arbitrary_answers_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
        let q = query(1, "example.com.", RecordType::A, None);
        if let Ok(answer) = parse_answer(bytes, &q) {
            let _ = answer.render(&q, Duration::from_secs(1), Some(512));
        }
    }

    #[test]
    fn corrupted_answers_never_panic(index in 0usize..200, value in any::<u8>()) {
        let q = query(1, "example.com.", RecordType::A, Some((1232, true)));
        let mut wire = response_wire(
            q.wire(),
            ResponseCode::NoError,
            vec![a_record("example.com.", 60, Ipv4Addr::new(1, 2, 3, 4))],
            vec![soa_record("com.", 60, 60)],
        );
        let index = index % wire.len();
        wire[index] = value;
        if let Ok(answer) = parse_answer(wire, &q) {
            let _ = answer.render(&q, Duration::from_secs(1), Some(512));
        }
    }
}
