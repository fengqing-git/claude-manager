//! A used-up limit ends a turn: what waits is kept until the person sends it, whatever happens
//! meanwhile. The CLI's words and the order of its events are as Claude Code 2.1.356 gave them.

mod support;

use cm_chat::conversation::{Config, Fact, Input, PersonMessages};
use cm_chat_proto::desktop::DesktopUsageLimit;
use cm_chat_proto::{ChatCommandResult, ItemBody, notice};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::typing::{entered, filled, queue_texts, queued};
use support::{Harness, START_MS, at, config, event, turn_end, turn_start};

const USED_UP: &str = "You've hit your 5-hour limit \u{b7} resets 11am (Asia/Taipei)";
const HOUR: i64 = 3_600_000;
const RESETS: i64 = START_MS + HOUR;

fn usage(percent: u32) -> Value {
    let resets_at = at(RESETS).to_string();
    event(
        json!({ "kind": "usage", "rateLimits": [{ "kind": "five_hour", "percentUsed": percent, "resetsAt": resets_at }] }),
    )
}

fn failed(turn: &str, detail: &str) -> Value {
    event(json!({ "kind": "turn_end", "turn": turn, "reason": "error", "detail": detail }))
}

/// Messages wait behind a turn, which `detail` ends.
fn waiting_behind(mut harness: Harness, detail: &str) -> Harness {
    harness.line(turn_start("t1"));
    harness.send("k1", "one").ok();
    harness.send("k2", "two").ok();
    harness.lines(vec![
        usage(100),
        failed("t1", detail),
        event(json!({ "kind": "usage", "rateLimits": [] })),
    ]);
    harness
}

fn kept() -> Harness {
    waiting_behind(Harness::started(), USED_UP)
}

/// Kept for a limit nobody knows the end of.
fn kept_for_no_one_knows_how_long() -> Harness {
    let unknown = "You've hit your Opus limit \u{b7} resets Dec 26, 8:51am (Asia/Taipei)";
    let harness = waiting_behind(Harness::started(), unknown);
    let limited = limit(&harness).expect("kept");
    assert_eq!(limited.window.as_deref(), Some("seven_day_opus"));
    assert_eq!(limited.resets_at, None);
    harness
}

/// The conversation as a restart takes it up again, that much later; `claude` is not ready yet.
fn resumed(later: i64) -> Harness {
    taken_up(&kept(), later)
}

fn taken_up(harness: &Harness, later: i64) -> Harness {
    let waiting = harness.conversation.waiting();
    let limited = harness.conversation.usage_limit().cloned();
    assert_eq!(limited, told(RESETS));
    let mut resumed = Harness::new();
    resumed.now += later;
    let now = at(resumed.now);
    let effects = resumed.conversation.restore(now, waiting, limited, false);
    resumed.events.extend(effects.events);
    resumed
}

fn limit(harness: &Harness) -> Option<DesktopUsageLimit> {
    harness.conversation.chat_desktop().usage_limit
}

fn told(resets_at: i64) -> Option<DesktopUsageLimit> {
    Some(DesktopUsageLimit {
        window: Some("five_hour".into()),
        resets_at: Some(at(resets_at)),
    })
}

fn held(text: &str) -> (String, bool) {
    (text.to_owned(), true)
}

fn command_output(name: &str) -> Value {
    event(json!({ "kind": "command_output", "name": name, "args": "", "text": "" }))
}

/// `claude` starts again with another sign-in, and is ready.
fn switched(harness: &mut Harness) {
    harness.input(Input::Restart);
    harness.fact(Fact::ProgramExited { is_failure: false });
    harness.line(support::hello());
}

/// All of it goes once the person sends it, after `before`.
fn goes_when_sent(harness: &mut Harness, before: &[&str]) {
    harness.advance(2 * HOUR);
    assert_eq!(entered(harness), before, "nothing goes by itself");
    assert_eq!(queue_texts(harness), [held("one"), queued("two")]);
    retry(harness, "sent");
    filled(harness, None);
    assert_eq!(entered(harness), [before, &["one\n\ntwo"]].concat());
    assert_eq!((limit(harness), queue_texts(harness)), (None, vec![]));
}

fn retry(harness: &mut Harness, key: &str) {
    let done = harness.command(key, json!({ "kind": "retry" })).ok();
    assert_eq!(done, Some(ChatCommandResult::Done));
}

#[test]
fn what_waits_is_kept_until_the_person_sends_it() {
    let mut harness = kept();
    assert_eq!(limit(&harness), told(RESETS));
    assert_eq!(queue_texts(&harness), [held("one"), queued("two")]);
    let params = harness
        .items()
        .into_iter()
        .find_map(|item| match item.body {
            ItemBody::Notice { code, params } if code == notice::TURN_ERROR => Some(params),
            _ => None,
        });
    let params = params.expect("a notice");
    let of = |name: &str| params.get(name).map(String::as_str);
    assert_eq!(of(notice::DETAIL), Some(USED_UP));
    assert_eq!(of(notice::KIND), Some(notice::USAGE_LIMIT));
    assert_eq!(of(notice::WINDOW), Some("five_hour"));
    assert_eq!(of(notice::RESETS_AT), Some(at(RESETS).to_string().as_str()));

    // The CLI goes on with the turn by itself once the limit is over, and nothing else goes.
    harness.advance(HOUR + 60_000);
    harness.lines(vec![turn_start("t2"), turn_end("t2", "answer")]);
    assert_eq!(limit(&harness), told(RESETS));
    assert!(entered(&harness).is_empty());

    retry(&mut harness, "r1");
    filled(&mut harness, None);
    assert_eq!(entered(&harness), ["one\n\ntwo"]);
    assert_eq!((limit(&harness), queue_texts(&harness)), (None, vec![]));
}

#[test]
fn a_turn_that_goes_through_says_that_it_is_over() {
    let mut harness = kept();
    harness.advance(60_000);
    let now = harness.now;
    harness.lines(vec![turn_start("t2"), turn_end("t2", "answer")]);
    assert_eq!(limit(&harness), told(now));
    assert_eq!(queue_texts(&harness), [held("one"), queued("two")]);
}

#[test]
fn until_it_is_over_a_message_waits_with_them_and_the_next_one_sends_them_all() {
    let mut harness = kept();
    let sent = harness.send("k3", "three").ok();
    assert_eq!(sent, Some(ChatCommandResult::Queued { position: 3 }));
    harness.advance(60_000);
    assert!(entered(&harness).is_empty());

    harness.advance(HOUR);
    harness.send("k4", "four").ok();
    filled(&mut harness, None);
    assert_eq!(entered(&harness), ["one\n\ntwo\n\nthree\n\nfour"]);
}

/// The CLI goes on with the turn by itself once the limit is over.
#[test]
fn one_sent_during_the_turn_claude_goes_on_with_sends_them_all_at_its_end() {
    let mut harness = kept();
    harness.advance(HOUR + 60_000);
    harness.line(turn_start("t2"));
    let sent = harness.send("k3", "three").ok();
    assert_eq!(sent, Some(ChatCommandResult::Queued { position: 3 }));
    let waits = [queued("one"), queued("two"), queued("three")];
    assert_eq!(queue_texts(&harness), waits);
    assert_eq!(limit(&harness), None);
    assert!(entered(&harness).is_empty(), "that turn is not stopped");
    harness.line(turn_end("t2", "answer"));
    filled(&mut harness, None);
    assert_eq!(entered(&harness), ["one\n\ntwo\n\nthree"]);

    // Used up again by its end, they are kept again.
    let mut harness = kept();
    harness.advance(HOUR + 60_000);
    harness.line(turn_start("t2"));
    harness.send("k3", "three").ok();
    harness.line(failed("t2", USED_UP));
    harness.advance(60_000);
    assert!(entered(&harness).is_empty());
    let waits = [held("one"), queued("two"), queued("three")];
    assert_eq!(queue_texts(&harness), waits);

    // Not what a plugin sends, nor before the limit is over.
    let mut early = kept();
    early.line(turn_start("t2"));
    early.send("k3", "three").ok();
    let mut plugins = kept();
    plugins.advance(HOUR + 60_000);
    plugins.line(turn_start("t2"));
    plugins.send_from_a_plugin("p1", "three").ok();
    for mut harness in [early, plugins] {
        harness.line(turn_end("t2", "answer"));
        harness.advance(60_000);
        assert!(entered(&harness).is_empty());
        let waits = [held("one"), queued("two"), queued("three")];
        assert_eq!(queue_texts(&harness), waits);
    }
}

#[test]
fn the_person_may_try_before_it_is_over() {
    let mut harness = kept();
    let now = json!({ "kind": "send", "text": "three", "images": [], "when": "now" });
    harness.command("k3", now).ok();
    filled(&mut harness, None);
    assert_eq!(entered(&harness), ["one\n\ntwo\n\nthree"]);

    // Not known when it is over, the next message is that try.
    let mut harness = kept_for_no_one_knows_how_long();
    harness.send("k3", "three").ok();
    filled(&mut harness, None);
    assert_eq!(entered(&harness), ["one\n\ntwo\n\nthree"]);
}

#[test]
fn any_other_error_lets_what_waits_go() {
    for detail in [
        "API Error: 529 Overloaded. This is a server-side issue, usually temporary",
        "API Error: Server is temporarily limiting requests (not your usage limit)",
    ] {
        let mut harness = waiting_behind(Harness::started(), detail);
        filled(&mut harness, None);
        assert_eq!(entered(&harness), ["one\n\ntwo"], "{detail}");
        assert_eq!(limit(&harness), None);
    }
}

#[test]
fn what_is_taken_back_leaves_the_rest_kept() {
    let mut harness = kept();
    // Also while the CLI goes on with the turn by itself.
    harness.line(turn_start("t2"));
    let first = harness.viewer().queue[0].id.clone();
    let take = |id: &str| json!({ "kind": "unqueue", "entry": id });
    harness.command("u1", take(&first)).ok();
    harness.line(turn_end("t2", "answer"));
    assert_eq!(queue_texts(&harness), [held("two")]);
    assert!(limit(&harness).is_some());
    let last = harness.viewer().queue[0].id.clone();
    harness.command("u2", take(&last)).ok();
    assert_eq!(limit(&harness), None);
    assert!(entered(&harness).is_empty());
}

#[test]
fn a_command_goes_at_once_and_clear_takes_them_along() {
    let mut harness = kept();
    harness.send("c1", "/clear").ok();
    filled(&mut harness, None);
    assert_eq!(entered(&harness), ["/clear"]);
    harness.line(command_output("clear"));
    harness.advance(60_000);
    assert_eq!(entered(&harness), ["/clear"], "they are kept there too");
    assert_eq!(harness.conversation.waiting().len(), 2);
    assert_eq!(harness.conversation.usage_limit().cloned(), told(RESETS));
    retry(&mut harness, "r1");
    filled(&mut harness, None);
    assert_eq!(entered(&harness), ["/clear", "one\n\ntwo"]);
}

#[test]
fn a_command_right_behind_another_goes_ahead_of_them_too() {
    let mut harness = kept();
    harness.send("c1", "/compact").ok();
    let second = harness.send("c2", "/context").ok();
    assert_eq!(second, Some(ChatCommandResult::Queued { position: 1 }));
    let waits = [queued("/context"), held("one"), queued("two")];
    assert_eq!(queue_texts(&harness), waits);
    // Nor does one more overtake that, while the CLI has yet to tell of the first.
    filled(&mut harness, None);
    let third = harness.send("c3", "/cost").ok();
    assert_eq!(third, Some(ChatCommandResult::Queued { position: 2 }));
    harness.line(command_output("compact"));
    for name in ["context", "cost"] {
        filled(&mut harness, None);
        harness.line(command_output(name));
    }
    goes_when_sent(&mut harness, &["/compact", "/context", "/cost"]);
}

/// The box still holds the one before it, whose Enter the CLI has not seen.
#[test]
fn a_command_that_goes_again_in_a_moment_is_not_overtaken() {
    for has_kept in [false, true] {
        let mut harness = if has_kept { kept() } else { Harness::started() };
        harness.send("c1", "/compact").ok();
        filled(&mut harness, None);
        harness.send("c2", "/context").ok();
        filled(&mut harness, Some("draft"));
        assert_eq!(queue_texts(&harness)[0], held("/context"));
        let third = harness.send("c3", "/cost").ok();
        assert_eq!(third, Some(ChatCommandResult::Queued { position: 2 }));
        harness.advance(300);
        for name in ["context", "cost"] {
            filled(&mut harness, None);
            harness.line(command_output(name));
        }
        let all = ["/compact", "/context", "/context", "/cost"];
        assert_eq!(entered(&harness), all, "{has_kept}");
        assert_eq!(harness.viewer().queue.len(), if has_kept { 2 } else { 0 });
    }
}

#[test]
fn another_sign_in_sends_nothing_by_itself() {
    let mut harness = kept();
    harness.advance(60_000);
    switched(&mut harness);
    // Its limits are its own: a message may go through now.
    let limited = limit(&harness).expect("kept");
    assert!(
        limited
            .resets_at
            .is_some_and(|at| at <= support::at(harness.now))
    );
    goes_when_sent(&mut harness, &[]);

    // Nor after a restart since.
    let mut harness = kept();
    switched(&mut harness);
    let waiting = harness.conversation.waiting();
    let limited = harness.conversation.usage_limit().cloned();
    let mut resumed = Harness::new();
    let now = at(resumed.now);
    let effects = resumed.conversation.restore(now, waiting, limited, false);
    resumed.events.extend(effects.events);
    resumed.lines(vec![support::ready(), support::hello()]);
    goes_when_sent(&mut resumed, &[]);

    // The person's next message takes them along, though the old limit is not over.
    let mut harness = kept();
    switched(&mut harness);
    harness.send("k3", "three").ok();
    filled(&mut harness, None);
    assert_eq!(entered(&harness), ["one\n\ntwo\n\nthree"]);
}

#[test]
fn a_command_sent_while_claude_starts_goes_ahead_and_takes_nothing_along() {
    let mut full_access = kept();
    full_access.advance(HOUR);
    let bypass = json!({ "kind": "setMode", "mode": "bypass", "confirmDangerous": true });
    full_access.command("m1", bypass).ok();
    let mut signs_in = kept_for_no_one_knows_how_long();
    signs_in.input(Input::Restart);
    for mut harness in [full_access, signs_in] {
        let sent = harness.send("c1", "/compact").ok();
        assert_eq!(sent, Some(ChatCommandResult::Queued { position: 1 }));
        let waits = [queued("/compact"), held("one"), queued("two")];
        assert_eq!(queue_texts(&harness), waits);
        harness.fact(Fact::ProgramExited { is_failure: false });
        harness.line(support::hello());
        filled(&mut harness, None);
        harness.line(command_output("compact"));
        goes_when_sent(&mut harness, &["/compact"]);
    }

    // Taken up again, once the limit is over.
    let mut resumed = resumed(HOUR);
    resumed.send("c1", "/compact").ok();
    resumed.lines(vec![support::ready(), support::hello()]);
    filled(&mut resumed, None);
    resumed.line(command_output("compact"));
    goes_when_sent(&mut resumed, &["/compact"]);
}

#[test]
fn the_person_may_send_them_all_while_a_command_goes_ahead_of_them() {
    let mut resumed = resumed(HOUR);
    resumed.send("c1", "/compact").ok();
    retry(&mut resumed, "r1");
    resumed.lines(vec![support::ready(), support::hello()]);
    filled(&mut resumed, None);
    resumed.line(command_output("compact"));
    filled(&mut resumed, None);
    assert_eq!(entered(&resumed), ["/compact", "one\n\ntwo"]);

    // One of them taken back, the next is kept, and the command still goes.
    let mut resumed = self::resumed(HOUR);
    resumed.send("c1", "/compact").ok();
    let first = resumed.viewer().queue[1].id.clone();
    resumed
        .command("u1", json!({ "kind": "unqueue", "entry": first }))
        .ok();
    assert_eq!(queue_texts(&resumed), [queued("/compact"), held("two")]);
    assert!(limit(&resumed).is_some());
}

#[test]
fn a_command_cut_off_by_the_conversations_end_leaves_them_kept() {
    let mut harness = kept();
    harness.send("c1", "/compact").ok();
    assert_eq!(entered(&harness), ["/compact"]);
    harness.fact(Fact::ProgramExited { is_failure: false });
    assert!(harness.conversation.is_ended());
    assert_eq!(harness.conversation.waiting().len(), 3);

    let mut resumed = taken_up(&harness, HOUR);
    resumed.lines(vec![support::ready(), support::hello()]);
    resumed.advance(60_000);
    assert!(entered(&resumed).is_empty(), "nothing goes by itself");
    retry(&mut resumed, "r1");
    filled(&mut resumed, None);
    resumed.line(command_output("compact"));
    filled(&mut resumed, None);
    assert_eq!(entered(&resumed), ["/compact", "one\n\ntwo"]);
}

#[test]
fn a_stop_leaves_them_kept() {
    // The turn the CLI goes on with by itself.
    let mut harness = kept();
    harness.advance(HOUR);
    harness.line(turn_start("t2"));
    harness.command("s1", json!({ "kind": "stop" })).ok();
    harness.line(turn_end("t2", "aborted"));
    goes_when_sent(&mut harness, &[]);

    // A command going in: that waits for the person then, too.
    let mut harness = kept();
    harness.send("c1", "/compact").ok();
    harness.command("s1", json!({ "kind": "stop" })).ok();
    harness.advance(2 * HOUR);
    let waits = [held("/compact"), held("one"), queued("two")];
    assert_eq!(queue_texts(&harness), waits);
    retry(&mut harness, "r1");
    // Whether the first one went in was never heard: the box is emptied before.
    filled(&mut harness, Some("absent"));
    filled(&mut harness, None);
    harness.line(command_output("compact"));
    filled(&mut harness, None);
    let all = ["/compact", "", "/compact", "one\n\ntwo"];
    assert_eq!(entered(&harness), all);
}

#[test]
fn what_a_plugin_sends_waits_with_them() {
    for mut harness in [kept(), kept_for_no_one_knows_how_long()] {
        harness.advance(2 * HOUR);
        let sent = harness.send_from_a_plugin("p1", "three").ok();
        assert_eq!(sent, Some(ChatCommandResult::Queued { position: 3 }));
        harness.advance(60_000);
        assert!(entered(&harness).is_empty());
        retry(&mut harness, "r1");
        filled(&mut harness, None);
        assert_eq!(entered(&harness), ["one\n\ntwo\n\nthree"]);
    }
}

#[test]
fn they_are_kept_across_a_restart() {
    let mut resumed = resumed(0);
    resumed.lines(vec![support::ready(), support::hello()]);
    resumed.advance(HOUR + 60_000);
    assert!(entered(&resumed).is_empty());
    assert_eq!(queue_texts(&resumed), [held("one"), queued("two")]);
    assert_eq!(limit(&resumed), told(RESETS));
    retry(&mut resumed, "r1");
    filled(&mut resumed, None);
    assert_eq!(entered(&resumed), ["one\n\ntwo"]);
}

#[test]
fn one_sent_as_it_starts_again_tries_once_the_limit_is_over() {
    for (later, expected) in [(0, vec![]), (HOUR, vec!["one\n\ntwo\n\nthree"])] {
        let mut resumed = resumed(later);
        resumed.send("k3", "three").ok();
        resumed.lines(vec![support::ready(), support::hello()]);
        if later > 0 {
            filled(&mut resumed, None);
        }
        assert_eq!(entered(&resumed), expected);
    }
}

#[test]
fn a_crews_conversations_keep_nothing_for_it() {
    let mut harness = Harness::with(Config {
        person: PersonMessages::AtOnce,
        ..config()
    });
    harness.lines(vec![support::ready(), support::hello()]);
    let harness = waiting_behind(harness, USED_UP);
    assert_eq!(limit(&harness), None);
}
