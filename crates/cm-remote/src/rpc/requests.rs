use std::collections::HashMap;
use std::time::Instant;

use crate::channel::{Body, Message, RemoteError, Request, RequestId, Response};

/// The requests one side sent and still waits on, each with whatever the caller needs to
/// deliver its outcome.
pub struct Requests<T> {
    next_id: u64,
    pending: HashMap<RequestId, Pending<T>>,
}

struct Pending<T> {
    deadline: Instant,
    context: T,
}

impl<T> Default for Requests<T> {
    fn default() -> Self {
        Self {
            next_id: 1,
            pending: HashMap::new(),
        }
    }
}

impl<T> Requests<T> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Gives a new request an id and returns the message to send. If the channel refuses it,
    /// [`Requests::cancel`] the id.
    pub fn start(
        &mut self,
        method: impl Into<String>,
        body: Body,
        deadline: Instant,
        context: T,
    ) -> (RequestId, Message) {
        let id = RequestId(self.next_id);
        // Ids are never 0 and are not reused within any realistic session.
        self.next_id = self.next_id.checked_add(1).unwrap_or(1);
        self.pending.insert(id, Pending { deadline, context });
        let request = Request {
            id,
            method: method.into(),
            body,
        };
        (id, Message::Request(request))
    }

    /// Matches a response to its request. A response nobody waits for any more, because its
    /// request timed out or was cancelled, returns `None`.
    pub fn complete(&mut self, response: Response) -> Option<(T, Result<Body, RemoteError>)> {
        let pending = self.pending.remove(&response.id)?;
        Some((pending.context, response.result))
    }

    /// Stops waiting for a request. Send the returned message so the other side can stop too.
    pub fn cancel(&mut self, id: RequestId) -> Option<(T, Message)> {
        let pending = self.pending.remove(&id)?;
        Some((pending.context, Message::Cancel(id)))
    }

    /// Removes and returns the requests whose deadline has passed.
    pub fn expire(&mut self, now: Instant) -> Vec<(RequestId, T)> {
        let expired: Vec<RequestId> = self
            .pending
            .iter()
            .filter(|(_, pending)| pending.deadline <= now)
            .map(|(id, _)| *id)
            .collect();
        let mut timed_out: Vec<(RequestId, T)> = expired
            .into_iter()
            .filter_map(|id| {
                self.pending
                    .remove(&id)
                    .map(|pending| (id, pending.context))
            })
            .collect();
        timed_out.sort_by_key(|(id, _)| *id);
        timed_out
    }

    /// When [`Requests::expire`] next has something to do.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.pending.values().map(|pending| pending.deadline).min()
    }

    /// Gives up on every request, as when the connection dropped. Ids keep counting up, so a
    /// late response from the old session cannot complete a new request.
    pub fn abandon_all(&mut self) -> Vec<(RequestId, T)> {
        let mut abandoned: Vec<(RequestId, T)> = self
            .pending
            .drain()
            .map(|(id, pending)| (id, pending.context))
            .collect();
        abandoned.sort_by_key(|(id, _)| *id);
        abandoned
    }

    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use zeroize::Zeroizing;

    use super::*;
    use crate::channel::ErrorCode;

    fn ok(id: RequestId, body: &[u8]) -> Response {
        Response {
            id,
            result: Ok(Zeroizing::new(body.to_vec())),
        }
    }

    #[test]
    fn ids_count_up_and_responses_find_their_request() {
        let now = Instant::now();
        let mut requests = Requests::new();
        let (first, message) = requests.start("a.b", Body::default(), now, "first");
        let (second, _) = requests.start("a.c", Body::default(), now, "second");
        assert_eq!((first, second), (RequestId(1), RequestId(2)));
        assert!(matches!(
            message,
            Message::Request(Request {
                id: RequestId(1),
                ..
            })
        ));

        let (context, result) = requests.complete(ok(second, b"two")).unwrap();
        assert_eq!(context, "second");
        assert_eq!(result.unwrap().as_slice(), b"two");
        assert_eq!(requests.len(), 1);
        assert!(requests.complete(ok(second, b"again")).is_none());
    }

    #[test]
    fn errors_are_delivered_as_they_came() {
        let mut requests = Requests::new();
        let (id, _) = requests.start("a.b", Body::default(), Instant::now(), ());
        let response = Response {
            id,
            result: Err(RemoteError {
                code: ErrorCode::Forbidden,
                message: "no".to_owned(),
            }),
        };
        let (_, result) = requests.complete(response).unwrap();
        assert_eq!(result.unwrap_err().code, ErrorCode::Forbidden);
    }

    #[test]
    fn requests_time_out_by_the_time_the_caller_gives() {
        let start = Instant::now();
        let mut requests = Requests::new();
        let (short, _) = requests.start("a", Body::default(), start + Duration::from_secs(5), 1);
        let (long, _) = requests.start("b", Body::default(), start + Duration::from_secs(30), 2);
        assert_eq!(
            requests.next_deadline(),
            Some(start + Duration::from_secs(5))
        );
        assert!(requests.expire(start + Duration::from_secs(4)).is_empty());
        assert_eq!(
            requests.expire(start + Duration::from_secs(5)),
            vec![(short, 1)]
        );
        assert_eq!(
            requests.next_deadline(),
            Some(start + Duration::from_secs(30))
        );
        assert!(requests.complete(ok(short, b"late")).is_none());
        assert!(requests.complete(ok(long, b"in time")).is_some());
        assert_eq!(requests.next_deadline(), None);
    }

    #[test]
    fn a_cancelled_request_yields_a_cancel_message_and_ignores_its_response() {
        let mut requests = Requests::new();
        let (id, _) = requests.start("a", Body::default(), Instant::now(), "ctx");
        let (context, message) = requests.cancel(id).unwrap();
        assert_eq!(context, "ctx");
        assert!(matches!(message, Message::Cancel(cancelled) if cancelled == id));
        assert!(requests.cancel(id).is_none());
        assert!(requests.complete(ok(id, b"")).is_none());
    }

    #[test]
    fn abandoning_all_keeps_ids_from_being_reused() {
        let mut requests = Requests::new();
        let now = Instant::now();
        requests.start("a", Body::default(), now, 'a');
        requests.start("b", Body::default(), now, 'b');
        let abandoned = requests.abandon_all();
        assert_eq!(abandoned, vec![(RequestId(1), 'a'), (RequestId(2), 'b')]);
        assert!(requests.is_empty());
        let (next, _) = requests.start("c", Body::default(), now, 'c');
        assert_eq!(next, RequestId(3));
    }
}
