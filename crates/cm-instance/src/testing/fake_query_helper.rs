//! The conversation query helper (`guest_queries`) as the fake guest runs it: it takes the
//! scripts and the requests the way `helper.py` does, and answers each request with what the
//! fake answers to the one-shot command it stands in for. It can also fail at start, answer
//! nonsense, or take requests and never answer.

use super::fake_guest::GuestOs;
use super::guest_scripts;

#[derive(Debug, Default)]
pub(super) struct FakeHelper {
    received: Vec<u8>,
    has_sources: bool,
}

impl FakeHelper {
    /// What the helper writes back for `data`, the next bytes on its stdin.
    pub(super) fn hear(&mut self, os: &mut GuestOs, data: &[u8], is_stuck: bool) -> Vec<u8> {
        self.received.extend_from_slice(data);
        let mut written = Vec::new();
        while let Some(end) = self.received.iter().position(|byte| *byte == b'\n') {
            let header = String::from_utf8(self.received[..end].to_vec()).unwrap();
            let words: Vec<&str> = header.split(' ').collect();
            let number = |index: usize| words[index].parse::<usize>().unwrap();
            let size = if self.has_sources {
                number(3)
            } else {
                number(1) + number(2)
            };
            if self.received.len() <= end + size {
                break;
            }
            let body: Vec<u8> = self.received.drain(..=end + size).skip(end + 1).collect();
            if !self.has_sources {
                assert_eq!(words[0], "sources");
                let expected = [
                    crate::conversation_files::SCRIPT,
                    crate::conversation_list::SCRIPT,
                ]
                .concat();
                assert_eq!(
                    body,
                    expected.as_bytes(),
                    "the helper runs the real scripts"
                );
                self.has_sources = true;
                continue;
            }
            os.query_helper_requests += 1;
            if os.query_helper_hangs {
                continue;
            }
            if os.query_helper_garbles {
                written.extend_from_slice(b"nonsense\n");
                continue;
            }
            let script = match words[1] {
                "open" => crate::conversation_files::open_command(),
                "list" => crate::conversation_list::command(),
                other => panic!("the helper knows no query {other:?}"),
            };
            let reply = guest_scripts::answer(os, &script, &body, false, is_stuck);
            let limit = number(2);
            let stdout = reply.stdout.as_bytes();
            let stderr = reply.stderr.as_bytes();
            let is_cut = stdout.len() > limit || stderr.len() > limit;
            let (stdout, stderr) = (
                &stdout[..stdout.len().min(limit)],
                &stderr[..stderr.len().min(limit)],
            );
            written.extend_from_slice(
                format!(
                    "{} {} {} {} {}\n",
                    words[0],
                    reply.code,
                    u8::from(is_cut),
                    stdout.len(),
                    stderr.len()
                )
                .as_bytes(),
            );
            written.extend_from_slice(stdout);
            written.extend_from_slice(stderr);
        }
        written
    }
}
