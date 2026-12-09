//! What the second phone version added to a conversation, end to end through the dispatcher and
//! the client: what `computer.get` gives, the methods a computer does not serve yet, the panel
//! and its stream, and the limits that keep each answer and event to its size.
#![allow(clippy::unwrap_used)]

mod api_support;

use std::time::{Duration, Instant};

use api_support::{FakeComputer, chat, chat_json, pins};
use cm_chat_proto::Capability;
use cm_remote::api::{
    ApiError, ApiResponse, ChatPanel, Delivery, Dispatcher, GetComputer, Method, PanelChanges,
    PanelPart, PanelPlanItem, PhoneCapabilities, PhoneClient, PhoneFeature, RateLimits, Streams,
    WatchChatPanel, limits,
};
use cm_remote::{Event, Message, Request, RequestId, Response, SubscriptionId};
use serde_json::{Value, json};
use zeroize::Zeroizing;

fn ask(
    dispatcher: &mut Dispatcher,
    computer: &mut FakeComputer,
    limits: &mut RateLimits,
    method: &str,
    body: &Value,
) -> Result<Value, ApiError> {
    let request = Request {
        id: RequestId(1),
        method: method.to_owned(),
        body: Zeroizing::new(body.to_string().into_bytes()),
    };
    dispatcher
        .handle(computer, limits, &request, Instant::now())
        .map(|body| serde_json::from_slice(&body).unwrap())
        .map_err(|error| ApiError::from_remote(&error))
}

#[test]
fn a_phone_is_given_what_it_asked_for_and_the_computer_serves() {
    let mut dispatcher = Dispatcher::new(PhoneCapabilities::all());
    let mut computer = FakeComputer::default();
    let mut limits = RateLimits::new();
    let mut capabilities = Capability::V1.to_vec();
    capabilities.extend([Capability::FullItems, Capability::Terminal]);
    let hello = json!({
        "chat": { "protocol": 1, "capabilities": capabilities },
        "features": ["crew2", "crew9"],
    });
    let info = ask(
        &mut dispatcher,
        &mut computer,
        &mut limits,
        "computer.get",
        &hello,
    )
    .unwrap();
    let mut given = Capability::V1.to_vec();
    given.push(Capability::FullItems);
    assert_eq!(info["chat"]["capabilities"], json!(given));
    assert_eq!(info["features"], json!(["crew2"]));
    assert!(dispatcher.granted().has(Capability::FullItems));
    assert!(!dispatcher.granted().has(Capability::Terminal));
    assert!(dispatcher.granted().has_feature(PhoneFeature::Crew2));

    // Asked again of a computer that serves none of it, nothing is given any more.
    let mut older = FakeComputer {
        unserved: vec![Method::ToolDetail],
        ..FakeComputer::default()
    };
    let hello = api_support::chat::hello();
    let info = ask(
        &mut dispatcher,
        &mut older,
        &mut limits,
        "computer.get",
        &hello,
    )
    .unwrap();
    let methods: Vec<String> = serde_json::from_value(info["methods"].clone()).unwrap();
    assert!(!methods.iter().any(|name| name == "chat.toolDetail"));
    assert!(methods.iter().any(|name| name == "chat.panel"));
}

#[test]
fn a_method_the_computer_does_not_serve_is_refused_before_it_counts_or_is_read() {
    let mut dispatcher = Dispatcher::new(PhoneCapabilities::all());
    let mut computer = FakeComputer {
        unserved: vec![Method::BranchChat],
        ..FakeComputer::default()
    };
    let mut limits = RateLimits::new();
    let not_yet = Err(ApiError::Unsupported {
        what: cm_remote::api::NOT_YET.to_owned(),
    });
    for _ in 0..(limits::MAX_CONCURRENT_REQUESTS * 20) {
        let refused = ask(
            &mut dispatcher,
            &mut computer,
            &mut limits,
            "chat.branch",
            &json!({ "not": "even a request" }),
        );
        assert_eq!(refused, not_yet);
    }
    assert!(computer.calls.is_empty());
    // Nothing was counted: a request the computer serves still goes through.
    let panel = json!({ "chat": chat_json() });
    assert!(
        ask(
            &mut dispatcher,
            &mut computer,
            &mut limits,
            "chat.panel",
            &panel
        )
        .is_ok()
    );
}

#[test]
fn a_conversations_request_is_answered_only_with_its_own_kind() {
    let mut dispatcher = Dispatcher::new(PhoneCapabilities::all());
    let mut computer = FakeComputer {
        is_answering_wrong: true,
        ..FakeComputer::default()
    };
    let panel = json!({ "chat": chat_json() });
    let answer = ask(
        &mut dispatcher,
        &mut computer,
        &mut RateLimits::new(),
        "chat.panel",
        &panel,
    );
    assert_eq!(answer, Err(ApiError::Internal));
}

#[test]
fn the_panel_reads_and_writes_as_designed() {
    let panel: ChatPanel = serde_json::from_value(api_support::chat::panel_json()).unwrap();
    pins(&panel, api_support::chat::panel_json());
    let debug = format!("{panel:?}");
    assert!(!debug.contains("跑一次測試") && !debug.contains("週五"));
    pins(
        &PanelChanges {
            chat: chat(),
            revision: 4,
            parts: vec![
                PanelPart::Suggestion { suggestion: None },
                PanelPart::Activity {
                    stream_chars: 9,
                    is_clearing: false,
                },
                PanelPart::Reload,
            ],
        },
        json!({
            "chat": chat_json(), "revision": 4,
            "parts": [
                { "part": "suggestion" },
                { "part": "activity", "streamChars": 9, "isClearing": false },
                { "part": "reload" },
            ],
        }),
    );
}

#[test]
fn a_panels_changes_apply_in_order_and_ask_for_it_whole_when_they_must() {
    let mut panel: ChatPanel = serde_json::from_value(api_support::chat::panel_json()).unwrap();
    let plan = vec![
        serde_json::from_value::<PanelPlanItem>(
            json!({ "content": "寫測試", "status": "pending" }),
        )
        .unwrap(),
    ];
    let newer = PanelChanges {
        chat: chat(),
        revision: 4,
        parts: vec![
            PanelPart::Plan { plan: plan.clone() },
            PanelPart::Suggestion { suggestion: None },
        ],
    };
    assert!(panel.apply(newer.clone()));
    assert_eq!(
        (panel.revision, panel.plan.as_slice()),
        (4, plan.as_slice())
    );
    assert_eq!(panel.suggestion, None);
    assert_eq!(panel.tasks.len(), 1, "what did not change stays");

    // Older, or of another conversation: nothing changes.
    let mut older = newer.clone();
    older.revision = 3;
    older.parts = vec![PanelPart::Plan { plan: Vec::new() }];
    assert!(panel.apply(older));
    let mut elsewhere = newer;
    elsewhere.chat.session = "44444444-2222-4333-8444-555555555555".to_owned();
    elsewhere.revision = 9;
    elsewhere.parts = vec![PanelPart::Plan { plan: Vec::new() }];
    assert!(panel.apply(elsewhere));
    assert_eq!(panel.plan, plan);

    let reload = PanelChanges {
        chat: chat(),
        revision: 5,
        parts: vec![PanelPart::Reload],
    };
    assert!(!panel.apply(reload));
}

#[test]
fn a_panel_event_that_would_not_fit_or_finds_the_phone_behind_goes_out_as_reload() {
    let mut streams = Streams::new();
    let small = PanelChanges {
        chat: chat(),
        revision: 2,
        parts: vec![PanelPart::Suggestion {
            suggestion: Some("跑一次測試".to_owned()),
        }],
    };
    assert!(streams.panel_event(&small, 0).unwrap().is_none());
    let watching = streams.watch_panel();
    assert_eq!(streams.watch_panel(), watching, "asking again keeps it");
    let parts = |message: Option<Message>| {
        let Some(Message::Event(event)) = message else {
            panic!("expected an event");
        };
        assert!(event.body.len() <= limits::PANEL_EVENT_BYTES);
        let changes: PanelChanges = serde_json::from_slice(&event.body).unwrap();
        (event.sequence, changes.parts)
    };
    let (sequence, sent) = parts(streams.panel_event(&small, 0).unwrap());
    assert_eq!((sequence, sent), (1, small.parts.clone()));
    let large = PanelChanges {
        parts: vec![PanelPart::Suggestion {
            suggestion: Some("字".repeat(limits::PANEL_EVENT_BYTES)),
        }],
        ..small.clone()
    };
    assert_eq!(
        parts(streams.panel_event(&large, 0).unwrap()),
        (2, vec![PanelPart::Reload])
    );
    let behind = streams
        .panel_event(&small, limits::MAX_LAG_BYTES + 1)
        .unwrap();
    assert_eq!(parts(behind), (3, vec![PanelPart::Reload]));
    assert!(streams.unwatch_panel().is_some());
    assert!(streams.panel_event(&small, 0).unwrap().is_none());
}

#[test]
fn the_client_follows_a_panel_and_asks_for_it_again_after_a_gap() {
    let mut client: PhoneClient<()> = PhoneClient::new();
    let mut dispatcher = Dispatcher::new(PhoneCapabilities::all());
    let mut computer = FakeComputer::default();
    let mut limits = RateLimits::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut call = |client: &mut PhoneClient<()>, sent: (RequestId, Message)| {
        let (_, Message::Request(request)) = sent else {
            panic!("expected a request");
        };
        let result = dispatcher.handle(&mut computer, &mut limits, &request, Instant::now());
        client.on_response(Response {
            id: request.id,
            result,
        })
    };
    let hello: GetComputer = serde_json::from_value(api_support::chat::hello()).unwrap();
    let sent = client.call(hello, deadline, ()).unwrap();
    call(&mut client, sent);
    assert!(client.is_given(Capability::FullItems));
    assert!(client.has(PhoneFeature::Crew2));
    assert!(client.serves(Method::WatchPanel));
    let sent = client
        .call(WatchChatPanel { chat: chat() }, deadline, ())
        .unwrap();
    let Some(cm_remote::api::Reply::Answer {
        result: Ok(ApiResponse::WatchPanel(watching)),
        ..
    }) = call(&mut client, sent)
    else {
        panic!("expected the panel's subscription");
    };
    let event = |sequence: u64| Event {
        subscription: SubscriptionId(watching.subscription),
        sequence,
        body: Zeroizing::new(
            json!({ "chat": chat_json(), "revision": sequence, "parts": [{ "part": "reload" }] })
                .to_string()
                .into_bytes(),
        ),
    };
    assert!(matches!(
        client.on_event(&event(1), deadline),
        Delivery::Panel(_)
    ));
    let Delivery::Resync(Message::Request(again)) = client.on_event(&event(3), deadline) else {
        panic!("a gap asks for the panel again");
    };
    assert_eq!(again.method, "chat.watchPanel");
}

#[test]
fn the_new_pages_and_lists_keep_to_their_limits() {
    assert_eq!(limits::TOOL_DETAIL_PAGE_BYTES, 64 * 1024);
    assert_eq!(limits::TASK_OUTPUT_PAGE_BYTES, 64 * 1024);
    assert_eq!(limits::PANEL_EVENT_BYTES, 32 * 1024);
    assert_eq!(limits::MAX_CHAT_FILES, 12);
    assert_eq!(limits::MAX_WORKTREES, 50);
    assert_eq!(limits::MAX_STREAMED_THINKING_BYTES, 16 * 1024);
    const { assert!(limits::TOOL_DETAIL_PAGE_BYTES * 2 < limits::MAX_BODY_BYTES) };
    assert_eq!(limits::PANEL_EVENT_INTERVAL, Duration::from_secs(1));
    let panel = serde_json::to_vec(&api_support::chat::panel_json()).unwrap();
    assert!(panel.len() < limits::MAX_BODY_BYTES);
}
