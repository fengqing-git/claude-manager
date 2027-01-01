//! What the official `agy` was recorded to say to a client of the test bed, played to the engine:
//! what the person sees of it.

mod agy_support;

use agy_support::{Player, Sample, Talk};
use cm_chat::agy::AgyNews;
use pretty_assertions::assert_eq;

fn play(name: &str, client: &str) -> Talk {
    Player::new(Sample::read(name).of(client)).play()
}

fn shown(name: &str) -> String {
    play(name, "a").picture().join("\n")
}

#[test]
fn tools_and_what_was_allowed() {
    let expected = "\
> message 1
said I will run it.
Bash echo hi > made.txt; cat made.txt; touch /home/lab/outside: done hi
card allow
said done
end done 20
> message 2
Write new.txt: done
card allow
Edit new.txt: done
card allow
Read new.txt: done Showing lines 1-2 of 2 / one / three
Read notes.txt: done Showing lines 1-1 of 1 / theirs / (no newline at end of file
card allow
said written
end done 50 /home/lab/work/new.txt
> message 3
Bash echo again: done again
card allow
Bash echo again: done again
card allow
said twice
end done 30
-- idle";
    assert_eq!(shown("approve"), expected);
}

#[test]
fn a_no_ends_the_turn() {
    let mut talk = play("deny", "one");
    let refused = "stopped refused permission check failed for";
    let denied = "user denied p";
    let expected = format!(
        "\
> message 1
Bash echo hi: {refused} command \"echo hi\": {denied}
card deny
notice turn_stopped_by_denial
end stopped 10
> message 2
said next
end done 10
> message 3
Write a.txt: {refused} write_file \"/home/lab/work/a.txt
card deny
notice turn_stopped_by_denial
end stopped 10
> message 2
said next
end done 10
-- idle"
    );
    assert_eq!(talk.picture().join("\n"), expected);
}

#[test]
fn a_message_that_joins_the_turn() {
    let expected = "\
> message 1
Bash sleep 2; echo first: done first
card allow
> STEERED WORDS
said after the tool
end done 20
-- idle";
    assert_eq!(shown("steer"), expected);
}

#[test]
fn errors_among_the_words() {
    let mut talk = play("errors", "a");
    let expected = "\
> message 1
notice turn_error detail=You exceeded your current quota, please check your plan and billing details. group=gemini kind=usage_limit resetsAt=2027-01-15T09:00:00.04Z
end error 0
> message 2
notice turn_error detail=API key not valid. Please pass a valid API key. kind=key_refused
end error 0
> message 3
notice turn_error detail=This service has been disabled in this account for violation of Terms of Service. kind=suspended
end error 0
-- failed";
    assert_eq!(talk.picture().join("\n"), expected);
    assert!(!talk.news.contains(&AgyNews::Worked));
}

#[test]
fn a_bad_picture() {
    let picture = play("image", "a").picture();
    assert_eq!(picture[0], "> look[image]");
    let expected = [
        "end done 10",
        "notice image_failed image=1 images=1 reason=format",
        "queued look failed",
        "-- idle",
    ];
    assert_eq!(picture[picture.len() - 4..], expected);
}

#[test]
fn stops() {
    let expected = "\
> message 1
said one two
notice turn_stopped
end stopped 10
> message 2
Bash sleep 777: stopped
card allow
notice turn_stopped
end stopped 10
> message 3
Bash touch asked: stopped
card cancelled
notice turn_stopped
end stopped 10
> message 4
said still here
end done 10
-- idle";
    assert_eq!(shown("cancel").replace("one two \n", "one two\n"), expected);
}

/// A subagent's tools are not the conversation's own.
#[test]
fn subagents() {
    let expected = "\
> message 1
Bash for i in 1 2 3; do echo tick $i; sleep 1; done; exit 3: error Exit code 3 / tick 1 / tick 2 / tick 3
card allow
said done
end done 20
> message 2
Agent Helper: done
said waiting
card allow
notice turn_stopped
end stopped 20
-- idle";
    assert_eq!(shown("live"), expected);
    let expected = "\
> message 1
Agent Helper: done
said waiting
card allow
said waiting
end done 30
-- idle";
    assert_eq!(shown("sub"), expected);
}

#[test]
fn tools_of_the_app() {
    let expected = "\
> message 1
mcp__cm__echo : done heard {\"text\": \"x\"} env token-of-this-chat
mcp__cm__slow : done heard {\"text\": \"y\"} env token-of-this-chat
card allow
said used
end done 30
-- idle";
    assert_eq!(shown("mcp"), expected);
}

/// What was said is told again whole; how its turns went only this app may know.
#[test]
fn a_past_that_nothing_was_kept_of() {
    let expected = "\
> First words.
said answer one
end unknown 0
> Second words.
Bash echo tool: done tool
said answer two
end unknown 0
-- idle";
    assert_eq!(play("again", "b").picture().join("\n"), expected);
}

#[test]
fn a_past_that_goes_on_from_where_it_broke_off() {
    let first = play("crash", "a");
    let half = first.engine.chat().clone();
    let next = Player::on(Sample::read("crash").of("b"), first.taken_up());
    let mut talk = next.play();
    assert_eq!(*talk.engine.chat(), half);
    let expected = "\
> Before it.
said before
end done 10
> During it.
said half 
Bash sleep 60: stopped
notice turn_interrupted
end stopped 0
> message 3
said after it
end done 10
> What does b know?
said after it
end done 10
-- idle";
    assert_eq!(talk.picture().join("\n"), expected);
}

/// Stopped and closed, gone on with in a terminal, taken up, stopped behind a tool and taken up
/// once more: `agy` tells nothing of what it was saying either time.
#[test]
fn what_was_said_until_a_stop_stays_there() {
    let sample = Sample::read("stopped");
    let mut talk = play("stopped", "a");
    let first = "\
> First.
said WHOLE
end done 10
> Second.
thought Let me see.
said HALF one HALF two\x20
notice turn_stopped
end stopped 10
";
    assert_eq!(talk.picture().join("\n"), format!("{first}-- idle"));
    let mut talk = Player::on(sample.of("b"), talk.taken_up()).play();
    let second = "\
> Third.
said THIRD-ANSWER
end unknown 0
> Fourth.
said I LOOK.\x20
Bash echo tool: done tool
card allow
said RESULT one\x20
notice turn_stopped
end stopped 20
";
    assert_eq!(talk.picture().join("\n"), format!("{first}{second}-- idle"));
    let mut talk = Player::on(sample.of("c"), talk.taken_up()).play();
    // A card is of the program that asked.
    let second = second.replace("card allow\n", "");
    let third = "\
> Fifth.
said GOES ON
end done 10
";
    let expected = format!("{first}{second}{third}-- idle");
    assert_eq!(talk.picture().join("\n"), expected);
}

/// A hook of the person's sends the model on: that is no repetition.
#[test]
fn a_model_that_a_hook_sends_on() {
    let expected = "\
> Go on until it is done.
said Part 1, said.
said Part 2, said.
said Part 3, said.
said Part 4, said.
Bash echo on: done on
card allow
said Part 5, said.
said Part 6, said.
said Part 7, said.
end done 70
-- idle";
    assert_eq!(shown("stophook"), expected);
}

/// Google's own service with a key, and no made-up model: nothing of it is taken for a repetition,
/// not even what is said once a command in the background is done.
#[test]
fn googles_own_service() {
    let expected = "\
> Reply with OK.
said OK
end done 19
> Call the echo tool of the MCP server cm with the text hi.
Read echo.json: done Showing lines 1-1 of 1 / {\"name\":\"echo\",\"description\":\"Says
mcp__cm__echo : done heard hi
card allow
said The `echo` tool on `cm` returned: `heard hi`.
end done 247
> Run the command sleep 15 in the background, then reply with OK.
Bash sleep 15: done
card allow
said OK
said The background task `sleep 15` finished (exit code 0).
end done 141
> Run the command: echo no
Bash echo no: stopped refused permission check failed for command \"echo no\": user denied p
card deny
notice turn_stopped_by_denial
end stopped 50
-- idle";
    let mut talk = play("service", "a");
    assert_eq!(talk.news.last(), Some(&AgyNews::Worked));
    assert_eq!(talk.picture().join("\n"), expected);
}

/// The recorded client stopped the first turn at the fourth try, where the engine does by itself.
#[test]
fn answers_that_cannot_be_read() {
    let picture = play("badsig", "a").picture();
    assert_eq!(picture[..2], ["> FIRST", "said Try 3."]);
    assert!(picture[2].ends_with("kind=kept_retrying"), "{picture:?}");
    let expected = [
        "end error 40",
        "> ONCE",
        "said Good at last.",
        "end done 20",
        "-- idle",
    ];
    assert_eq!(picture[3..], expected);
}

#[test]
fn an_answer_that_quotes_an_error() {
    let mark = "⚠ agent executor error: generating and executing: Error 429, Message: You \
                exceeded your current quota, Status: RESOURCE_EXHAUSTED, Details: []";
    let expected = format!(
        "\
> message 1
thought What did it print?
said It printed: {mark}
end done 10
> message 2
said {mark} is what it printed.
end done 10
> message 3
said {mark}

Bash echo on: done on
card allow
said on
end done 20
-- idle"
    );
    assert_eq!(shown("quoted"), expected);
}
