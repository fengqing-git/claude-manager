//! What keeps the board from becoming noise (〈防吵與預算〉): open questions, posts an hour, and
//! the same words said again.

use cm_proto::{ApiError, CrewPostKind, MAX_CREW_OPEN_QUESTIONS, MAX_CREW_POSTS_PER_HOUR};
use cm_store::CrewPostRecord;
use jiff::{SignedDuration, Timestamp};

use super::record::{Party, kind_of, paths_of};
use crate::crew::directory::validate::invalid;

/// How far back posts count against the hour's.
pub(super) const RATE_WINDOW: SignedDuration = SignedDuration::from_hours(1);
/// The same words from the same author within this are not sent again.
const REPEAT_WINDOW: SignedDuration = SignedDuration::from_mins(30);

/// What a post says, to tell it from what was said before.
pub(super) struct Said<'a> {
    pub(super) author: &'a Party,
    pub(super) kind: CrewPostKind,
    pub(super) text: &'a str,
    /// The thread it joins: the same short answer in another thread is no repeat.
    pub(super) thread: Option<&'a str>,
    /// Of an answer, the `seq` of its thread's last question: the same words before that
    /// answered another one.
    pub(super) question: Option<i64>,
}

/// The `seq` of the last question in a thread's posts, whoever asked it.
pub(super) fn last_question(posts: &[CrewPostRecord]) -> Option<i64> {
    posts
        .iter()
        .rev()
        .find(|post| kind_of(post) == CrewPostKind::Question)
        .map(|post| post.seq)
}

/// The earlier post of the same author, kind and words, when one is recent enough.
pub(super) fn duplicate(
    recent: &[CrewPostRecord],
    said: &Said<'_>,
    now: Timestamp,
) -> Option<CrewPostRecord> {
    if matches!(said.kind, CrewPostKind::Claim | CrewPostKind::System) {
        return None;
    }
    let since = now
        .checked_sub(REPEAT_WINDOW)
        .unwrap_or(Timestamp::UNIX_EPOCH);
    recent
        .iter()
        .rev()
        .find(|post| {
            post.created_at >= since
                && Party::author_of(post) == *said.author
                && kind_of(post) == said.kind
                && post.text.trim() == said.text.trim()
                && said.thread.is_none_or(|thread| post.thread == thread)
                && said.question.is_none_or(|question| post.seq > question)
        })
        .cloned()
}

/// A member's posts in the last hour leave room for this one: 20 posts, and claims 20 paths
/// apart from them.
pub(super) fn within(
    recent: &[CrewPostRecord],
    kind: CrewPostKind,
    paths: usize,
    now: Timestamp,
) -> Result<(), ApiError> {
    let since = now
        .checked_sub(RATE_WINDOW)
        .unwrap_or(Timestamp::UNIX_EPOCH);
    let in_hour: Vec<&CrewPostRecord> = recent
        .iter()
        .filter(|post| post.created_at >= since)
        .collect();
    let limit = MAX_CREW_POSTS_PER_HOUR as usize;
    if kind == CrewPostKind::Claim {
        let claims: Vec<&&CrewPostRecord> = in_hour
            .iter()
            .filter(|post| kind_of(post) == CrewPostKind::Claim)
            .collect();
        let claimed: usize = claims.iter().map(|post| paths_of(post).len()).sum();
        if claimed + paths > limit {
            let oldest = claims.first().map(|post| post.created_at);
            return Err(too_many(
                format!("claims name at most {limit} paths an hour"),
                oldest,
                now,
            ));
        }
        return Ok(());
    }
    let posts: Vec<&&CrewPostRecord> = in_hour
        .iter()
        .filter(|post| kind_of(post) != CrewPostKind::Claim)
        .collect();
    if posts.len() >= limit {
        let oldest = posts.first().map(|post| post.created_at);
        return Err(too_many(
            format!("a task posts at most {limit} times an hour"),
            oldest,
            now,
        ));
    }
    Ok(())
}

/// A task asks at most 3 questions nobody answered yet.
pub(super) fn open_questions(open: usize) -> Result<(), ApiError> {
    if open >= MAX_CREW_OPEN_QUESTIONS {
        return Err(invalid(
            "kind",
            "too_many_questions",
            format!(
                "you have {MAX_CREW_OPEN_QUESTIONS} questions nobody answered yet: wait for an \
                 answer (wait with answer), or go on without one"
            ),
        ));
    }
    Ok(())
}

fn too_many(what: String, oldest: Option<Timestamp>, now: Timestamp) -> ApiError {
    let minutes = oldest
        .and_then(|oldest| oldest.checked_add(RATE_WINDOW).ok())
        .map_or(60, |free| {
            let seconds = free.duration_since(now).as_secs().max(0);
            (seconds + 59) / 60
        })
        .max(1);
    invalid(
        "kind",
        "too_many_posts",
        format!("{what}: post again in {minutes} minutes"),
    )
    .with_param("minutes", minutes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(
        id: &str,
        kind: &str,
        text: &str,
        paths: &str,
        seconds_ago: i64,
        now: Timestamp,
    ) -> CrewPostRecord {
        CrewPostRecord {
            seq: 0,
            id: id.into(),
            thread: "hhhh".into(),
            goal: "oaaaaa".into(),
            kind: kind.into(),
            author: "task".into(),
            author_task: Some("taaaaa".into()),
            author_member: None,
            author_name: None,
            is_to_all: false,
            paths: paths.into(),
            text: text.into(),
            fact: None,
            due_at: None,
            due_left: None,
            created_at: now
                .checked_sub(SignedDuration::from_secs(seconds_ago))
                .unwrap(),
            from_text: false,
        }
    }

    #[test]
    fn the_same_words_within_half_an_hour_are_not_sent_again() {
        let now = Timestamp::now();
        let author = Party::Task("taaaaa".into());
        let said = |author, kind, text, thread| Said {
            author,
            kind,
            text,
            thread,
            question: None,
        };
        let recent = [post("p1", "warning", "API changed", "[]", 600, now)];
        let warning = said(&author, CrewPostKind::Warning, " API changed ", None);
        let found = duplicate(&recent, &warning, now);
        assert_eq!(found.map(|post| post.id).as_deref(), Some("p1"));
        let in_thread = said(&author, CrewPostKind::Warning, "API changed", Some("hhhh"));
        assert!(duplicate(&recent, &in_thread, now).is_some());
        let elsewhere = said(
            &author,
            CrewPostKind::Warning,
            "API changed",
            Some("hother"),
        );
        assert!(
            duplicate(&recent, &elsewhere, now).is_none(),
            "another thread"
        );
        let question = said(&author, CrewPostKind::Question, "API changed", None);
        assert!(duplicate(&recent, &question, now).is_none());
        let other = Party::Task("tbbbbb".into());
        assert!(
            duplicate(
                &recent,
                &said(&other, CrewPostKind::Warning, "API changed", None),
                now
            )
            .is_none()
        );
        let old = [post("p1", "warning", "API changed", "[]", 1900, now)];
        assert!(duplicate(&old, &warning, now).is_none());
    }

    #[test]
    fn the_same_answer_to_the_next_question_is_no_repeat() {
        let now = Timestamp::now();
        let author = Party::Task("taaaaa".into());
        let kept = |seq, kind, text| CrewPostRecord {
            seq,
            ..post("p1", kind, text, "[]", 60, now)
        };
        let mut posts = vec![kept(4, "question", "Port 80?"), kept(5, "answer", "yes")];
        let is_repeat = |posts: &[CrewPostRecord]| {
            let said = Said {
                author: &author,
                kind: CrewPostKind::Answer,
                text: "yes",
                thread: Some("hhhh"),
                question: last_question(posts),
            };
            duplicate(posts, &said, now).is_some()
        };
        assert!(is_repeat(&posts), "the same question, answered twice");
        posts.push(kept(8, "question", "And TLS?"));
        assert!(!is_repeat(&posts));
        posts.push(kept(9, "answer", "yes"));
        assert!(is_repeat(&posts));
    }

    #[test]
    fn twenty_posts_an_hour_and_claims_count_their_paths_apart() {
        let now = Timestamp::now();
        let mut recent: Vec<CrewPostRecord> = (0..19)
            .map(|number| {
                post(
                    &format!("p{number}"),
                    "warning",
                    "x",
                    "[]",
                    3000 - number,
                    now,
                )
            })
            .collect();
        assert!(within(&recent, CrewPostKind::Warning, 0, now).is_ok());
        recent.push(post("p19", "question", "x", "[]", 100, now));
        let refused = within(&recent, CrewPostKind::Warning, 0, now).unwrap_err();
        assert_eq!(refused.param("reason"), Some("too_many_posts"));
        assert!(
            refused.message.contains("post again in 10 minutes"),
            "{}",
            refused.message
        );
        assert!(
            within(&recent, CrewPostKind::Claim, 20, now).is_ok(),
            "claims apart"
        );
        let claims = [post("c1", "claim", "", r#"["a","b","c"]"#, 60, now)];
        assert!(within(&claims, CrewPostKind::Claim, 17, now).is_ok());
        assert!(within(&claims, CrewPostKind::Claim, 18, now).is_err());
    }

    #[test]
    fn three_open_questions_at_most() {
        assert!(open_questions(2).is_ok());
        assert!(open_questions(3).is_err());
    }
}
