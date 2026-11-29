//! DNS wire handling. Messages are validated with hickory-proto, but upstream answers
//! are forwarded byte for byte: only the ID, the question's letter case and the TTLs
//! are patched, so every record type and EDNS option passes through untouched.

use std::net::Ipv4Addr;
use std::time::Duration;

use hickory_proto::op::{Message, MessageType, OpCode, ResponseCode};
use hickory_proto::rr::RData;

pub(crate) const HEADER_LEN: usize = 12;
/// The limit for clients that do not advertise EDNS (RFC 1035).
const CLASSIC_UDP_LIMIT: usize = 512;
/// Payload size we advertise in our own OPT records (DNS flag day 2020).
const OPT_UDP_PAYLOAD: u16 = 1232;
const TYPE_OPT: u16 = 41;
const MAX_POSITIVE_TTL: u32 = 86_400;
const MIN_NEGATIVE_TTL: u32 = 5;
const MAX_NEGATIVE_TTL: u32 = 300;
const NEGATIVE_TTL_WITHOUT_SOA: u32 = 60;

const FLAG_QR: u8 = 0x80;
const FLAG_TC: u8 = 0x02;
const FLAG_RD: u8 = 0x01;
const FLAG_RA: u8 = 0x80;
const FLAG_CD: u8 = 0x10;
const OPCODE_MASK: u8 = 0x78;
const EDNS_DO: u8 = 0x80;

/// Identity of an answer: lower-cased name plus everything that changes its content.
/// A non-recursive question (RD=0) gets only what the resolver already holds, often
/// nothing, so it must never stand in for a recursive one.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct CacheKey {
    name: Box<[u8]>,
    pub(crate) qtype: u16,
    qclass: u16,
    recursion_desired: bool,
    dnssec_ok: bool,
    checking_disabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Edns {
    pub(crate) udp_payload: u16,
    pub(crate) dnssec_ok: bool,
}

/// A validated guest query.
#[derive(Debug, Clone)]
pub(crate) struct Query {
    wire: Vec<u8>,
    /// Offset just past QTYPE and QCLASS.
    question_end: usize,
    pub(crate) key: CacheKey,
    pub(crate) edns: Option<Edns>,
    /// EDNS options (client subnet, cookies, padding…) or a newer EDNS version can make
    /// the answer specific to this one query, so such answers are neither cached nor
    /// shared with identical questions in flight.
    pub(crate) is_shareable: bool,
}

/// A query that is not served normally.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Rejected {
    /// Not a query at all; send nothing.
    Ignore,
    /// Answer with this error message.
    Reply(Vec<u8>),
}

pub(crate) fn parse_query(wire: &[u8]) -> Result<Query, Rejected> {
    if wire.len() < HEADER_LEN || wire[2] & FLAG_QR != 0 {
        return Err(Rejected::Ignore);
    }
    let error = |code| Rejected::Reply(header_only_reply(wire, code));
    let message = Message::from_vec(wire).map_err(|_| error(ResponseCode::FormErr))?;
    if message.metadata.op_code != OpCode::Query {
        return Err(error(ResponseCode::NotImp));
    }
    if message.queries.len() != 1 {
        return Err(error(ResponseCode::FormErr));
    }
    let question_end = question_end(wire).ok_or_else(|| error(ResponseCode::FormErr))?;
    let name_end = question_end - 4;
    let edns = message.edns.as_ref().map(|edns| Edns {
        udp_payload: edns.max_payload(),
        dnssec_ok: edns.flags().dnssec_ok,
    });
    let key = CacheKey {
        // Length octets are below 0x40, so lower-casing the wire form is safe.
        name: wire[HEADER_LEN..name_end].to_ascii_lowercase().into(),
        qtype: read_u16(wire, name_end),
        qclass: read_u16(wire, name_end + 2),
        recursion_desired: wire[2] & FLAG_RD != 0,
        dnssec_ok: edns.is_some_and(|edns| edns.dnssec_ok),
        checking_disabled: wire[3] & FLAG_CD != 0,
    };
    let is_shareable = message
        .edns
        .as_ref()
        .is_none_or(|edns| edns.version() == 0 && edns.options().options.is_empty());
    Ok(Query {
        wire: wire.to_vec(),
        question_end,
        key,
        edns,
        is_shareable,
    })
}

impl Query {
    pub(crate) fn wire(&self) -> &[u8] {
        &self.wire
    }

    /// Lower-cased labels of the question name, left to right.
    pub(crate) fn labels(&self) -> impl Iterator<Item = &[u8]> {
        let name = &self.key.name;
        let mut pos = 0;
        std::iter::from_fn(move || {
            let len = usize::from(*name.get(pos)?);
            if len == 0 {
                return None;
            }
            let label = name.get(pos + 1..pos + 1 + len)?;
            pos += 1 + len;
            Some(label)
        })
    }

    /// The question name as text, for labelling flows.
    pub(crate) fn name_text(&self) -> String {
        let labels: Vec<_> = self.labels().map(String::from_utf8_lossy).collect();
        labels.join(".")
    }

    /// Largest UDP reply the guest accepts.
    pub(crate) fn udp_limit(&self) -> usize {
        self.edns.map_or(CLASSIC_UDP_LIMIT, |edns| {
            usize::from(edns.udp_payload).max(CLASSIC_UDP_LIMIT)
        })
    }
}

/// A local answer carrying the guest's question and, if it sent one, an OPT record.
pub(crate) fn reply(query: &Query, code: ResponseCode) -> Vec<u8> {
    build_reply(query, code.low(), false)
}

fn build_reply(query: &Query, rcode: u8, truncated: bool) -> Vec<u8> {
    let wire = &query.wire;
    let truncation = if truncated { FLAG_TC } else { 0 };
    let mut out = Vec::with_capacity(query.question_end + 11);
    out.extend_from_slice(&wire[..2]);
    out.push(FLAG_QR | truncation | (wire[2] & FLAG_RD));
    out.push(FLAG_RA | (wire[3] & FLAG_CD) | (rcode & 0x0F));
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&u16::from(query.edns.is_some()).to_be_bytes());
    out.extend_from_slice(&wire[HEADER_LEN..query.question_end]);
    if let Some(edns) = query.edns {
        out.extend_from_slice(&[0]);
        out.extend_from_slice(&TYPE_OPT.to_be_bytes());
        out.extend_from_slice(&OPT_UDP_PAYLOAD.to_be_bytes());
        out.extend_from_slice(&[0, 0, if edns.dnssec_ok { EDNS_DO } else { 0 }, 0]);
        out.extend_from_slice(&[0, 0]);
    }
    out
}

/// Error reply for messages too broken to echo their question.
fn header_only_reply(wire: &[u8], code: ResponseCode) -> Vec<u8> {
    let mut out = vec![0; HEADER_LEN];
    out[..2].copy_from_slice(&wire[..2]);
    out[2] = FLAG_QR | (wire[2] & (OPCODE_MASK | FLAG_RD));
    out[3] = FLAG_RA | code.low();
    out
}

/// An upstream response, validated against the query it answers.
#[derive(Debug)]
pub(crate) struct Answer {
    wire: Box<[u8]>,
    question_end: usize,
    ttl_offsets: Box<[usize]>,
    rcode: u8,
    /// How long the answer may be served from cache; `None` if not cacheable.
    pub(crate) cache_ttl: Option<Duration>,
    pub(crate) addresses: Vec<Ipv4Addr>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum AnswerError {
    #[error("malformed DNS response")]
    Malformed,
    #[error("DNS response does not match the question")]
    Mismatch,
}

pub(crate) fn parse_answer(wire: Vec<u8>, query: &Query) -> Result<Answer, AnswerError> {
    let message = Message::from_vec(&wire).map_err(|_| AnswerError::Malformed)?;
    if message.metadata.message_type != MessageType::Response || message.queries.len() != 1 {
        return Err(AnswerError::Malformed);
    }
    let question_end = question_end(&wire).ok_or(AnswerError::Malformed)?;
    if question_end != query.question_end
        || !wire[HEADER_LEN..question_end]
            .eq_ignore_ascii_case(&query.wire[HEADER_LEN..question_end])
    {
        return Err(AnswerError::Mismatch);
    }
    let ttl_offsets = ttl_offsets(&wire, question_end).ok_or(AnswerError::Malformed)?;
    let addresses = message
        .answers
        .iter()
        .filter_map(|record| match record.data {
            RData::A(a) => Some(a.0),
            _ => None,
        })
        .collect();
    Ok(Answer {
        rcode: message.metadata.response_code.low(),
        cache_ttl: cache_ttl(&message),
        addresses,
        wire: wire.into_boxed_slice(),
        question_end,
        ttl_offsets: ttl_offsets.into_boxed_slice(),
    })
}

impl Answer {
    /// The answer as the given query should receive it, `age` after it was fetched.
    pub(crate) fn render(&self, query: &Query, age: Duration, udp_limit: Option<usize>) -> Vec<u8> {
        if udp_limit.is_some_and(|limit| self.wire.len() > limit) {
            return build_reply(query, self.rcode, true);
        }
        let mut out = self.wire.to_vec();
        out[..2].copy_from_slice(&query.wire[..2]);
        if self.question_end == query.question_end {
            // Same name up to case: keep the guest's spelling (0x20 encoding).
            out[HEADER_LEN..self.question_end]
                .copy_from_slice(&query.wire[HEADER_LEN..self.question_end]);
        }
        let elapsed = u32::try_from(age.as_secs()).unwrap_or(u32::MAX);
        for &offset in self.ttl_offsets.iter() {
            let ttl = u32::from_be_bytes([
                out[offset],
                out[offset + 1],
                out[offset + 2],
                out[offset + 3],
            ]);
            out[offset..offset + 4].copy_from_slice(&ttl.saturating_sub(elapsed).to_be_bytes());
        }
        out
    }
}

fn cache_ttl(message: &Message) -> Option<Duration> {
    if message.metadata.truncation {
        return None;
    }
    let seconds = match message.metadata.response_code {
        ResponseCode::NoError if !message.answers.is_empty() => message
            .answers
            .iter()
            .map(|record| record.ttl)
            .min()?
            .min(MAX_POSITIVE_TTL),
        ResponseCode::NoError | ResponseCode::NXDomain => negative_ttl(message),
        _ => return None,
    };
    (seconds > 0).then(|| Duration::from_secs(u64::from(seconds)))
}

fn negative_ttl(message: &Message) -> u32 {
    message
        .authorities
        .iter()
        .find_map(|record| match &record.data {
            RData::SOA(soa) => Some(record.ttl.min(soa.minimum)),
            _ => None,
        })
        .map_or(NEGATIVE_TTL_WITHOUT_SOA, |ttl| {
            ttl.clamp(MIN_NEGATIVE_TTL, MAX_NEGATIVE_TTL)
        })
}

/// End of the single question; compression is not allowed in the first name.
fn question_end(wire: &[u8]) -> Option<usize> {
    let mut pos = HEADER_LEN;
    loop {
        let len = usize::from(*wire.get(pos)?);
        if len & 0xC0 != 0 {
            return None;
        }
        pos += 1 + len;
        if len == 0 {
            break;
        }
    }
    let end = pos + 4;
    (end <= wire.len()).then_some(end)
}

/// Offsets of the TTL field of every record after the question, except OPT.
fn ttl_offsets(wire: &[u8], question_end: usize) -> Option<Vec<usize>> {
    let records = (6..12)
        .step_by(2)
        .map(|offset| usize::from(read_u16(wire, offset)))
        .sum::<usize>();
    let mut offsets = Vec::with_capacity(records.min(64));
    let mut pos = question_end;
    for _ in 0..records {
        pos = skip_name(wire, pos)?;
        let fixed = wire.get(pos..pos + 10)?;
        if u16::from_be_bytes([fixed[0], fixed[1]]) != TYPE_OPT {
            offsets.push(pos + 4);
        }
        pos += 10 + usize::from(u16::from_be_bytes([fixed[8], fixed[9]]));
        if pos > wire.len() {
            return None;
        }
    }
    Some(offsets)
}

fn skip_name(wire: &[u8], mut pos: usize) -> Option<usize> {
    loop {
        let len = *wire.get(pos)?;
        match len & 0xC0 {
            0x00 if len == 0 => return Some(pos + 1),
            0x00 => pos += 1 + usize::from(len),
            0xC0 => return Some(pos + 2).filter(|&end| end <= wire.len()),
            _ => return None,
        }
    }
}

fn read_u16(wire: &[u8], offset: usize) -> u16 {
    u16::from_be_bytes([wire[offset], wire[offset + 1]])
}

#[cfg(test)]
mod tests;
