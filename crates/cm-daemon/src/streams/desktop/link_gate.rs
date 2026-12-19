use std::collections::VecDeque;
use std::time::Duration;

use tokio::time::Instant;

/// Links passed on per stream: at most this many a minute, the same one once in a while.
const LINKS_PER_MINUTE: usize = 5;
const SAME_LINK: Duration = Duration::from_secs(10);

/// What the stream lets through: claude:// links, a few a minute, the same one once in a while.
#[derive(Default)]
pub(super) struct LinkGate {
    recent: VecDeque<(Instant, String)>,
}

impl LinkGate {
    pub(super) fn admits(&mut self, link: &str, now: Instant) -> bool {
        while self
            .recent
            .front()
            .is_some_and(|(at, _)| now.saturating_duration_since(*at) >= Duration::from_secs(60))
        {
            self.recent.pop_front();
        }
        let is_repeat = self
            .recent
            .iter()
            .any(|(at, seen)| seen == link && now.saturating_duration_since(*at) < SAME_LINK);
        if !cm_desktop_wire::is_claude_link(link)
            || is_repeat
            || self.recent.len() >= LINKS_PER_MINUTE
        {
            return false;
        }
        self.recent.push_back((now, link.to_owned()));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stream_lets_a_few_links_through_a_minute_and_no_repeats() {
        let mut gate = LinkGate::default();
        let start = Instant::now();
        assert!(gate.admits("claude://login/a", start));
        assert!(
            !gate.admits("claude://login/a", start + Duration::from_secs(1)),
            "a repeat"
        );
        assert!(
            !gate.admits("https://claude.ai/", start),
            "not a claude:// link"
        );
        assert!(gate.admits("claude://login/a", start + SAME_LINK));
        for index in 0..3 {
            assert!(gate.admits(&format!("claude://login/{index}"), start + SAME_LINK));
        }
        assert!(
            !gate.admits("claude://login/full", start + SAME_LINK),
            "five a minute"
        );
        assert!(gate.admits("claude://login/later", start + Duration::from_secs(61)));
    }
}
