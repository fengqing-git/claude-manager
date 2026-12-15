//! An API of made-up types: one for each way the daemon's types are written in TypeScript.

use cm_proto::plugin_api::{Access, EventExposure, Exposed, ExposedEvent, Exposure, Scope};
use pretty_assertions::assert_eq;

use crate::api::{self, ApiError};
use crate::model::Api;
use crate::overrides::Overrides;
use crate::repository::Repository;
use crate::rust::Sources;
use crate::{json, ts, wit};

const DECLARATIONS: [&str; 15] = [
    r#"
import type { OrderLine } from "./OrderLine";

/**
 * What a customer bought, with at most [`MAX_LINES`](crate::MAX_LINES) lines and a note of
 * [`MAX_NOTE_BYTES`]. `order.list` has them all, `order.forget` none; `customer.name` is in
 * [`OrderLine`]. `None` for the ones [`OrderState::InTransit`].
 */
export type Order = { id: OrderId, customerId: string,
/**
 * Not yet, while it is `None`.
 */
paidAt: string | null, total: number, weight: number, isGift: boolean, lines: Array<OrderLine>, note?: string, labels: { [key in string]: string }, extra: Record<string, unknown>, raw?: unknown, state: OrderState, payment: Payment, shipping: Shipping, discount: Discount, entry: Entry, history: Page<OrderLine>, error: OrderError | null, };
"#,
    "export type OrderId = string;",
    "export type OrderQuery = { id: OrderId, sort: OrderSort, };",
    r#"export type OrderSort = "newest" | "oldest";"#,
    "export type OrderLine = { from: string, count: number, };",
    r#"export type OrderState = "open" | "in_transit";"#,
    r#"export type Payment = "cash" | { "card": Card } | { "transfer": { account: string, } };"#,
    "export type Card = { number: string, };",
    r#"export type Shipping = { "kind": "pickup" } | { "kind": "courier", address: string, floor: number | null, };"#,
    r#"export type Discount = { "kind": "none" } | { "kind": "share", "value": number };"#,
    r#"export type Entry = { "type": "line" } & OrderLine | { "type": "card" } & Card | { "type": "unknown" };"#,
    "export type Page<T> = { items: Array<T>, next?: number, };",
    "export type OrderError = { code: string, };",
    r#"export type OrderChange = "paid" | "sent";"#,
    r#"export type Event = { "event": "order.changed", "data": OrderChange } | { "event": "closing" };"#,
];

const SOURCES: &str = r#"
pub const MAX_LINES: usize = 4 * 25;
const MAX_NOTE_BYTES: usize = 2 * 1024;

pub struct Order {
    pub id: OrderId,
    pub customer_id: String,
    pub paid_at: Option<jiff::Timestamp>,
    pub total: u64,
    pub weight: f32,
    pub lines: Vec<OrderLine>,
}

pub struct OrderId(String);

pub struct OrderLine {
    pub from: String,
    pub count: std::num::NonZeroU16,
}

pub enum OrderState {
    Open,
    /// On its way, by `order.list`; `order.changed` tells when it is not.
    InTransit,
}

pub enum Shipping {
    Pickup,
    /// To the door.
    Courier { address: String, floor: Option<i8> },
}

pub enum Discount {
    None,
    Share(u8),
}

pub struct Page<T> {
    pub items: Vec<T>,
    pub next: Option<u32>,
}

pub enum Event {
    /// An order is not what it was.
    #[serde(rename = "order.changed")]
    OrderChanged(OrderChange),
    #[serde(rename = "closing")]
    Closing,
}
"#;

const OVERRIDES: &str = r#"
[words]
customer = "client"
[types]
OrderError = "refusal"
"#;

const LIST: Exposed = Exposed {
    method: "order.list",
    stream: false,
    params: "()",
    output: "Vec<Order>",
    exposure: Exposure::Plugin {
        scope: Scope::Proxies,
        access: Access::Read,
        api: "orders.list",
    },
    docs: " Every order.\n\n Newest first.\n",
};

/// Closed, and so nowhere but in the docs that name it.
const FORGET: Exposed = Exposed {
    method: "order.forget",
    stream: false,
    params: "OrderId",
    output: "()",
    exposure: Exposure::Never,
    docs: "",
};

fn repository(declarations: &[&str], sources: &str, overrides: &str) -> Repository {
    let declarations = declarations.iter().map(|text| {
        let declaration = ts::parse(text).unwrap();
        (declaration.name.clone(), declaration)
    });
    let mut read = Sources::default();
    read.read_text(sources).unwrap();
    let overrides: Overrides = toml::from_str(overrides).unwrap();
    Repository {
        declarations: declarations.collect(),
        sources: read,
        overrides,
        wit: Vec::new(),
    }
}

#[test]
fn every_way_of_writing_a_type_has_a_public_one() {
    let repository = repository(&DECLARATIONS, SOURCES, OVERRIDES);
    repository
        .overrides
        .check(&repository.declarations)
        .unwrap();
    let state = Exposed {
        method: "order.state",
        params: "OrderQuery",
        output: "Option<OrderState>",
        exposure: Exposure::Plugin {
            scope: Scope::Proxies,
            access: Access::Write,
            api: "orderState",
        },
        docs: "",
        ..LIST
    };
    let events = [
        ("order.changed", heard(Scope::Proxies, "orders.changed")),
        ("closing", heard(Scope::Settings, "shop.closing")),
        ("order.forgotten", EventExposure::Never),
    ];
    let events = events.map(|(event, exposure)| ExposedEvent { event, exposure });
    let api = api::build(&repository, &[LIST, state, FORGET], &events).unwrap();

    let mut text = json::text(&api).unwrap();
    for (name, file) in wit::files(&api) {
        text.push_str(&format!("\n=== {name}\n{file}"));
    }
    insta::assert_snapshot!(text);
}

#[test]
fn refuses_a_type_it_would_have_to_guess() {
    for (declaration, error) in [
        (
            "export type Order = { total: number, };",
            "the Rust sources do not say how wide the number Order.total is",
        ),
        (
            "export type Order = { line: OrderLine, };",
            "no declaration of OrderLine; run 'just gen'",
        ),
        (
            "export type Order = { next: Order | null, };",
            "Order contains itself, which WIT has no types for",
        ),
        (
            "export type Order = { paidAt: string, paid_at: string, };",
            "paidAt and Order.paid_at would both be called paid-at",
        ),
        (
            r#"export type Order = "1st" | "2nd";"#,
            r#"Order.1st: "1st" is no WIT name"#,
        ),
        (
            "export type Order = { note?: string | null, };",
            "Order.note: Union([String, Null]) is not a type this can make public",
        ),
        (
            "export type Order = { note: string | boolean, };",
            "Order.note: Union([String, Boolean]) is not a type this can make public",
        ),
        (
            "export type Order = Record<symbol, never>;",
            "Order: Object([]) is not a type this can make public",
        ),
        (
            r#"export type Order = { "kind": "gift" } | { "type": "sale" };"#,
            "Order: Object",
        ),
    ] {
        let repository = repository(&[declaration], "", "");
        let found = refusal(&repository, &[LIST], &[]);
        assert!(found.starts_with(error), "{found}");
    }
}

#[test]
fn refuses_what_no_function_or_event_can_be() {
    let repository = repository(&["export type Order = { id: string, };"], "", "");
    let stream = Exposed {
        stream: true,
        ..LIST
    };
    let same = Exposed {
        method: "order.all",
        ..LIST
    };
    let changed = ExposedEvent {
        event: "order.changed",
        exposure: heard(Scope::Proxies, "orders.changed"),
    };
    for (methods, events, error) in [
        (
            &[stream][..],
            &[][..],
            "order.list is a stream, which no function answers with",
        ),
        (
            &[LIST, same],
            &[],
            r#"orders.list has no name of its own in the interface proxies: "orders-list""#,
        ),
        (
            &[LIST],
            &[changed],
            "'just gen' wrote no event order.changed",
        ),
    ] {
        assert_eq!(refusal(&repository, methods, events), error);
    }
}

fn heard(scope: Scope, api: &'static str) -> EventExposure {
    EventExposure::Plugin { scope, api }
}

/// What is wrong, after the method or event it is in.
fn refusal(repository: &Repository, methods: &[Exposed], events: &[ExposedEvent]) -> String {
    let built: Result<Api, ApiError> = api::build(repository, methods, events);
    match built.unwrap_err() {
        ApiError::Method { source, .. } | ApiError::Event { source, .. } => source.to_string(),
        other => other.to_string(),
    }
}
