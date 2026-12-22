//! A DNS-over-TCP resolver reached through the mock proxy.

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use hickory_proto::op::{Message, OpCode, ResponseCode};
use hickory_proto::rr::rdata::{A, SOA, TXT};
use hickory_proto::rr::{Name, RData, Record, RecordType};
use parking_lot::Mutex;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::codec::{FramedRead, FramedWrite, LengthDelimitedCodec};

/// Answers with a large TXT set, to force truncation over UDP.
pub const BIG_NAME: &str = "big.example";

/// When a resolver drops a connection: after a pause this long, or this many questions. Word
/// of it comes back late through a proxy, so what is asked next is simply never answered.
#[derive(Clone, Copy)]
pub struct Limits {
    pub idle: Duration,
    pub questions: usize,
}

#[derive(Default)]
pub struct MockResolver {
    records: Mutex<HashMap<String, Vec<Ipv4Addr>>>,
    delay: Mutex<Duration>,
    limits: Mutex<Option<Limits>>,
    queries: AtomicUsize,
    drop_next: AtomicBool,
}

impl MockResolver {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn add(&self, name: &str, ips: &[Ipv4Addr]) {
        self.records.lock().insert(name.to_owned(), ips.to_vec());
    }

    pub fn set_delay(&self, delay: Duration) {
        *self.delay.lock() = delay;
    }

    pub fn set_limits(&self, limits: Limits) {
        *self.limits.lock() = Some(limits);
    }

    pub fn queries(&self) -> usize {
        self.queries.load(Ordering::SeqCst)
    }

    /// The next query kills its connection instead of being answered.
    pub fn drop_next_query(&self) {
        self.drop_next.store(true, Ordering::SeqCst);
    }

    /// Answers queries concurrently, as a pipelining resolver does.
    pub async fn serve(self: Arc<Self>, stream: TcpStream) {
        let codec = || {
            LengthDelimitedCodec::builder()
                .length_field_length(2)
                .new_codec()
        };
        let (read, write) = stream.into_split();
        let mut reader = FramedRead::new(read, codec());
        let (replies, mut outgoing) = mpsc::unbounded_channel::<Vec<u8>>();
        let writer = tokio::spawn(async move {
            let mut writer = FramedWrite::new(write, codec());
            while let Some(reply) = outgoing.recv().await {
                if writer.send(bytes::Bytes::from(reply)).await.is_err() {
                    return;
                }
            }
        });
        let mut asked = 0;
        let mut last_asked = Instant::now();
        let mut is_dropped = false;
        while let Some(Ok(query)) = reader.next().await {
            self.queries.fetch_add(1, Ordering::SeqCst);
            if self.drop_next.swap(false, Ordering::SeqCst) {
                break;
            }
            asked += 1;
            is_dropped |= self.limits.lock().is_some_and(|limits| {
                asked > limits.questions || last_asked.elapsed() > limits.idle
            });
            last_asked = Instant::now();
            if is_dropped {
                continue;
            }
            let resolver = Arc::clone(&self);
            let replies = replies.clone();
            tokio::spawn(async move {
                let delay = *resolver.delay.lock();
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                if let Some(reply) = resolver.answer(&query) {
                    let _ = replies.send(reply);
                }
            });
        }
        writer.abort();
    }

    fn answer(&self, query: &[u8]) -> Option<Vec<u8>> {
        let request = Message::from_vec(query).ok()?;
        let question = request.queries.first()?.clone();
        let name = question.name().to_lowercase().to_ascii();
        let name = name.trim_end_matches('.');
        let mut response = Message::response(request.metadata.id, OpCode::Query);
        response.metadata.recursion_desired = request.metadata.recursion_desired;
        response.metadata.recursion_available = true;
        response.add_query(question.clone());
        if let Some(edns) = request.edns.clone() {
            response.set_edns(edns);
        }
        let owner = question.name().clone();
        let known = self.records.lock().get(name).cloned();
        match (name, known) {
            (BIG_NAME, _) => {
                for i in 0..30 {
                    let text = format!("{i:0>60}");
                    let rdata = RData::TXT(TXT::new(vec![text]));
                    response.add_answer(Record::from_rdata(owner.clone(), 300, rdata));
                }
            }
            (_, Some(ips)) if question.query_type() == RecordType::A => {
                for ip in ips {
                    response.add_answer(Record::from_rdata(owner.clone(), 300, RData::A(A(ip))));
                }
            }
            (_, Some(_)) => {}
            (_, None) => {
                response.metadata.response_code = ResponseCode::NXDomain;
                let zone = Name::from_ascii("example.").ok()?;
                let soa = SOA::new(zone.clone(), zone.clone(), 1, 3600, 600, 86400, 30);
                response.add_authority(Record::from_rdata(zone, 60, RData::SOA(soa)));
            }
        }
        response.to_vec().ok()
    }
}
