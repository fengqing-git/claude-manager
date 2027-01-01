use super::*;

fn conversation(index: usize) -> Holder {
    Holder::Conversation(format!("00000000-0000-4000-8000-{index:012}"))
}

/// Whoever comes to `server` without saying which conversation it is.
fn nobody_at(server: &str) -> Holder {
    Holder::Server(server.to_owned())
}

fn refusal(limits: &Limits, holder: Holder) -> Refusal {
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
    assert_eq!(limits.held(&conversation(2)), 16);
    drop(others);

    // One of its connections ending makes room for one more, and only one.
    places.pop();
    tokio::time::advance(REFILL * 2).await;
    places.push(limits.admit(conversation(1)).unwrap());
    assert_eq!(refusal(&limits, conversation(1)), Refusal::ConversationFull);
    assert_eq!(limits.held(&conversation(1)), MAX_CONVERSATION_CONNECTIONS);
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
    assert_eq!(refusal(&limits, nobody_at("web")), Refusal::AccountFull);
    // A conversation at its own limit hears about that one.
    assert_eq!(refusal(&limits, conversation(0)), Refusal::ConversationFull);

    places.pop();
    tokio::time::advance(REFILL).await;
    places.push(limits.admit(conversation(99)).unwrap());
    tokio::time::advance(REFILL).await;
    assert_eq!(refusal(&limits, nobody_at("web")), Refusal::AccountFull);
}

#[tokio::test(start_paused = true)]
async fn connections_without_a_conversation_count_for_their_server() {
    let limits = Limits::new();
    let mut unnamed: Vec<Place> = (0..MAX_SERVER_CONNECTIONS)
        .map(|_| limits.admit(nobody_at("web")).unwrap())
        .collect();
    let refused = limits.admit(nobody_at("web")).unwrap_err();
    assert_eq!(
        refused,
        Refused {
            refusal: Refusal::ServerFull,
            taken: Taken {
                open: MAX_SERVER_CONNECTIONS,
                callers: 0
            },
            held: None,
        }
    );
    assert_eq!(
        refused.refusal.reason(),
        "this server has too many connections open from this account"
    );
    assert_eq!(refused.refusal.limit(), "server");
    // Another server has places of its own, and so has a conversation, whatever it is called.
    drop(limits.admit(nobody_at("other")).unwrap());
    drop(limits.admit(Holder::Conversation("web".into())).unwrap());

    // One ending makes room for one more, and only one.
    unnamed.pop();
    assert_eq!(limits.held(&nobody_at("web")), MAX_SERVER_CONNECTIONS - 1);
    tokio::time::advance(HOLDER_REFILL).await;
    unnamed.push(limits.admit(nobody_at("web")).unwrap());
    assert_eq!(refusal(&limits, nobody_at("web")), Refusal::ServerFull);
    drop(unnamed);
    assert_eq!(
        limits.taken(),
        Taken {
            open: 0,
            callers: 0
        }
    );
}

/// A program in Linux that opens a forwarded port over and over, or keeps as many connections to
/// it as it can.
#[tokio::test(start_paused = true)]
async fn one_server_leaves_the_conversations_their_connections() {
    let everyone = |limits: &Limits| -> Vec<Place> {
        (0..6)
            .flat_map(|_| 0..64)
            .map(|tab| limits.admit(conversation(tab)).unwrap())
            .collect()
    };
    let limits = Limits::new();
    let mut admitted = 0;
    for _ in 0..10_000 {
        match limits.admit(nobody_at("web")) {
            Ok(_) => admitted += 1,
            Err(refused) => {
                assert_eq!(refused.refusal, Refusal::ServerTooFast);
                assert_eq!(refused.refusal.limit(), "server_rate");
                assert_eq!(
                    refused.refusal.reason(),
                    "this account opens connections to this server too quickly; try again"
                );
            }
        }
    }
    assert_eq!(admitted, 128);
    assert_eq!(everyone(&limits).len(), 384);

    let limits = Limits::new();
    let held: Vec<Place> = std::iter::from_fn(|| limits.admit(nobody_at("web")).ok()).collect();
    assert_eq!(held.len(), MAX_SERVER_CONNECTIONS);
    let all = everyone(&limits);
    assert_eq!(held.len() + all.len(), MAX_CONNECTIONS);
}

#[tokio::test(start_paused = true)]
async fn places_go_back_to_the_account_and_the_conversation() {
    let limits = Limits::new();
    let one = limits.admit(conversation(1)).unwrap();
    let two = limits.admit(conversation(1)).unwrap();
    let other = limits.admit(conversation(2)).unwrap();
    let unnamed = limits.admit(nobody_at("web")).unwrap();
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
    assert_eq!(limits.held(&conversation(1)), 1);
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
        tokio::time::advance(HOLDER_REFILL * 16).await;
    }
}

#[tokio::test(start_paused = true)]
async fn bursts_are_allowed_then_the_rate_is_limited() {
    let limits = Limits::new();
    // Of many conversations, none of which has spent its own rate.
    let burst = || {
        let of_burst = |index| limits.admit(conversation(index % 64)).unwrap();
        (0..BURST as usize).map(of_burst).for_each(drop);
    };
    burst();
    // Every token is spent: the places are free, yet new connections wait for the rate.
    let refused = limits.admit(conversation(99)).unwrap_err();
    assert_eq!(refused.refusal, Refusal::TooFast);
    assert_eq!(
        refused.refusal.reason(),
        "this account opens MCP connections too quickly; try again"
    );
    assert_eq!(refused.refusal.limit(), "rate");
    assert_eq!(refusal(&limits, nobody_at("web")), Refusal::TooFast);
    tokio::time::advance(REFILL).await;
    drop(limits.admit(nobody_at("web")).unwrap());
    assert_eq!(refusal(&limits, nobody_at("web")), Refusal::TooFast);
    tokio::time::advance(REFILL * 4).await;
    for _ in 0..4 {
        drop(limits.admit(conversation(99)).unwrap());
    }
    assert_eq!(refusal(&limits, conversation(99)), Refusal::TooFast);

    // However long it rests, the next burst is no larger.
    tokio::time::advance(Duration::from_secs(3600)).await;
    burst();
    assert_eq!(refusal(&limits, conversation(99)), Refusal::TooFast);
}

#[tokio::test(start_paused = true)]
async fn conversations_that_come_back_together_all_connect() {
    const TABS: usize = 64;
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

#[tokio::test(start_paused = true)]
async fn sixty_four_conversations_have_room_for_servers_of_their_own() {
    let limits = Limits::new();
    let places: Vec<Place> = (0..8)
        .flat_map(|_| 0..64)
        .map(|tab| limits.admit(conversation(tab)).unwrap())
        .collect();
    assert_eq!(places.len(), MAX_CONNECTIONS);
}

/// `cm-mcp` lets as many wait for an answer as there may be, and of one conversation enough that
/// the refusals come from here.
#[test]
fn the_bridge_in_linux_goes_by_the_same_numbers() {
    let script = include_str!("../../../cm-guest/assets/cm-mcp");
    let number = |name: &str| -> usize {
        let value = |line: &'static str| line.strip_prefix(name)?.strip_prefix(" = ");
        script.lines().find_map(value).unwrap().parse().unwrap()
    };
    assert_eq!(number("MAX_PENDING"), MAX_CONNECTIONS);
    let of_one = number("MAX_PENDING_OF_ONE");
    assert_eq!(of_one, 2 * MAX_CONVERSATION_CONNECTIONS);
    assert_eq!(number("MAX_PENDING_OF_SERVER"), MAX_SERVER_CONNECTIONS);
}

#[tokio::test(start_paused = true)]
async fn one_conversation_that_keeps_reconnecting_leaves_the_others_their_connections() {
    let limits = Limits::new();
    let mut admitted = 0;
    let mut reconnect = || match limits.admit(conversation(0)) {
        Ok(_) => admitted += 1,
        Err(refused) => {
            assert_eq!(refused.refusal, Refusal::ConversationTooFast);
            assert_eq!(refused.refusal.limit(), "conversation_rate");
            assert_eq!(
                refused.refusal.reason(),
                "this conversation opens MCP connections too quickly; try again"
            );
        }
    };
    for _ in 0..10_000 {
        reconnect();
    }
    // The other 63 connect all of theirs at once, while it goes on.
    let others: Vec<Place> = (0..6)
        .flat_map(|_| 1..64)
        .map(|tab| {
            reconnect();
            limits.admit(conversation(tab)).unwrap()
        })
        .collect();
    drop(others);
    for _ in 0..700 {
        tokio::time::advance(Duration::from_millis(100)).await;
        reconnect();
    }
    // And again 70 seconds later: it takes no more than its own rate.
    let again: Vec<Place> = (0..6)
        .flat_map(|_| 1..64)
        .map(|tab| limits.admit(conversation(tab)).unwrap())
        .collect();
    drop(again);
    assert_eq!(admitted, 128 + 70 * 4);
}

#[tokio::test(start_paused = true)]
async fn conversations_that_are_gone_are_forgotten() {
    let limits = Limits::new();
    for index in 0..1000 {
        drop(limits.admit(conversation(index)).unwrap());
        tokio::time::advance(HOLDER_REFILL).await;
    }
    assert!(lock(&limits.state).holders.len() <= 2);
}

fn account() -> InstanceId {
    InstanceId::generate()
}

fn started(programs: &Programs, account: InstanceId, count: usize) -> Vec<ProgramPlace> {
    (0..count)
        .map(|_| programs.start(account).unwrap())
        .collect()
}

#[test]
fn this_computer_runs_at_most_its_programs() {
    let programs = Programs::default();
    let mut places = started(&programs, account(), 256);
    places.extend(started(&programs, account(), 128));
    assert_eq!(programs.running(), 384);
    let refused = programs.start(account()).unwrap_err();
    assert_eq!(refused, (Refusal::ComputerFull, 384));
    assert_eq!(
        Refusal::ComputerFull.reason(),
        "this computer has too many MCP programs running"
    );
    assert_eq!(Refusal::ComputerFull.limit(), "computer");

    // One ending makes room for one more, and only one.
    places.pop();
    assert_eq!(programs.running(), 383);
    let more = started(&programs, account(), 1);
    let refused = programs.start(account()).unwrap_err();
    assert_eq!(refused, (Refusal::ComputerFull, 384));
    drop((places, more));
    assert_eq!(programs.running(), 0);
    assert!(lock(&programs.running).is_empty());
}

#[test]
fn an_account_may_start_what_it_and_this_computer_have_left() {
    let programs = Programs::default();
    let [busy, other] = [account(), account()];
    assert_eq!(programs.left(busy), 256);
    let mut places = started(&programs, busy, 200);
    assert_eq!([busy, other].map(|it| programs.left(it)), [56, 184]);
    places.extend(started(&programs, busy, 56));
    assert_eq!([busy, other].map(|it| programs.left(it)), [0, 128]);
    let others = started(&programs, other, 100);
    assert_eq!([busy, other].map(|it| programs.left(it)), [0, 28]);
    places.truncate(200);
    assert_eq!([busy, other].map(|it| programs.left(it)), [56, 84]);
    // What the others run may leave an account less than its own number does.
    let _more = started(&programs, other, 60);
    assert_eq!([busy, other].map(|it| programs.left(it)), [24, 24]);
    drop((places, others));
    assert_eq!(programs.left(busy), 256);
}

#[test]
fn whatever_one_account_runs_others_have_places_left() {
    let programs = Programs::default();
    let busy = account();
    let mut places = started(&programs, busy, MAX_ACCOUNT_PROGRAMS);
    let refused = programs.start(busy).unwrap_err();
    assert_eq!(refused, (Refusal::AccountPrograms, 256));
    assert_eq!(
        Refusal::AccountPrograms.reason(),
        "this account has too many MCP programs running"
    );
    assert_eq!(Refusal::AccountPrograms.limit(), "account_programs");
    // Half of what one may hold, for every other account together.
    let others = started(&programs, account(), 64);
    let _more = started(&programs, account(), 64);

    drop(others);
    let refused = programs.start(busy).unwrap_err();
    assert_eq!(refused, (Refusal::AccountPrograms, 320));
    places.pop();
    places.extend(started(&programs, busy, 1));
}
