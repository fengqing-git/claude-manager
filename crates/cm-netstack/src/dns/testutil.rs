//! DNS message builders for unit tests.

use std::net::Ipv4Addr;

use hickory_proto::op::{Edns, Message, MessageType, OpCode, Query, ResponseCode};
use hickory_proto::rr::rdata::opt::{ClientSubnet, EdnsOption};
use hickory_proto::rr::rdata::{A, SOA, TXT};
use hickory_proto::rr::{Name, RData, Record, RecordType};

pub(crate) fn name(text: &str) -> Name {
    Name::from_ascii(text).expect("valid test name")
}

pub(crate) fn query_wire(
    id: u16,
    qname: &str,
    qtype: RecordType,
    edns: Option<(u16, bool)>,
) -> Vec<u8> {
    let mut message = Message::new(id, MessageType::Query, OpCode::Query);
    message.metadata.recursion_desired = true;
    message.add_query(Query::query(name(qname), qtype));
    if let Some((payload, dnssec_ok)) = edns {
        let mut opt = Edns::new();
        opt.set_max_payload(payload).set_dnssec_ok(dnssec_ok);
        message.set_edns(opt);
    }
    message.to_vec().expect("encodable query")
}

/// A recursive A query whose OPT record carries a client subnet (RFC 7871).
pub(crate) fn subnet_query_wire(id: u16, qname: &str) -> Vec<u8> {
    let mut message = Message::new(id, MessageType::Query, OpCode::Query);
    message.metadata.recursion_desired = true;
    message.add_query(Query::query(name(qname), RecordType::A));
    let mut opt = Edns::new();
    opt.set_max_payload(1232);
    opt.options_mut()
        .insert(EdnsOption::Subnet(ClientSubnet::new(
            Ipv4Addr::new(198, 51, 100, 0).into(),
            24,
            0,
        )));
    message.set_edns(opt);
    message.to_vec().expect("encodable query")
}

/// A response to `query`, as an upstream resolver would send it.
pub(crate) fn response_wire(
    query: &[u8],
    code: ResponseCode,
    answers: Vec<Record>,
    authorities: Vec<Record>,
) -> Vec<u8> {
    let request = Message::from_vec(query).expect("valid query");
    let mut message = Message::response(request.metadata.id, OpCode::Query);
    message.metadata.response_code = code;
    message.metadata.recursion_desired = request.metadata.recursion_desired;
    message.metadata.recursion_available = true;
    message.add_queries(request.queries.iter().cloned());
    message.add_answers(answers);
    message.add_authorities(authorities);
    if let Some(edns) = request.edns.clone() {
        message.set_edns(edns);
    }
    message.to_vec().expect("encodable response")
}

pub(crate) fn a_record(owner: &str, ttl: u32, ip: Ipv4Addr) -> Record {
    Record::from_rdata(name(owner), ttl, RData::A(A(ip)))
}

pub(crate) fn txt_record(owner: &str, ttl: u32, text: &str) -> Record {
    Record::from_rdata(
        name(owner),
        ttl,
        RData::TXT(TXT::new(vec![text.to_owned()])),
    )
}

pub(crate) fn soa_record(zone: &str, ttl: u32, minimum: u32) -> Record {
    let soa = SOA::new(
        name("ns.example."),
        name("admin.example."),
        1,
        3600,
        600,
        86400,
        minimum,
    );
    Record::from_rdata(name(zone), ttl, RData::SOA(soa))
}

pub(crate) fn rcode_of(wire: &[u8]) -> ResponseCode {
    Message::from_vec(wire)
        .expect("valid reply")
        .metadata
        .response_code
}
