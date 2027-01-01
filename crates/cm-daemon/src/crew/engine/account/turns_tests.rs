use cm_proto::chat::{CardState, Question as Asked, QuestionOption};
use pretty_assertions::assert_eq;

use super::*;

fn row(id: &str, body: ItemBody) -> ChatItem {
    ChatItem {
        id: id.into(),
        order: 1,
        at: Timestamp::UNIX_EPOCH,
        fallback: None,
        body,
    }
}

fn added(id: &str, body: ItemBody) -> ChatEventBody {
    ChatEventBody::ItemAdded {
        item: row(id, body),
    }
}

/// As a conversation with Codex tells its past, once it is taken up again.
fn told(id: &str, body: ItemBody) -> ChatEventBody {
    ChatEventBody::ItemChanged {
        item: row(id, body),
    }
}

/// The same of the row that stands at `order`.
fn at(order: u64, mut event: ChatEventBody) -> ChatEventBody {
    if let ChatEventBody::ItemAdded { item } | ChatEventBody::ItemChanged { item } = &mut event {
        item.order = order;
    }
    event
}

fn card(ask: CardAsk) -> ItemBody {
    ItemBody::Card(Box::new(Card {
        ask,
        state: CardState::Pending,
        words: Vec::new(),
    }))
}

fn asks(texts: &[&str], is_in_passing: bool) -> ItemBody {
    let option = |label: &str| QuestionOption {
        label: label.into(),
        description: None,
    };
    let questions = texts.iter().map(|text| Asked {
        text: (*text).into(),
        header: None,
        options: vec![option("Yes"), option("No")],
        is_multi: false,
        is_secret: false,
    });
    card(CardAsk::Question {
        questions: questions.collect(),
        is_in_passing,
    })
}

fn says(text: &str) -> ItemBody {
    ItemBody::Assistant {
        text: text.into(),
        text_total: None,
        is_streaming: false,
    }
}

fn ends(reason: TurnEndReason) -> ItemBody {
    ItemBody::TurnEnd {
        reason,
        files: Vec::new(),
        duration_ms: None,
        tokens: None,
        cost_usd: None,
    }
}

fn done(words: &str) -> Happened {
    Happened::TurnEnded(TurnEnded::Done(words.into()))
}

#[test]
fn a_codexs_question_is_the_persons_and_a_claudes_whoevers_answers_it() {
    let mut codex = Turns::new(Provider::Codex);
    let waits = |text: &str| Happened::Waits {
        card: "c1".into(),
        kind: CrewQuestionKind::Question,
        text: text.into(),
    };
    assert_eq!(
        codex.event(&added("c1", asks(&["Which port? "], false))),
        waits("Which port?")
    );
    assert_eq!(
        codex.event(&added(
            "c1",
            asks(&["Which port?", "", "Which host?"], false)
        )),
        waits("Which port?\nWhich host?")
    );
    let mut claude = Turns::new(Provider::Claude);
    assert_eq!(
        claude.event(&added("c1", asks(&["Which port?"], false))),
        Happened::Asked(Question {
            card: "c1".into(),
            count: 1,
            text: "Which port?".into(),
            options: vec!["Yes".into(), "No".into()],
        })
    );
}

#[test]
fn nobody_waits_for_a_question_asked_in_passing() {
    let mut codex = Turns::new(Provider::Codex);
    assert_eq!(
        codex.event(&added("c1", asks(&["Shall I tidy up too?"], true))),
        Happened::Answered("c1".into())
    );
}

#[test]
fn an_approval_names_the_program_that_asks() {
    for (provider, name) in [
        (Provider::Claude, "Claude Code"),
        (Provider::Codex, "Codex"),
        (Provider::Antigravity, "Antigravity"),
    ] {
        let ask = CardAsk::Permission {
            tool: "Bash".into(),
            subject: "npm run docs".into(),
            description: None,
            options: Vec::new(),
            detail: None,
            detail_total: None,
        };
        assert_eq!(
            Turns::new(provider).event(&added("c1", card(ask))),
            Happened::Waits {
                card: "c1".into(),
                kind: CrewQuestionKind::Permission,
                text: format!(
                    "{name} asks whether Bash may run: npm run docs. Answer it in the conversation."
                ),
            }
        );
    }
}

#[test]
fn the_pasts_words_are_not_the_next_turns() {
    let mut codex = Turns::new(Provider::Codex);
    codex.event(&told("a1", says("All done, long ago.")));
    codex.event(&told("t1", ends(TurnEndReason::Done)));
    let ended = codex.event(&added("t2", ends(TurnEndReason::Done)));
    assert_eq!(ended, Happened::TurnEnded(TurnEnded::Done(String::new())));
    codex.event(&added("a2", says("Done now.")));
    let ended = codex.event(&added("t3", ends(TurnEndReason::Done)));
    assert_eq!(
        ended,
        Happened::TurnEnded(TurnEnded::Done("Done now.".into()))
    );
}

/// A question of Codex's asked in passing waits as a card, and is words again once the next
/// message goes past it.
#[test]
fn what_a_turn_that_is_over_said_is_not_the_next_ones_once_told_anew() {
    let end = || ends(TurnEndReason::Done);
    let codex = || Turns::new(Provider::Codex);
    // However it is known that its turn is over.
    let (mut heard, mut retold, mut there) = (codex(), codex(), codex());
    heard.event(&at(2, added("t1", end())));
    retold.event(&at(2, told("t1", end())));
    there.past(&[ChatItem {
        order: 2,
        ..row("t1", end())
    }]);
    for (how, mut codex) in [("heard", heard), ("retold", retold), ("there", there)] {
        codex.event(&at(1, told("a1", says("Which colour?"))));
        let ended = codex.event(&at(3, added("t2", end())));
        assert_eq!(ended, done(""), "{how}");

        codex.event(&at(4, added("a3", says("Done."))));
        codex.event(&at(1, told("a1", says("Which colour?"))));
        let ended = codex.event(&at(5, added("t3", end())));
        assert_eq!(ended, done("Done."), "{how}");

        // An older end that changes takes nothing back.
        codex.event(&at(2, told("t1", end())));
        codex.event(&at(4, told("a3", says("Done. Shall I go on?"))));
        let ended = codex.event(&at(6, added("t4", end())));
        assert_eq!(ended, done(""), "{how}");
    }
}

/// Followed anew, maybe in another log, which numbers its rows from the start.
#[test]
fn what_the_turn_under_way_says_counts_wherever_its_rows_stand() {
    let end = || ends(TurnEndReason::Done);
    let mut codex = Turns::new(Provider::Codex);
    codex.event(&at(5, added("t1", end())));
    codex.past(&[]);
    codex.event(&at(1, added("a2", says("Done."))));
    assert_eq!(codex.event(&at(2, added("t2", end()))), done("Done."));

    let rows = [
        (2, "t2", end()),
        (3, "a3", says("Half")),
        (4, "a4", says("More")),
    ];
    codex.past(&rows.map(|(order, id, body)| ChatItem {
        order,
        ..row(id, body)
    }));
    codex.event(&at(3, told("a3", says("All done."))));
    assert_eq!(codex.event(&at(5, added("t3", end()))), done("All done."));
}

#[test]
fn a_failed_turn_says_which_limit_is_used_up_and_until_when() {
    let mut codex = Turns::new(Provider::Codex);
    let words = "You\u{2019}ve hit your usage limit.";
    let params = [
        (notice::DETAIL, words),
        (notice::KIND, notice::USAGE_LIMIT),
        (notice::WINDOW, "five_hour"),
        (notice::RESETS_AT, "2026-12-05T10:00:00Z"),
    ];
    let failed = ItemBody::Notice {
        code: notice::TURN_ERROR.into(),
        params: params
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .into(),
    };
    codex.event(&added("n1", failed));
    let ended = codex.event(&added("t1", ends(TurnEndReason::Error)));
    let limit = Some(UsedUp {
        until: Some("2026-12-05T10:00:00Z".parse().unwrap()),
        window: Some(TeamQuotaWindow::FiveHour),
    });
    assert_eq!(
        ended,
        Happened::TurnEnded(TurnEnded::Failed(Failure {
            words: words.into(),
            limit,
            ..Failure::default()
        }))
    );
    // The next one's is its own.
    let ended = codex.event(&added("t2", ends(TurnEndReason::Error)));
    let Happened::TurnEnded(TurnEnded::Failed(failure)) = ended else {
        panic!("{ended:?}");
    };
    assert_eq!(failure, Failure::default());
}

fn failed(params: &[(&str, &str)]) -> ItemBody {
    let params = params.iter();
    ItemBody::Notice {
        code: notice::TURN_ERROR.into(),
        params: params
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
    }
}

/// What Antigravity's conversation tells of a turn that failed with those `params`.
fn failure(params: &[(&str, &str)]) -> Failure {
    let mut agy = Turns::new(Provider::Antigravity);
    agy.event(&added("n1", failed(params)));
    match agy.event(&added("t1", ends(TurnEndReason::Error))) {
        Happened::TurnEnded(TurnEnded::Failed(failure)) => failure,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_failed_turn_says_which_models_are_used_up_and_what_only_a_person_ends() {
    let used_up = failure(&[
        (notice::DETAIL, "Quota exceeded"),
        (notice::KIND, notice::USAGE_LIMIT),
        (notice::GROUP, "gemini"),
    ]);
    assert_eq!(used_up.limit, Some(UsedUp::default()));
    assert_eq!(used_up.group.as_deref(), Some("gemini"));
    assert_eq!(used_up.trouble, None);
    for (kind, trouble) in [
        (notice::SUSPENDED, Trouble::Suspended),
        (notice::KEY_REFUSED, Trouble::KeyRefused),
        (notice::SIGNED_OUT, Trouble::SignedOut),
        (notice::KEPT_RETRYING, Trouble::KeptRetrying),
    ] {
        let failure = failure(&[(notice::DETAIL, "No."), (notice::KIND, kind)]);
        assert_eq!((failure.limit, failure.trouble), (None, Some(trouble)));
        assert_eq!(failure.words, "No.");
    }
}

#[test]
fn a_turn_nobody_stopped_is_told_from_a_stop_by_hand() {
    for (code, by) in [
        (notice::TURN_STOPPED_BY_DENIAL, CutShort::Denied),
        (notice::TURN_INTERRUPTED, CutShort::BrokenOff),
    ] {
        let says = || ItemBody::Notice {
            code: code.into(),
            params: BTreeMap::new(),
        };
        let mut agy = Turns::new(Provider::Antigravity);
        agy.event(&added("n1", says()));
        let ended = agy.event(&added("t1", ends(TurnEndReason::Stopped)));
        assert_eq!(ended, Happened::TurnEnded(TurnEnded::CutShort(by)));
        let ended = agy.event(&added("t2", ends(TurnEndReason::Stopped)));
        assert_eq!(ended, Happened::TurnEnded(TurnEnded::Stopped));

        let mut codex = Turns::new(Provider::Codex);
        codex.event(&added("n1", says()));
        let ended = codex.event(&added("t1", ends(TurnEndReason::Stopped)));
        assert_eq!(ended, Happened::TurnEnded(TurnEnded::Stopped), "{code}");
    }
}

fn stands(state: &str, is_live: bool) -> ChatEventBody {
    let status = serde_json::json!({ "state": state, "isLive": is_live });
    ChatEventBody::StatusChanged {
        status: serde_json::from_value(status).unwrap(),
    }
}

/// What `provider`'s run hears of the end of a turn that only the past tells of, while it stood
/// `before`, and `after` that.
fn hears_of_a_past_end(provider: Provider, before: &str, after: &[ChatEventBody]) -> Vec<Happened> {
    let interrupted = ItemBody::Notice {
        code: notice::TURN_INTERRUPTED.into(),
        params: BTreeMap::new(),
    };
    let mut turns = Turns::new(provider);
    turns.event(&stands(before, true));
    for event in [
        told("n1", interrupted),
        told("t1", ends(TurnEndReason::Stopped)),
    ] {
        assert_eq!(turns.event(&event), Happened::Other);
    }
    after.iter().map(|event| turns.event(event)).collect()
}

/// Its program was gone before anybody heard a word of the turn, and the next one has its message.
#[test]
fn a_turn_under_way_of_which_only_the_past_tells_the_end_is_cut_short() {
    const AGY: Provider = Provider::Antigravity;
    let idle = || stands("idle", true);
    let nothing = [Happened::Other, Happened::Other];
    let cut_short = Happened::TurnEnded(TurnEnded::CutShort(CutShort::Unheard));
    assert_eq!(
        hears_of_a_past_end(AGY, "replying", &[idle(), idle()]),
        [cut_short, Happened::Other]
    );
    // As it is taken up, with all of its past.
    for (provider, before) in [(AGY, "idle"), (Provider::Codex, "replying")] {
        let heard = hears_of_a_past_end(provider, before, &[idle(), idle()]);
        assert_eq!(heard, nothing, "{provider:?}");
    }
    for after in [
        [stands("replying", true), idle()],
        [told("t2", ends(TurnEndReason::Done)), idle()],
        [stands("failed", false), stands("failed", false)],
    ] {
        assert_eq!(hears_of_a_past_end(AGY, "replying", &after), nothing);
    }
    let by_hand = [added("t2", ends(TurnEndReason::Stopped)), idle()];
    assert_eq!(
        hears_of_a_past_end(AGY, "replying", &by_hand),
        [Happened::TurnEnded(TurnEnded::Stopped), Happened::Other]
    );
}

/// A turn that broke off left no end behind: what it had said is no result of the next one.
#[test]
fn words_of_a_past_turn_that_broke_off_are_not_the_next_turns() {
    let mut agy = Turns::new(Provider::Antigravity);
    agy.event(&told("a1", says("Half of it, long ago")));
    let ended = agy.event(&added("t1", ends(TurnEndReason::Done)));
    assert_eq!(ended, Happened::TurnEnded(TurnEnded::Done(String::new())));
}
