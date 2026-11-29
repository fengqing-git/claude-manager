use super::*;

fn conversation(index: usize) -> Option<String> {
    Some(format!("00000000-0000-4000-8000-{index:012}"))
}

fn refusal(limits: &Limits, holder: Option<String>) -> Refusal {
    limits.admit(holder).unwrap_err().refusal
}

#[tokio::test(start_paused = true)]
async fn a_conversation_holds_at_most_its_share() {
    let limits = Limits::new();
    let mut places: Vec<Place> = (0..MAX_CONVERSATION_CONNECTIONS)
        .map(|_| limits.admit(conversation(1)).unwrap())
        .collect();
    let refused = limits.admit(conversation(1)).unwrap_err();
    assert_eq!(
        refused,
        Refused {
            refusal: Refusal::ConversationFull,
            taken: Taken {
                open: MAX_CONVERSATION_CONNECTIONS,
                callers: 1
            },
            held: Some(MAX_CONVERSATION_CONNECTIONS),
        }
    );
    assert_eq!(
        refused.refusal.reason(),
        "this conversation has too many MCP connections open"
    );
    assert_eq!(refused.refusal.limit(), "conversation");

    // However often it asks, it spends nothing of the account's rate: the rest of the burst
    // still goes to the other conversations at once.
    for _ in 0..1000 {
        assert_eq!(refusal(&limits, conversation(1)), Refusal::ConversationFull);
    }
    let others: Vec<Place> = (0..MAX_CONNECTIONS - MAX_CONVERSATION_CONNECTIONS)
        .map(|index| {
            limits
                .admit(conversation(2 + index / MAX_CONVERSATION_CONNECTIONS))
                .unwrap()
        })
        .collect();
    assert_eq!(limits.held(conversation(2).as_deref().unwrap()), 16);
    drop(others);

    // One of its connections ending makes room for one more, and only one.
    places.pop();
    tokio::time::advance(REFILL * 2).await;
    places.push(limits.admit(conversation(1)).unwrap());
    assert_eq!(refusal(&limits, conversation(1)), Refusal::ConversationFull);
    assert_eq!(
        limits.held(conversation(1).as_deref().unwrap()),
        MAX_CONVERSATION_CONNECTIONS
    );
}

#[tokio::test(start_paused = true)]
async fn the_account_holds_at_most_its_places() {
    let limits = Limits::new();
    let mut places: Vec<Place> = (0..MAX_CONNECTIONS)
        .map(|index| {
            limits
                .admit(conversation(index / MAX_CONVERSATION_CONNECTIONS))
                .unwrap()
        })
        .collect();
    let conversations = MAX_CONNECTIONS / MAX_CONVERSATION_CONNECTIONS;
    let refused = limits.admit(conversation(99)).unwrap_err();
    assert_eq!(
        refused,
        Refused {
            refusal: Refusal::AccountFull,
            taken: Taken {
                open: MAX_CONNECTIONS,
                callers: conversations
            },
            held: Some(0),
        }
    );
    assert_eq!(
        refused.refusal.reason(),
        "this account has too many MCP connections open"
    );
    assert_eq!(refused.refusal.limit(), "account");
    assert_eq!(refusal(&limits, None), Refusal::AccountFull);
    // A conversation at its own limit hears about that one.
    assert_eq!(refusal(&limits, conversation(0)), Refusal::ConversationFull);

    places.pop();
    tokio::time::advance(REFILL).await;
    places.push(limits.admit(conversation(99)).unwrap());
    tokio::time::advance(REFILL).await;
    assert_eq!(refusal(&limits, None), Refusal::AccountFull);
}

#[tokio::test(start_paused = true)]
async fn connections_without_a_conversation_count_toward_the_account_alone() {
    let limits = Limits::new();
    let unnamed: Vec<Place> = (0..MAX_CONNECTIONS - MAX_CONVERSATION_CONNECTIONS)
        .map(|_| limits.admit(None).unwrap())
        .collect();
    assert_eq!(
        limits.taken(),
        Taken {
            open: MAX_CONNECTIONS - MAX_CONVERSATION_CONNECTIONS,
            callers: 0
        }
    );
    // They take nothing from a conversation's own share.
    let named: Vec<Place> = (0..MAX_CONVERSATION_CONNECTIONS)
        .map(|_| limits.admit(conversation(1)).unwrap())
        .collect();
    let refused = limits.admit(None).unwrap_err();
    assert_eq!(
        refused,
        Refused {
            refusal: Refusal::AccountFull,
            taken: Taken {
                open: MAX_CONNECTIONS,
                callers: 1
            },
            held: None,
        }
    );
    drop(named);
    assert_eq!(limits.held(conversation(1).as_deref().unwrap()), 0);
    tokio::time::advance(REFILL * 16).await;
    let more: Vec<Place> = (0..MAX_CONVERSATION_CONNECTIONS)
        .map(|_| limits.admit(None).unwrap())
        .collect();
    assert_eq!(
        limits.taken(),
        Taken {
            open: MAX_CONNECTIONS,
            callers: 0
        }
    );
    drop((unnamed, more));
    assert_eq!(
        limits.taken(),
        Taken {
            open: 0,
            callers: 0
        }
    );
}

#[tokio::test(start_paused = true)]
async fn places_go_back_to_the_account_and_the_conversation() {
    let limits = Limits::new();
    let one = limits.admit(conversation(1)).unwrap();
    let two = limits.admit(conversation(1)).unwrap();
    let other = limits.admit(conversation(2)).unwrap();
    let unnamed = limits.admit(None).unwrap();
    assert_eq!(
        limits.taken(),
        Taken {
            open: 4,
            callers: 2
        }
    );
    drop(one);
    assert_eq!(
        limits.taken(),
        Taken {
            open: 3,
            callers: 2
        }
    );
    assert_eq!(limits.held(conversation(1).as_deref().unwrap()), 1);
    drop(unnamed);
    assert_eq!(
        limits.taken(),
        Taken {
            open: 2,
            callers: 2
        }
    );
    drop((two, other));
    assert_eq!(
        limits.taken(),
        Taken {
            open: 0,
            callers: 0
        }
    );

    // Filled and emptied over and over, far past both limits in all: nothing stays taken.
    for round in 0..20 {
        let places: Vec<Place> = (0..MAX_CONVERSATION_CONNECTIONS)
            .map(|_| limits.admit(conversation(1)).unwrap())
            .collect();
        assert_eq!(
            refusal(&limits, conversation(1)),
            Refusal::ConversationFull,
            "round {round}"
        );
        drop(places);
        assert_eq!(
            limits.taken(),
            Taken {
                open: 0,
                callers: 0
            },
            "round {round}"
        );
        tokio::time::advance(REFILL * 16).await;
    }
}

#[tokio::test(start_paused = true)]
async fn bursts_are_allowed_then_the_rate_is_limited() {
    let limits = Limits::new();
    let burst: Vec<Place> = (0..BURST).map(|_| limits.admit(None).unwrap()).collect();
    drop(burst);
    // Every token is spent: the places are free, yet new connections wait for the rate.
    let refused = limits.admit(conversation(1)).unwrap_err();
    assert_eq!(refused.refusal, Refusal::TooFast);
    assert_eq!(
        refused.refusal.reason(),
        "this account opens MCP connections too quickly; try again"
    );
    assert_eq!(refused.refusal.limit(), "rate");
    assert_eq!(refusal(&limits, None), Refusal::TooFast);
    tokio::time::advance(REFILL).await;
    drop(limits.admit(None).unwrap());
    assert_eq!(refusal(&limits, None), Refusal::TooFast);
    tokio::time::advance(REFILL * 4).await;
    for _ in 0..4 {
        drop(limits.admit(conversation(1)).unwrap());
    }
    assert_eq!(refusal(&limits, None), Refusal::TooFast);

    // However long it rests, the next burst is no larger.
    tokio::time::advance(Duration::from_secs(3600)).await;
    let burst: Vec<Place> = (0..BURST).map(|_| limits.admit(None).unwrap()).collect();
    drop(burst);
    assert_eq!(refusal(&limits, None), Refusal::TooFast);
}

#[tokio::test(start_paused = true)]
async fn conversations_that_come_back_together_all_connect() {
    const TABS: usize = 20;
    const SERVERS: usize = 6;
    let limits = Limits::new();
    // The app comes back with its tabs: every conversation asks for every server at once.
    let mut places: Vec<Place> = (0..SERVERS)
        .flat_map(|_| 0..TABS)
        .map(|tab| limits.admit(conversation(tab)).unwrap())
        .collect();
    assert_eq!(
        limits.taken(),
        Taken {
            open: TABS * SERVERS,
            callers: TABS
        }
    );
    // A conversation started right after still gets all of its servers.
    places.extend((0..SERVERS).map(|_| limits.admit(conversation(TABS)).unwrap()));
    places.clear();

    // Closed and brought back again: half a minute later every one connects once more.
    tokio::time::advance(Duration::from_secs(30)).await;
    let again: Vec<Place> = (0..SERVERS)
        .flat_map(|_| 0..TABS)
        .map(|tab| limits.admit(conversation(tab)).unwrap())
        .collect();
    assert_eq!(again.len(), TABS * SERVERS);
}

#[test]
fn this_computer_runs_at_most_its_programs() {
    let programs = Programs::default();
    let mut places: Vec<ProgramPlace> = (0..MAX_PROGRAMS)
        .map(|_| programs.start().unwrap())
        .collect();
    assert_eq!(programs.running(), 256);
    assert_eq!(programs.start().unwrap_err(), 256);
    assert_eq!(
        Refusal::ComputerFull.reason(),
        "this computer has too many MCP programs running"
    );
    assert_eq!(Refusal::ComputerFull.limit(), "computer");

    // One ending makes room for one more, and only one.
    places.pop();
    assert_eq!(programs.running(), 255);
    places.push(programs.start().unwrap());
    assert_eq!(programs.start().unwrap_err(), 256);
    drop(places);
    assert_eq!(programs.running(), 0);
}
