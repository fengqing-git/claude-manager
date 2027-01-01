//! The card of something `agy` asks before it does it, and the answer it is given.

use std::collections::BTreeMap;

use cm_chat_proto::limits::{MAX_OTHER_CHARS, bound_tool_input, cut_chars};
use cm_chat_proto::{CardAsk, CardWords, PermissionDecision};
use serde_json::{Value, json};

use super::allowed::Grant;
use super::call::Call;
use super::rows::{Known, full_name, known};
use super::wire::{list, text};
use crate::translate::pending_card;
use crate::wire::{PermissionRequest, RequestKind};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Approval {
    pub(crate) ask: CardAsk,
    /// What the desktop draws in place of the description and the detail; null where it is to
    /// draw those.
    pub(crate) input: Value,
    /// What this app says on it, line by line.
    pub(crate) words: Vec<CardWords>,
    /// What a yes for the rest of the conversation holds for.
    pub(crate) grant: Option<Grant>,
}

/// Where a request comes from, and what it may be compared with.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Asker<'a> {
    pub(crate) servers: &'a [String],
    pub(crate) cwd: &'a str,
    /// The subagent that asks, by its name, empty where it has none.
    pub(crate) agent: Option<&'a str>,
}

fn line(code: &str, params: &[(&str, &str)], text: String) -> CardWords {
    let params = params.iter().filter(|(_, value)| !value.is_empty());
    CardWords {
        code: Some(code.to_owned()).filter(|code| !code.is_empty()),
        params: params
            .map(|(name, value)| ((*name).to_owned(), json!(value)))
            .collect::<BTreeMap<_, _>>(),
        text,
        place: None,
    }
}

impl Approval {
    pub(crate) fn of(call: &Call, asker: Asker<'_>) -> Self {
        let Known { tool, mut input } = known(call, asker.servers);
        let grant = Grant::of(call, &full_name(call, asker.servers), asker.cwd);
        let words = said(call, &input, asker.agent, grant.as_ref());
        let description: Vec<&str> = words.iter().map(|line| line.text.as_str()).collect();
        let description = description.join("\n");
        if let Value::Object(fields) = &mut input {
            fields.remove("description");
            if !description.is_empty() {
                fields.insert("description".to_owned(), json!(description));
            }
        }
        let request = PermissionRequest {
            id: String::new(),
            kind: RequestKind::Permission,
            tool: tool.clone(),
            input: Some(input.clone()),
            can_remember: grant.is_some(),
            suggestions: Vec::new(),
        };
        let ask = pending_card(&request).map(|card| card.ask);
        // One it would have to cut without a word is drawn from the card's detail.
        let is_whole = bound_tool_input(&input) == input;
        Self {
            ask: ask.unwrap_or(CardAsk::Permission {
                tool,
                subject: String::new(),
                description: None,
                options: Vec::new(),
                detail: None,
                detail_total: None,
            }),
            input: if is_whole { input } else { Value::Null },
            words,
            grant,
        }
    }

    /// The same for the desktop, as it reads what stands beside a card; null where nothing does.
    pub(crate) fn told(&self) -> Value {
        if self.words.is_empty() {
            return Value::Null;
        }
        let line = |line: &CardWords| match &line.code {
            Some(code) => json!({ "text": line.text, "code": code, "params": line.params }),
            None => json!({ "text": line.text }),
        };
        self.words.iter().map(line).collect()
    }
}

/// That a command leaves `agy`'s own sandbox, ahead of whatever the model wrote, which may be cut;
/// who asks, what the call says of itself, what of it the rest of the card does not show, and how
/// far a yes for the rest of the conversation goes.
fn said(call: &Call, input: &Value, agent: Option<&str>, grant: Option<&Grant>) -> Vec<CardWords> {
    let is_set = |key: &str| call.args.get(key) == Some(&Value::Bool(true));
    let mut said = Vec::new();
    if call.leaves_sandbox() {
        let text =
            "这条命令要跳出 Antigravity 自己的限制来跑：能改这个账号能改的任何文件，也能联网。";
        said.push(line("agy_card_outside_sandbox", &[], text.to_owned()));
    }
    if let Some(name) = agent {
        let who = match name {
            "" => "子代理要做这件事。".to_owned(),
            name => format!("子代理「{name}」要做这件事。"),
        };
        said.push(line("agy_card_subagent", &[("agent", name)], who));
    }
    let own = text(input, "description").unwrap_or_default().trim();
    if !own.is_empty() {
        said.push(line("", &[], cut_chars(own, MAX_OTHER_CHARS).to_owned()));
    }
    if is_set("Overwrite") {
        let text = "会盖掉这个文件原来的内容。".to_owned();
        said.push(line("agy_card_overwrites", &[], text));
    }
    if is_set("Append") {
        let text = "会接在这个文件原来的内容后面。".to_owned();
        said.push(line("agy_card_appends", &[], text));
    }
    if is_set("IsDaemon") {
        let text = "会一直在背景里跑。".to_owned();
        said.push(line("agy_card_daemon", &[], text));
    }
    said.extend(grant.map(|grant| match grant {
        Grant::Command(_) => line(
            "agy_card_session_command",
            &[],
            "选「这次对话都允许」以后，一模一样的命令不再问。".to_owned(),
        ),
        Grant::Files { folder, .. } if grant.is_edits() => line(
            "agy_card_session_edits",
            &[("folder", folder)],
            format!("选「这次对话都允许」以后，改 {folder} 里的文件不再问。"),
        ),
        Grant::Files { folder, .. } => line(
            "agy_card_session_reads",
            &[("folder", folder)],
            format!("选「这次对话都允许」以后，读 {folder} 里的文件不再问。"),
        ),
        Grant::Tool(tool) => line(
            "agy_card_session_tool",
            &[("tool", tool)],
            format!("选「这次对话都允许」以后，{tool} 不再问。"),
        ),
    }));
    said
}

/// The id of the way out that `decision` is, of those `params` has.
fn option_of(params: &Value, decision: PermissionDecision) -> Option<&str> {
    let kind = match decision {
        PermissionDecision::Allow | PermissionDecision::AllowSession => "allow_once",
        PermissionDecision::Deny => "reject_once",
        PermissionDecision::Unknown => return None,
    };
    let mut options = list(params, "options").iter();
    let option = options.find(|option| text(option, "kind") == Some(kind))?;
    text(option, "optionId")
}

/// The answer to `session/request_permission`; none where `agy` does not offer such a one.
pub(crate) fn answer(params: &Value, decision: PermissionDecision) -> Option<Value> {
    let option = option_of(params, decision)?;
    Some(json!({ "outcome": { "outcome": "selected", "optionId": option } }))
}

/// To whatever still waits as its turn is stopped.
pub(crate) fn cancelled() -> Value {
    json!({ "outcome": { "outcome": "cancelled" } })
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::Timestamp;
    use pretty_assertions::assert_eq;

    use super::*;

    const ASKER: Asker<'_> = Asker {
        servers: &[],
        cwd: "/home/lab/work",
        agent: None,
    };

    fn call(name: &str, args: &Value) -> Call {
        let told = json!({ "toolCallId": "1", "name": name, "rawInput": args });
        Call::new(&told, Timestamp::UNIX_EPOCH).expect("a call")
    }

    fn codes(approval: &Approval) -> Vec<&str> {
        let codes = approval.words.iter().map(|line| line.code.as_deref());
        codes.map(Option::unwrap_or_default).collect()
    }

    #[test]
    fn a_command_is_shown_whole() {
        let args = json!({ "CommandLine": "echo hi", "toolSummary": "Echo" });
        let approval = Approval::of(&call("run_command", &args), ASKER);
        let CardAsk::Permission {
            tool,
            subject,
            detail,
            description,
            ..
        } = &approval.ask
        else {
            panic!("{:?}", approval.ask);
        };
        assert_eq!((tool.as_str(), subject.as_str()), ("Bash", "echo hi"));
        assert_eq!(detail.as_deref(), Some("echo hi"));
        assert!(
            description
                .as_deref()
                .is_some_and(|said| said.starts_with("Echo\n"))
        );
        assert_eq!(codes(&approval), ["", "agy_card_session_command"]);
        assert_eq!(approval.told()[1]["code"], "agy_card_session_command");
    }

    #[test]
    fn a_command_that_leaves_the_sandbox_says_so_ahead_of_the_models_own_words() {
        let run = |leaves: Value, summary: &str| {
            let args =
                json!({ "CommandLine": "ls", "toolSummary": summary, "BypassSandbox": leaves });
            let asker = Asker {
                agent: Some("Ada"),
                ..ASKER
            };
            Approval::of(&call("run_command", &args), asker)
        };
        let outside = run(json!(true), &"x".repeat(MAX_OTHER_CHARS));
        assert_eq!(
            codes(&outside),
            ["agy_card_outside_sandbox", "agy_card_subagent", ""]
        );
        assert_eq!(outside.told()[0]["code"], "agy_card_outside_sandbox");
        assert_eq!(outside.grant, None);
        let CardAsk::Permission { description, .. } = &outside.ask else {
            panic!("{:?}", outside.ask);
        };
        let first = description.as_deref().and_then(|said| said.lines().next());
        assert_eq!(first, Some(outside.words[0].text.as_str()));
        let inside = run(json!(false), "Look");
        assert_eq!(
            codes(&inside),
            ["agy_card_subagent", "", "agy_card_session_command"]
        );
    }

    #[test]
    fn it_says_whose_it_is_and_what_becomes_of_the_file() {
        let args = json!({ "Path": "/home/lab/work/a", "Content": "x", "Overwrite": true });
        let asker = Asker {
            agent: Some("Ada"),
            ..ASKER
        };
        let approval = Approval::of(&call("write_file", &args), asker);
        assert_eq!(
            codes(&approval),
            [
                "agy_card_subagent",
                "agy_card_overwrites",
                "agy_card_session_edits"
            ]
        );
        assert_eq!(approval.input["content"], "x");
    }

    #[test]
    fn a_change_too_long_to_show_is_not_shown_as_if_it_were_whole() {
        let args = json!({ "Path": "/home/lab/work/a", "Content": "x".repeat(400_000) });
        let approval = Approval::of(&call("write_file", &args), ASKER);
        assert_eq!(approval.input, Value::Null);
        let CardAsk::Permission { detail_total, .. } = approval.ask else {
            panic!("another ask");
        };
        assert!(detail_total.is_some());
    }

    #[test]
    fn an_answer_goes_by_the_kind_of_the_way_out() {
        let params = json!({ "options": [
            { "optionId": "yes-7", "kind": "allow_once" },
            { "optionId": "no-7", "kind": "reject_once" },
        ] });
        let of = |decision| answer(&params, decision);
        let selected =
            |id: &str| Some(json!({ "outcome": { "outcome": "selected", "optionId": id } }));
        assert_eq!(of(PermissionDecision::Allow), selected("yes-7"));
        assert_eq!(of(PermissionDecision::AllowSession), selected("yes-7"));
        assert_eq!(of(PermissionDecision::Deny), selected("no-7"));
        assert_eq!(of(PermissionDecision::Unknown), None);
        assert_eq!(answer(&json!({}), PermissionDecision::Allow), None);
    }
}
