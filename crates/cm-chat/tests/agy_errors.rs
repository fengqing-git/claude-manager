//! `agy` says the errors of the service among the words of the reply, and ends the turn as any
//! other. And where it cannot read an answer it asks on and on, and says nothing at all.

mod agy_support;

use agy_support::{START_MS, Talk, at, config, usage};
use cm_chat::agy::{AgyFact, AgyNews, AgyRefusal, AgyStart, suspension_in};
use cm_chat_proto::{ConversationState, Provider, ProviderTrouble};
use pretty_assertions::assert_eq;
use serde_json::json;

const QUOTA: &str = "Error 429, Message: You exceeded your current quota, please check your plan \
                     and billing details., Status: RESOURCE_EXHAUSTED, Details: [map[@type:type\
                     .googleapis.com/google.rpc.RetryInfo retryDelay:3600s]]";
const SUSPENDED: &str = "This service has been disabled in this account for violation of Terms of \
                         Service. Please submit an appeal to continue using this product.";

/// Said where the service has no room for the model or was asked too often, with the error itself.
fn high_traffic(error: &str) -> String {
    format!(
        "Our servers are experiencing high traffic right now, please try again in a minute. (agent \
         executor error: generating and executing: Error {error})"
    )
}

/// The same for a limit, by the status that a service without room has, too.
fn limited(wait: &str) -> String {
    high_traffic(&format!(
        "429, Message: You have exhausted your capacity on this model. Your quota will reset after \
         {wait}., Status: RESOURCE_EXHAUSTED, Details: [map[reason:RATE_LIMIT_EXCEEDED]]"
    ))
}

fn after(error: &str) -> Talk {
    let mut talk = Talk::started();
    talk.send("Go.").expect("taken");
    talk.fails(1, error);
    talk
}

/// The same, where `agy` has a sentence instead of the error.
fn after_words(said: &str) -> Talk {
    let mut talk = Talk::started();
    talk.send("Go.").expect("taken");
    talk.says(1, &format!("\n⚠ {said}\n"));
    assert_eq!(talk.items().len(), 1, "not shown as a reply");
    talk.ends(false);
    talk
}

#[test]
fn a_used_up_quota_says_which_models_and_until_when() {
    let mut talk = after(QUOTA);
    let words = "You exceeded your current quota, please check your plan and billing details.";
    assert_eq!(
        talk.news[talk.news.len() - 1],
        AgyNews::QuotaReached {
            words: words.to_owned(),
            group: Some("gemini".to_owned()),
            retry_after: Some(3600),
        }
    );
    let until = at(START_MS + 3_600_000);
    assert_eq!(
        talk.picture(),
        [
            "> Go.",
            &format!(
                "notice turn_error detail={words} group=gemini kind=usage_limit resetsAt={until}"
            ),
            "end error 0",
            "-- failed",
        ]
    );
    // Nothing goes by itself.
    talk.advance(7_200_000);
    assert_eq!(talk.prompts(), ["Go."]);
}

#[test]
fn a_service_that_was_switched_off_is_said_in_googles_own_words() {
    let error = format!("Error 403, Message: {SUSPENDED}, Status: PERMISSION_DENIED, Details: []");
    let mut talk = after(&error);
    let Some(AgyNews::Suspended { words, .. }) = talk.news.last() else {
        panic!("{:?}", talk.news);
    };
    assert_eq!(words, SUSPENDED);
    let picture = talk.picture();
    assert_eq!(
        picture[1],
        format!("notice turn_error detail={SUSPENDED} kind=suspended")
    );
}

/// `agy` may hear of it before the model is asked: as it opens a conversation, or takes a message.
#[test]
fn a_service_that_was_switched_off_may_come_as_an_answer() {
    let is_told = |talk: &Talk| {
        let last = talk.news.last();
        matches!(last, Some(AgyNews::Suspended { words, .. }) if words == SUSPENDED)
    };
    let mut talk = Talk::new(config(AgyStart::New));
    talk.fact(AgyFact::RelayOpened);
    talk.answer(&talk.sent[0]["id"].clone(), json!({ "protocolVersion": 1 }));
    let asked = talk.last("session/new").expect("asked");
    talk.refuse(&asked["id"], -32603, SUSPENDED);
    assert!(is_told(&talk), "{:?}", talk.news);
    let why = AgyRefusal::Failed(SUSPENDED.to_owned());
    assert_eq!(talk.engine.refusal(), Some(why));
    let mut talk = Talk::started();
    talk.send("Go.").expect("taken");
    let asked = talk.last("session/prompt").expect("asked");
    talk.refuse(&asked["id"], -32603, SUSPENDED);
    assert!(is_told(&talk), "{:?}", talk.news);
    let expected = format!("notice turn_error detail={SUSPENDED} kind=suspended");
    assert_eq!(talk.picture()[1], expected);
}

#[test]
fn whoever_else_hears_of_it_knows_it_too() {
    let page = "https://example.com/appeal";
    let said = format!("Error: {SUSPENDED} See {page}.");
    let suspension = suspension_in(&said).expect("it is that");
    assert_eq!(suspension.words, said);
    assert_eq!(suspension.appeal_page.as_deref(), Some(page));
    for other in ["", "not signed in; run 'agy login' to sign in", "disabled"] {
        assert_eq!(suspension_in(other), None, "{other}");
    }
}

#[test]
fn a_key_the_service_does_not_take_is_said() {
    let error = "Error 400, Message: API key not valid. Please pass a valid API key., Status: \
                 INVALID_ARGUMENT, Details: []";
    let talk = after(error);
    let words = "API key not valid. Please pass a valid API key.".to_owned();
    assert_eq!(talk.news.last(), Some(&AgyNews::KeyRefused { words }));
}

/// What a phone is told of a conversation that broke for something of the account's.
#[test]
fn what_keeps_the_account_from_going_on_stands_in_the_status() {
    let block = |talk: &Talk| {
        let status = talk.viewer.status.as_ref().expect("a status");
        let block = status.provider_block.as_deref()?;
        assert_eq!(block.account, talk.engine.chat().instance);
        assert_eq!(block.provider, Provider::Antigravity);
        Some(block.problem)
    };
    let key = "Error 400, Message: API key not valid., Status: INVALID_ARGUMENT, Details: []";
    for (error, problem) in [
        (SUSPENDED, Some(ProviderTrouble::Suspended)),
        (key, Some(ProviderTrouble::KeyRefused)),
        (QUOTA, None),
        ("the moon is in the way", None),
    ] {
        for mut talk in [after(error), after_words(error)] {
            assert_eq!(talk.state(), ConversationState::Failed);
            assert_eq!(block(&talk), problem, "{error}");
            // The person did something about it, and tries again.
            talk.send_now("Again.").expect("taken");
            assert_eq!(block(&talk), None, "{error}");
            talk.replies(3, "Here.");
            assert_eq!(talk.state(), ConversationState::Idle);
            assert_eq!(block(&talk), None, "{error}");
        }
    }
    let mut talk = Talk::started();
    talk.send("Go.").expect("taken");
    let asked = talk.last("session/prompt").expect("asked");
    talk.refuse(&asked["id"], -32000, "Authentication required");
    assert_eq!(block(&talk), Some(ProviderTrouble::SignInEnded));
    for (code, words, problem) in [
        (
            -32000,
            "Authentication required",
            Some(ProviderTrouble::SignedOut),
        ),
        (-32603, SUSPENDED, Some(ProviderTrouble::Suspended)),
        (-32603, "disk", None),
    ] {
        let mut talk = Talk::new(config(AgyStart::New));
        talk.fact(AgyFact::RelayOpened);
        talk.refuse(&talk.sent[0]["id"].clone(), code, words);
        assert!(talk.engine.is_ended());
        assert_eq!(block(&talk), problem, "{words}");
    }
}

#[test]
fn an_error_nobody_knows_is_shown_as_it_came() {
    let mut talk = after("the moon is in the way");
    assert_eq!(
        talk.picture()[1],
        "notice turn_error detail=generating and executing: the moon is in the way"
    );
    assert_eq!(talk.state(), ConversationState::Failed);
}

/// `agy` ends a turn with `said`, and nothing is wrong with the account: the person reads it with
/// `before` in front of it, and what waits goes on as behind any other error.
fn is_no_answer(said: &str, before: &str) {
    let notice = format!("notice turn_error detail={before}{said}");
    let mut talk = after_words(said);
    let is_of_account =
        |news: &AgyNews| matches!(news, AgyNews::Worked | AgyNews::QuotaReached { .. });
    assert!(!talk.news.iter().any(is_of_account), "{:?}", talk.news);
    assert_eq!(
        talk.picture(),
        ["> Go.", &notice, "end error 0", "-- failed"]
    );
    // In the midst of the work, where the answer has the count of what went well before.
    let mut talk = Talk::started();
    talk.send("Go.").expect("taken");
    talk.says(1, "I look.");
    talk.counts();
    talk.ran("call-1", "make", "made");
    talk.send("And then?").expect("taken");
    talk.says(4, &format!("\n⚠ {said}\n"));
    talk.ends(true);
    talk.replies(7, "Then that.");
    assert_eq!(
        talk.picture(),
        [
            "> Go.",
            "said I look.",
            "Bash make: done made",
            &notice,
            "end error 10",
            "> And then?",
            "said Then that.",
            "end done 10",
            "-- idle",
        ]
    );
}

#[test]
fn a_service_out_of_reach_is_no_answer() {
    for (said, before) in [
        (
            "There was a network issue connecting to the server, please try again.",
            "Connection lost · ",
        ),
        (
            "The request timed out waiting for a response from the server. Please try again.",
            "Connection lost · ",
        ),
        (
            "Unable to establish a secure connection due to a TLS certificate error. Check your \
             network proxy or system certificate settings.",
            "SSL certificate error · ",
        ),
    ] {
        is_no_answer(said, before);
    }
}

#[test]
fn a_service_that_is_overloaded_is_no_used_up_limit() {
    let full = "No capacity available for model gemini-4-neon-high on the server";
    is_no_answer(full, "Overloaded · ");
    let reason = "Details: [map[reason:MODEL_CAPACITY_EXHAUSTED] map[retryDelay:3600s]]";
    for status in ["503", "429"] {
        let error = format!("{status}, Message: {full}, Status: x, {reason}");
        is_no_answer(&high_traffic(&error), "Overloaded · ");
    }
    // A limit that is over in a moment.
    is_no_answer(&limited("30s"), "Overloaded · ");
}

/// Whatever the service had `agy` say. Others try again by what stands before the words, and no
/// service has them do that.
#[test]
fn any_other_words_of_the_service_are_shown_as_they_came() {
    is_no_answer("Verification Required", "");
    is_no_answer("This feature is not available in your location.", "");
    is_no_answer("Overloaded · come back later", "⚠ ");
    is_no_answer("Connection lost · for ever", "⚠ ");
}

/// What waits stays until the person says so, whether anybody says when there is some again.
#[test]
fn a_used_up_quota_in_words_holds_what_waits() {
    let limited = limited("1h0m0s");
    for (said, retry_after) in [
        (limited.as_str(), Some(3600)),
        (
            "You have exhausted your capacity on this model. Your quota will reset after 1h0m0s.",
            Some(3600),
        ),
        ("You have exhausted your quota on this model.", None),
        ("Your AI credits balance is too low to continue.", None),
        (
            "Your organization is out of prepaid AI credits. Contact your administrator to add \
             more credits.",
            None,
        ),
    ] {
        let mut talk = Talk::started();
        talk.send("Go.").expect("taken");
        talk.send("And then?").expect("taken");
        talk.says(1, &format!("\n⚠ {said}\n"));
        talk.ends(false);
        let news = AgyNews::QuotaReached {
            words: said.to_owned(),
            group: Some("gemini".to_owned()),
            retry_after,
        };
        assert_eq!(talk.news.last(), Some(&news));
        let until = retry_after.map(|_| format!(" resetsAt={}", at(START_MS + 3_600_000)));
        let until = until.unwrap_or_default();
        let notice =
            format!("notice turn_error detail={said} group=gemini kind=usage_limit{until}");
        let expected = [
            "> Go.",
            &notice,
            "end error 0",
            "queued And then? failed",
            "-- failed",
        ];
        assert_eq!(talk.picture(), expected);
        talk.advance(7_200_000);
        assert_eq!(talk.picture(), expected);
        assert_eq!(talk.prompts(), ["Go."]);
    }
}

/// With the way to object behind it, as Google has it said. Nothing goes out after that.
#[test]
fn a_service_that_was_switched_off_is_known_in_words() {
    let page = "https://example.com/appeal";
    let said = format!("{SUSPENDED}\n\nSubmit Appeal: {page}");
    let mut talk = Talk::started();
    talk.send("Go.").expect("taken");
    talk.send("And then?").expect("taken");
    talk.says(1, &format!("\n⚠ {said}\n"));
    talk.ends(false);
    let news = AgyNews::Suspended {
        words: said.clone(),
        appeal_page: Some(page.to_owned()),
    };
    assert_eq!(talk.news.last(), Some(&news));
    let notice = format!("notice turn_error detail={said} kind=suspended page={page}");
    let expected = [
        "> Go.",
        &notice,
        "end error 0",
        "queued And then? failed",
        "-- failed",
    ];
    assert_eq!(talk.picture(), expected);
    talk.advance(7_200_000);
    assert_eq!(talk.picture(), expected);
    assert_eq!(talk.prompts(), ["Go."]);
}

#[test]
fn who_is_signed_in_and_with_what_is_known_in_words() {
    for (said, kind) in [
        (
            "Request had invalid authentication credentials. Expected OAuth 2 access token.",
            "signed_out",
        ),
        (
            "API key not valid. Please pass a valid API key.",
            "key_refused",
        ),
    ] {
        let mut talk = after_words(said);
        let notice = format!("notice turn_error detail={said} kind={kind}");
        assert_eq!(talk.picture()[1], notice);
    }
}

/// The model's own begin with no line break, or with two, or have more around them in their step;
/// or the service's count comes behind them, or the model goes on.
#[test]
fn what_the_model_says_with_the_sign_are_words() {
    let sentence = "\n⚠ Mind the gap.\n";
    for (pieces, is_counted) in [
        (vec![sentence], true),
        (vec![sentence.trim_start()], false),
        (vec![sentence.trim_end()], false),
        (vec!["\n\n⚠ Mind the gap.\n"], false),
        (vec!["It says: ", sentence], false),
        (vec![sentence, "No more."], false),
    ] {
        for words in [pieces.clone(), vec![&*pieces.concat()]] {
            let mut talk = Talk::started();
            talk.send("What does it say?").expect("taken");
            for piece in &words {
                talk.says(1, piece);
            }
            if is_counted {
                talk.counts();
            }
            talk.ends(true);
            let said = format!("said {}", pieces.concat().trim_start());
            let expected = ["> What does it say?", &said, "end done 10", "-- idle"];
            assert_eq!(talk.picture(), expected, "{words:?}");
        }
    }
    let mut talk = Talk::started();
    talk.send("What does it say?").expect("taken");
    talk.says(1, sentence);
    talk.asks("1", "call-1", "echo on");
    assert_eq!(talk.picture()[1], "said ⚠ Mind the gap.\n");
}

/// Its turn is `end_turn` as well: that alone is no proof that the account works.
#[test]
fn only_a_turn_with_an_answer_says_that_the_account_works() {
    for error in [QUOTA, "the moon is in the way"] {
        let talk = after(error);
        assert!(!talk.news.contains(&AgyNews::Worked), "{error}");
    }
    let mut talk = Talk::started();
    talk.send("Go.").expect("taken");
    talk.replies(1, "Gone.");
    assert_eq!(talk.news.last(), Some(&AgyNews::Worked));
}

#[test]
fn words_that_quote_an_error_are_words() {
    let mark = "⚠ agent executor error: generating and executing: Error 429, Message: x";
    // In the midst of an answer, and at its very start with the service's count behind it.
    for (words, is_counted) in [
        (format!("It printed: {mark}"), false),
        (mark.to_owned(), true),
    ] {
        let mut talk = Talk::started();
        talk.send("What did it print?").expect("taken");
        talk.says(1, &words);
        if is_counted {
            talk.counts();
        }
        talk.ends(true);
        let said = format!("said {words}");
        let expected = ["> What did it print?", &said, "end done 10", "-- idle"];
        assert_eq!(talk.picture(), expected);
    }
    // And with more to come behind it.
    let mut talk = Talk::started();
    talk.send("What did it print?").expect("taken");
    talk.says(1, mark);
    talk.asks("1", "call-1", "echo on");
    assert_eq!(talk.waiting_cards().len(), 1);
    assert_eq!(talk.picture()[1], format!("said {mark}"));
}

#[test]
fn the_mark_may_come_in_pieces() {
    let mut talk = Talk::started();
    talk.send("Go.").expect("taken");
    for piece in [
        "\n⚠ agent ",
        "executor error: ",
        "generating and executing: ",
        "Error 418, Message: Tea",
    ] {
        talk.says(1, piece);
        assert_eq!(talk.items().len(), 1, "not shown as a reply");
    }
    talk.says(1, ", Status: 418, Details: []\n");
    talk.ends(false);
    assert_eq!(talk.state(), ConversationState::Failed);
    let picture = talk.picture();
    assert!(
        !picture.iter().any(|line| line.starts_with("said")),
        "{picture:?}"
    );
}

/// A service whose answers `agy` cannot read: ten to thirty seconds apart the same comes again,
/// each time as one more step, and every time is paid for.
#[test]
fn words_that_quote_an_error_may_take_their_time() {
    let mut talk = Talk::started();
    talk.send("What did it say?").expect("taken");
    let mut expected = String::from("⚠ agent executor error: is what it says.");
    talk.says(1, &expected);
    for piece in 0..12 {
        talk.advance(1_000);
        let words = format!(" Piece {piece}.");
        talk.says(1, &words);
        expected.push_str(&words);
    }
    assert_eq!(talk.last("session/cancel"), None);
    talk.counts();
    talk.ends(true);
    assert_eq!(talk.picture()[1], format!("said {expected}"));
}

#[test]
fn an_answer_that_comes_again_and_again_is_stopped() {
    let mut talk = Talk::started();
    // The service's counts are known to come.
    talk.send("Hello.").expect("taken");
    talk.replies(1, "Hello.");
    talk.send("Go.").expect("taken");
    for (step, wait) in [(3, 11_000), (5, 12_000), (7, 14_000)] {
        talk.says(step, "Gone.");
        talk.advance(wait);
        assert_eq!(talk.last("session/cancel"), None);
    }
    talk.says(9, "Gone.");
    assert!(talk.last("session/cancel").is_some());
    let prompt = talk.last("session/prompt").unwrap();
    talk.says(11, "Gone.");
    talk.answer(&prompt["id"], json!({ "stopReason": "cancelled" }));
    talk.advance(60_000);
    assert_eq!(talk.prompts(), ["Hello.", "Go."], "nothing is sent again");
    let picture = talk.picture();
    assert_eq!(picture[3..5], ["> Go.", "said Gone."]);
    assert!(
        picture[5].starts_with("notice turn_error detail="),
        "{picture:?}"
    );
    assert!(picture[5].ends_with("kind=kept_retrying"), "{picture:?}");
    assert_eq!(picture[6..], ["end error 0", "-- failed"]);
}

#[test]
fn one_that_is_good_at_last_takes_the_place_of_the_bad() {
    let mut talk = Talk::started();
    talk.send("Hello.").expect("taken");
    talk.replies(1, "Hello.");
    talk.send("Go.").expect("taken");
    talk.says(3, "Half of");
    talk.advance(4_000);
    talk.replies(5, "Half of it, and the rest.");
    let expected = [
        "> Go.",
        "said Half of it, and the rest.",
        "end done 10",
        "-- idle",
    ];
    assert_eq!(talk.picture()[3..], expected);
}

#[test]
fn answers_with_nothing_in_them_are_stopped() {
    let mut talk = Talk::started();
    talk.send("Go.").expect("taken");
    for count in 1..=11 {
        assert_eq!(talk.last("session/cancel"), None, "{count}");
        talk.counts();
    }
    assert!(talk.last("session/cancel").is_some());
}

/// A normal turn: something is done between any two answers.
#[test]
fn a_long_turn_is_no_repetition() {
    let mut talk = Talk::started();
    talk.send("Go.").expect("taken");
    for step in 0..30 {
        talk.says(step * 4 + 1, "One more.");
        talk.counts();
        talk.ran(&format!("call-{step}"), "make", "made");
    }
    talk.says(200, "Done.");
    talk.counts();
    let prompt = talk.last("session/prompt").unwrap();
    talk.answer(
        &prompt["id"],
        json!({ "stopReason": "end_turn", "usage": usage() }),
    );
    assert_eq!(talk.last("session/cancel"), None);
    let said = talk.items().len();
    assert_eq!(said, 1 + 30 * 2 + 1 + 1);
}
