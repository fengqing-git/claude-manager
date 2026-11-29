use std::collections::HashSet;

use crate::channel::{Body, ErrorCode, Message, RemoteError, Request, RequestId, Response};

/// How many of a peer's requests one side works on at once by default.
pub const MAX_CONCURRENT_REQUESTS: usize = 64;

/// The peer's requests one side is working on, so that a cancel can stop one and a peer cannot
/// pile up unbounded work.
pub struct Serving {
    in_progress: HashSet<RequestId>,
    limit: usize,
}

#[derive(Debug)]
pub enum Admission {
    Accepted,
    /// Too many requests are in progress; send this `Busy` response instead of doing the work.
    Busy(Message),
    /// The peer reused the id of a request still in progress. Ignore the request.
    Duplicate,
}

impl Default for Serving {
    fn default() -> Self {
        Self::new(MAX_CONCURRENT_REQUESTS)
    }
}

impl Serving {
    pub fn new(limit: usize) -> Self {
        Self {
            in_progress: HashSet::new(),
            limit,
        }
    }

    pub fn admit(&mut self, request: &Request) -> Admission {
        if self.in_progress.contains(&request.id) {
            return Admission::Duplicate;
        }
        if self.in_progress.len() >= self.limit {
            return Admission::Busy(Message::Response(Response {
                id: request.id,
                result: Err(RemoteError {
                    code: ErrorCode::Busy,
                    message: String::new(),
                }),
            }));
        }
        self.in_progress.insert(request.id);
        Admission::Accepted
    }

    /// Returns whether the request was still in progress, so the caller should stop its work.
    pub fn cancel(&mut self, id: RequestId) -> bool {
        self.in_progress.remove(&id)
    }

    /// The response to send, or `None` when the request was cancelled meanwhile.
    pub fn finish(&mut self, id: RequestId, result: Result<Body, RemoteError>) -> Option<Message> {
        self.in_progress
            .remove(&id)
            .then(|| Message::Response(Response { id, result }))
    }

    /// Forgets every request, as when the connection dropped; their responses can no longer
    /// be delivered.
    pub fn abandon_all(&mut self) -> Vec<RequestId> {
        let mut abandoned: Vec<RequestId> = self.in_progress.drain().collect();
        abandoned.sort();
        abandoned
    }

    pub fn len(&self) -> usize {
        self.in_progress.len()
    }

    pub fn is_empty(&self) -> bool {
        self.in_progress.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use zeroize::Zeroizing;

    use super::*;

    fn request(id: u64) -> Request {
        Request {
            id: RequestId(id),
            method: "a.b".to_owned(),
            body: Body::default(),
        }
    }

    #[test]
    fn accepts_up_to_the_limit_then_answers_busy() {
        let mut serving = Serving::new(2);
        assert!(matches!(serving.admit(&request(1)), Admission::Accepted));
        assert!(matches!(serving.admit(&request(2)), Admission::Accepted));
        let Admission::Busy(Message::Response(response)) = serving.admit(&request(3)) else {
            panic!("expected a busy response");
        };
        assert_eq!(response.id, RequestId(3));
        assert_eq!(response.result.unwrap_err().code, ErrorCode::Busy);
        assert!(serving.finish(RequestId(1), Ok(Body::default())).is_some());
        assert!(matches!(serving.admit(&request(3)), Admission::Accepted));
    }

    #[test]
    fn a_reused_id_is_reported() {
        let mut serving = Serving::default();
        serving.admit(&request(1));
        assert!(matches!(serving.admit(&request(1)), Admission::Duplicate));
    }

    #[test]
    fn a_cancelled_request_sends_no_response() {
        let mut serving = Serving::default();
        serving.admit(&request(1));
        assert!(serving.cancel(RequestId(1)));
        assert!(!serving.cancel(RequestId(1)));
        let body = Zeroizing::new(b"late".to_vec());
        assert!(serving.finish(RequestId(1), Ok(body)).is_none());
    }

    #[test]
    fn abandoning_all_forgets_every_request() {
        let mut serving = Serving::default();
        serving.admit(&request(2));
        serving.admit(&request(1));
        assert_eq!(serving.abandon_all(), vec![RequestId(1), RequestId(2)]);
        assert!(serving.is_empty());
        assert_eq!(serving.len(), 0);
    }
}
