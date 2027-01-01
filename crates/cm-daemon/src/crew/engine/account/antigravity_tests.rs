use cm_proto::{ProviderSetup, TeamQuotaWindow};
use pretty_assertions::assert_eq;

use super::super::codex::tests::conversation;
use super::super::turns::UsedUp;
use super::*;
use crate::crew::fake_agy::{GEMINI, OTHER, group, quota, signed_in, status, with_key};
use crate::mcp::session::{TOOLS_LATE, tools_late};

const WORDS: &str = "said by the service";
const NOT_REACHED: &str = "Connection lost \u{b7} There was a network issue connecting to the \
                           server, please try again.";
const NO_ANSWER: &str = "Connection lost \u{b7} The request timed out waiting for a response from \
                         the server. Please try again.";
const NO_ROOM: &str = "Overloaded \u{b7} Error 429, Message: No capacity available for this model \
                       on the server, Status: RESOURCE_EXHAUSTED, Details: \
                       [MODEL_CAPACITY_EXHAUSTED]";
const USED_UP: &str = "Error 429, Message: You have exhausted your capacity on this model, Status: \
                       RESOURCE_EXHAUSTED, Details: [QUOTA_EXHAUSTED]";
const NO_CERTIFICATE: &str = "SSL certificate error \u{b7} Unable to establish a secure \
                              connection due to a TLS certificate error. Check your network \
                              proxy or system certificate settings.";

fn problem(end: End) -> Result<(CrewProblem, String), End> {
    match end {
        End::Unavailable { problem, detail } => Ok((problem, detail)),
        other => Err(other),
    }
}

fn after(minutes: i64) -> Timestamp {
    Timestamp::now() + SignedDuration::from_mins(minutes)
}

fn has(problem: ProviderProblem) -> ProviderStatus {
    ProviderStatus {
        problem: Some(problem),
        ..status(signed_in())
    }
}

fn of(trouble: Trouble) -> Failure {
    Failure {
        words: WORDS.into(),
        trouble: Some(trouble),
        ..Failure::default()
    }
}

fn by_words(words: &str) -> Failure {
    Failure {
        words: words.into(),
        ..Failure::default()
    }
}

fn used_up(group: &str, until: Option<Timestamp>) -> Failure {
    Failure {
        words: WORDS.into(),
        limit: Some(UsedUp {
            until,
            window: Some(TeamQuotaWindow::FiveHour),
        }),
        group: Some(group.into()),
        ..Failure::default()
    }
}

#[test]
fn only_what_a_try_cannot_mend_is_known_before_it() {
    let known = |status| known_problem(Some(&status)).map(|known| known.problem);
    let missing = known_problem(None).map(|known| known.problem);
    assert_eq!(missing, Some(CrewProblem::ProgramMissing));
    let ended = ProviderSignIn::Ended { email: None };
    for out in [ProviderSignIn::SignedOut, ProviderSignIn::LeftBehind, ended] {
        assert_eq!(known(status(out)), Some(CrewProblem::SignedOut));
    }
    for sign_in in [
        signed_in(),
        with_key(),
        ProviderSignIn::Unread,
        ProviderSignIn::Unknown,
    ] {
        assert_eq!(known(status(sign_in)), None);
    }
    let broken = ProviderStatus {
        setup: ProviderSetup::Failed {
            error: ApiError::new(ErrorCode::ProviderNotInstalled, "no room on the disk"),
        },
        ..status(signed_in())
    };
    assert_eq!(known(broken), None, "it is installed anew");
}

#[test]
fn what_the_account_knows_against_it_keeps_it_from_trying_and_says_whose_it_is() {
    let at = Timestamp::now();
    let words = || WORDS.to_owned();
    let suspended = ProviderProblem::Suspended {
        words: words(),
        appeal_page: None,
        at,
    };
    let refused = ProviderProblem::KeyRefused { words: words(), at };
    let settings = ProviderProblem::SettingsBroken {
        file: "settings.json".into(),
        words: Some("apiKey = \"example-key\"".into()),
    };
    for (known, problem, part) in [
        (
            suspended,
            CrewProblem::CannotStart,
            "switched Antigravity off",
        ),
        (refused, CrewProblem::SignedOut, "key"),
        (settings, CrewProblem::CannotStart, "settings.json"),
    ] {
        let found = known_problem(Some(&has(known))).expect("it is known");
        assert_eq!(found.problem, problem);
        assert!(found.detail.contains(part), "{}", found.detail);
        assert!(found.detail.contains("Antigravity"), "{}", found.detail);
        assert!(!found.detail.contains("Claude"), "{}", found.detail);
        assert!(!found.detail.contains("example-key"), "{}", found.detail);
    }
}

#[test]
fn a_refused_start_says_what_to_mend() {
    let said = |code| of_error(&ApiError::new(code, WORDS), None);
    for (code, expected) in [
        (ErrorCode::ProviderSignedOut, CrewProblem::SignedOut),
        (ErrorCode::ProviderKeyRefused, CrewProblem::SignedOut),
        (ErrorCode::ProviderNotInstalled, CrewProblem::ProgramMissing),
        (ErrorCode::ProviderMissing, CrewProblem::ProgramMissing),
        (ErrorCode::ProviderSuspended, CrewProblem::CannotStart),
        (ErrorCode::ProviderSettingsBroken, CrewProblem::CannotStart),
    ] {
        let (problem, detail) = problem(said(code)).unwrap();
        assert_eq!(problem, expected, "{code}");
        assert!(detail.contains("Antigravity"), "{detail}");
    }
    assert_eq!(said(ErrorCode::ChatLimitReached), End::ChatsFull);
    let gone = said(ErrorCode::ProviderConversationMissing);
    assert!(matches!(gone, End::ConversationGone { .. }), "{gone:?}");
    let reached = said(ErrorCode::ProviderQuotaReached);
    assert!(matches!(reached, End::Limit { .. }), "{reached:?}");
    let slow = End::CannotStart {
        detail: "Antigravity did not start".into(),
    };
    let error = ApiError::new(ErrorCode::ProviderFailed, "Antigravity did not start");
    assert_eq!(of_error(&error, None), slow);
    assert!(ends::is_slow_start("Antigravity did not start"));
}

/// Nobody sees a card in a member's conversation: it says where the person answers.
#[test]
fn a_folder_nobody_agreed_to_is_named_with_where_to_say_so() {
    let error = ApiError::new(ErrorCode::ProviderFolderNotTrusted, "not trusted")
        .with_param("folder", "/Users/me/site");
    let End::Exited { detail } = of_error(&error, None) else {
        panic!("nothing tries that again by itself");
    };
    assert!(detail.contains("/Users/me/site"), "{detail}");
    assert!(detail.contains("conversation"), "{detail}");
}

/// `run::busy` knows it by these words alone, and tries the task again as it is.
#[test]
fn one_whose_tools_were_late_is_tried_again() {
    let late = End::CannotStart {
        detail: TOOLS_LATE.into(),
    };
    assert_eq!(of_error(&tools_late(), None), late);
    let refused = conversation(Some(ErrorCode::Busy), None);
    for went_live in [false, true] {
        let end = of_ended(&refused, Some(tools_late()), None, None, went_live);
        assert_eq!(end, late);
    }
}

#[test]
fn a_used_up_group_is_named_with_when_it_is_over() {
    let (soon, other) = (after(40), after(90));
    let read = quota(vec![
        group(GEMINI, 100, Some(soon)),
        group(OTHER, 100, Some(other)),
    ]);
    let said = |failure: &Failure, quota| match of_turn(failure, quota) {
        End::Limit { until, detail } => (until, detail),
        end => panic!("{end:?}"),
    };
    let named = after(5);
    let (until, detail) = said(&used_up(GEMINI, Some(named)), Some(&read));
    assert_eq!(until, Some(named), "the service said so itself");
    assert!(detail.contains("Antigravity's Gemini models"), "{detail}");
    assert!(detail.contains(WORDS), "{detail}");
    let (until, detail) = said(&used_up(OTHER, None), Some(&read));
    assert_eq!(until, Some(other), "as its quota was read");
    assert!(detail.contains("Claude/GPT"), "{detail}");
    let (until, detail) = said(&used_up(OTHER, None), None);
    assert_eq!(until, None);
    assert!(detail.contains("nobody said until when"), "{detail}");
    // Over in a moment is no end nobody knows.
    let now = Timestamp::now();
    let (until, _) = said(&used_up(GEMINI, Some(now)), None);
    assert!(until.is_some_and(|until| until > now + SignedDuration::from_secs(50)));
}

#[test]
fn what_the_service_turned_down_is_never_tried_again_by_itself() {
    for (trouble, expected) in [
        (Trouble::Suspended, CrewProblem::CannotStart),
        (Trouble::KeyRefused, CrewProblem::SignedOut),
        (Trouble::SignedOut, CrewProblem::SignedOut),
    ] {
        let (problem, detail) = problem(of_turn(&of(trouble), None)).unwrap();
        assert_eq!(problem, expected);
        assert!(detail.contains("Antigravity"), "{detail}");
        assert!(!detail.contains("Claude"), "{detail}");
    }
    for failure in [
        of(Trouble::KeptRetrying),
        by_words("API Error: 503 \u{b7} Service Unavailable"),
        by_words("You've hit your usage limit"),
        by_words("Please run /login"),
        by_words("anything else"),
        by_words(""),
    ] {
        let end = of_turn(&failure, None);
        assert!(matches!(end, End::Exited { .. }), "{failure:?}: {end:?}");
    }
}

#[test]
fn only_what_is_over_by_itself_is_tried_again() {
    for words in [NOT_REACHED, NO_ANSWER, NO_ROOM] {
        let failure = by_words(words);
        assert!(passes(&failure), "{words}");
        let detail = words.to_owned();
        assert_eq!(of_turn(&failure, None), End::Transient { detail });
    }
    for words in [
        NO_CERTIFICATE,
        USED_UP,
        "Connection lost",
        "API Error: 503 \u{b7} The model is overloaded.",
        &format!("Error 400, Message: {NOT_REACHED}"),
        &format!("API Error: 503 \u{b7} {NO_ROOM}"),
    ] {
        let failure = by_words(words);
        assert!(!passes(&failure), "{words}");
        let end = of_turn(&failure, None);
        assert!(matches!(end, End::Exited { .. }), "{words}: {end:?}");
    }
}

/// The service answers 429 to both: one is over in a minute, the other when it says.
#[test]
fn a_model_without_room_just_now_is_no_used_up_limit() {
    let no_room = by_words(NO_ROOM);
    assert!(passes(&no_room));
    let end = of_turn(&no_room, None);
    assert!(matches!(end, End::Transient { .. }), "{end:?}");

    let resets_at = after(90);
    let limit = Failure {
        words: USED_UP.into(),
        ..used_up(GEMINI, Some(resets_at))
    };
    assert!(!passes(&limit));
    let End::Limit { until, detail } = of_turn(&limit, None) else {
        panic!("it rests until then");
    };
    assert_eq!(until, Some(resets_at));
    assert!(detail.contains("RESOURCE_EXHAUSTED"), "{detail}");
}

#[test]
fn what_the_notice_says_comes_before_words_of_what_passes() {
    for words in [NOT_REACHED, NO_ROOM] {
        let in_those_words = |failure: Failure| Failure {
            words: words.into(),
            ..failure
        };
        for trouble in [
            Trouble::Suspended,
            Trouble::KeyRefused,
            Trouble::SignedOut,
            Trouble::KeptRetrying,
        ] {
            let failure = in_those_words(of(trouble));
            assert!(!passes(&failure), "{failure:?}");
            let end = of_turn(&failure, None);
            let is_left_alone = matches!(end, End::Unavailable { .. } | End::Exited { .. });
            assert!(is_left_alone, "{failure:?}: {end:?}");
        }
        let failure = in_those_words(used_up(GEMINI, Some(after(5))));
        assert!(!passes(&failure), "{failure:?}");
        let end = of_turn(&failure, None);
        assert!(matches!(end, End::Limit { .. }), "{failure:?}: {end:?}");
    }
}

#[test]
fn a_conversation_that_ended_by_itself_says_why_as_far_as_anybody_knows() {
    let account = status(signed_in());
    let quiet = conversation(None, None);
    let end = of_ended(&quiet, None, Some(&account), None, true);
    let End::Transient { detail } = end else {
        panic!("it was open, and is there still: {end:?}");
    };
    assert_eq!(detail, LOST);
    let end = of_ended(&quiet, None, Some(&account), None, false);
    let End::CannotStart { detail } = end else {
        panic!("it never was open: {end:?}");
    };
    assert_eq!(detail, "Antigravity did not start");

    let out = status(ProviderSignIn::SignedOut);
    let end = of_ended(&quiet, None, Some(&out), None, true);
    assert_eq!(problem(end).unwrap().0, CrewProblem::SignedOut);

    // The runner says of each what it was refused for, as a start does.
    let full = ApiError::new(ErrorCode::ChatLimitReached, "at most 2");
    let refused = conversation(Some(full.code), None);
    let end = of_ended(&refused, Some(full), Some(&account), None, true);
    assert_eq!(end, End::ChatsFull);
}
