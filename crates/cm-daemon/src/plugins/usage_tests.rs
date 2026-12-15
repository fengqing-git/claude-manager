use pretty_assertions::assert_eq;

use super::*;

fn denied(reason: Option<&str>) -> ApiError {
    let error = ApiError::denied("refused");
    match reason {
        Some(reason) => error.with_param("reason", reason),
        None => error,
    }
}

#[test]
fn refusals_are_grouped_by_code_and_reason_and_the_daemons_answers_left_out() {
    let usage = Usage::default();
    for _ in 0..4 {
        usage.called("folders.add");
    }
    usage.refused("folders.add", &denied(Some("only_the_person")));
    usage.refused("folders.add", &denied(None));
    usage.refused("folders.add", &denied(Some("only_the_person")));
    usage.refused("folders.add", &ApiError::rate_limited(100));
    // The daemon's own refusal, and answers that refuse nothing.
    let forbidden = ApiError::denied("not that folder").with_app_code("folder_forbidden");
    usage.refused("folders.add", &forbidden);
    usage.refused("folders.add", &ApiError::invalid("wrong"));
    usage.refused("folders.add", &ApiError::internal("broken"));
    let denial = |reason: &str, count| PluginDenial {
        reason: reason.to_owned(),
        count,
    };
    assert_eq!(
        usage.counts().methods(),
        [PluginMethodUsage {
            method: "folders.add".to_owned(),
            calls: 4,
            denied: vec![denial("denied:only_the_person", 2), denial("denied", 1)],
            rate_limited: 1,
        }]
    );
}

#[test]
fn names_are_cut_and_counted_up_to_a_limit() {
    assert_eq!(cut(&"字".repeat(100)).len(), 126);
    assert_eq!(cut("accounts.list"), "accounts.list");
    let usage = Usage::default();
    for n in 0..MAX_NAMES + 10 {
        usage.called(&format!("made.up{n}"));
    }
    usage.called("made.up0");
    let methods = usage.counts().methods();
    assert_eq!(methods.len(), MAX_NAMES);
    assert_eq!(
        (methods[0].method.as_str(), methods[0].calls),
        ("made.up0", 2)
    );
}

#[test]
fn a_subscription_counts_each_event_it_lists_once() {
    let usage = Usage::default();
    let names: Vec<String> = ["accounts.changed", "chats.listChanged", "accounts.changed"]
        .map(str::to_owned)
        .to_vec();
    usage.subscribed(&names);
    let too_many: Vec<String> = (0..MAX_EVENT_NAMES + 1)
        .map(|n| format!("event{n}"))
        .collect();
    usage.subscribed(&too_many);
    let calls: Vec<(String, u64)> = usage
        .counts()
        .methods()
        .into_iter()
        .map(|method| (method.method, method.calls))
        .filter(|(name, _)| !name.starts_with("event"))
        .collect();
    assert_eq!(
        calls,
        [
            ("accounts.changed".to_owned(), 1),
            ("chats.listChanged".to_owned(), 1)
        ]
    );
    assert_eq!(usage.counts().methods.len(), 2 + MAX_EVENT_NAMES);
}
