//! Streams of held sessions: `terminal.attach` with `host` starts one, `chatHost.attach`
//! watches it again. The messages they add are in [`crate::StreamEvent`] (`replay`,
//! `resize`, `live`, `detached`) and [`crate::StreamCommand`] (`detach`).

use serde::{Deserialize, Serialize};

use super::ChatHostRole;
use crate::stream::AttachParams;

/// Parameters of `terminal.attach`: a new session, which the daemon holds for a chat host
/// when `host` names one of its roles. Then leaving, unlike `close`, leaves it running.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AttachTerminal {
    #[serde(flatten)]
    #[cfg_attr(feature = "ts", ts(flatten))]
    pub session: AttachParams,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub host: Option<ChatHostSlot>,
    /// The program goes on with a conversation that only one at a time may have open, and the
    /// person agreed that what the app has at work in it ends for that.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub stops_work: bool,
}

impl From<AttachParams> for AttachTerminal {
    fn from(session: AttachParams) -> Self {
        Self {
            session,
            host: None,
            stops_work: false,
        }
    }
}

/// The role of a chat host a new session fills.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChatHostSlot {
    pub id: String,
    pub role: ChatHostRole,
}

/// Parameters of `chatHost.attach`: watch a held session again, from a replay of what it
/// kept on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AttachChatHost {
    pub host: String,
    pub role: ChatHostRole,
    /// How much output the client has already: bytes of the terminal's output, or the
    /// bridge's last line number. The replay starts right after it, or at the oldest kept
    /// when it is older or absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "number"))]
    pub after: Option<u64>,
}

/// Result of `chatHost.attach`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ChatHostAttached {}

/// The first message of a `chatHost.attach` stream: what the replay after it covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatHostReplay {
    /// The position of the first output replayed: later than `after` asked when that is no
    /// longer kept.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub from: u64,
    /// The position the output had reached when the replay began.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub next: u64,
    /// How many of the DATA bytes that follow redraw the terminal as it stood at `from`
    /// (scrollback, screen, cursor, modes), for the output before `from` that is no longer
    /// kept. 0 when the replay is the recorded output alone, and always for the bridge.
    pub snapshot: u32,
}

/// Why the daemon let go of a viewer; the program goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ChatHostDetachReason {
    /// Another `chatHost.attach` to the same role took over.
    TakenOver,
    /// The viewer fell too far behind; attaching again with `after` catches up.
    Lagged,
    /// The conversation the daemon runs went on in a new `claude` (full access on or off, a
    /// rebuild): the host's terminal is that one's now, and attaching again watches it.
    Relaunched,
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;
    use crate::stream::{Program, StreamCommand, StreamEvent, TerminalEnv, TtySize};

    #[test]
    fn a_held_terminal_attach_adds_host_to_the_usual_parameters() {
        let wire = json!({
            "instance": "work",
            "program": {"shell": {"argv": ["python3", "-I"]}},
            "cwd": "/Users/me/app",
            "tty": null,
            "env": {"colorterm": null, "termProgram": null, "termProgramVersion": null},
            "origin": "",
            "clipboard": true,
            "host": {"id": "h1", "role": "bridge"},
        });
        let params: AttachTerminal = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(
            params,
            AttachTerminal {
                session: AttachParams {
                    instance: "work".into(),
                    program: Program::Shell {
                        argv: Some(vec!["python3".into(), "-I".into()]),
                    },
                    cwd: "/Users/me/app".into(),
                    tty: None,
                    env: TerminalEnv::default(),
                    origin: String::new(),
                    clipboard: true,
                    sub_session: false,
                },
                host: Some(ChatHostSlot {
                    id: "h1".into(),
                    role: ChatHostRole::Bridge,
                }),
                stops_work: false,
            }
        );
        assert_eq!(serde_json::to_value(&params).unwrap(), wire);

        let plain = AttachTerminal::from(params.session);
        let wire = serde_json::to_value(&plain).unwrap();
        assert!(wire.get("host").is_none(), "{wire}");
        assert_eq!(
            serde_json::from_value::<AttachTerminal>(wire).unwrap(),
            plain
        );
        let agreed = AttachTerminal {
            stops_work: true,
            ..plain
        };
        assert_eq!(serde_json::to_value(agreed).unwrap()["stopsWork"], true);
    }

    #[test]
    fn attaching_again_names_a_role_and_where_to_go_on() {
        let params: AttachChatHost =
            serde_json::from_value(json!({"host": "h1", "role": "terminal", "after": 4096}))
                .unwrap();
        assert_eq!(params.role, ChatHostRole::Terminal);
        assert_eq!(params.after, Some(4096));
        let fresh: AttachChatHost =
            serde_json::from_value(json!({"host": "h1", "role": "bridge"})).unwrap();
        assert_eq!(
            serde_json::to_value(&fresh).unwrap(),
            json!({"host": "h1", "role": "bridge"})
        );
        assert!(
            serde_json::from_value::<AttachChatHost>(json!({"host": "h1", "role": "pty"})).is_err()
        );
        assert_eq!(
            serde_json::to_value(ChatHostAttached {}).unwrap(),
            json!({})
        );
    }

    #[test]
    fn held_stream_messages_have_the_documented_shapes() {
        let cases = [
            (
                serde_json::to_value(StreamEvent::Replay(ChatHostReplay {
                    from: 1,
                    next: 9,
                    snapshot: 0,
                })),
                json!({"replay": {"from": 1, "next": 9, "snapshot": 0}}),
            ),
            (
                serde_json::to_value(StreamEvent::Resize(TtySize { cols: 80, rows: 24 })),
                json!({"resize": {"cols": 80, "rows": 24}}),
            ),
            (
                serde_json::to_value(StreamEvent::Live { next: 9 }),
                json!({"live": {"next": 9}}),
            ),
            (
                serde_json::to_value(StreamEvent::Detached {
                    reason: ChatHostDetachReason::TakenOver,
                }),
                json!({"detached": {"reason": "taken_over"}}),
            ),
            (
                serde_json::to_value(StreamEvent::Detached {
                    reason: ChatHostDetachReason::Lagged,
                }),
                json!({"detached": {"reason": "lagged"}}),
            ),
            (
                serde_json::to_value(StreamEvent::Detached {
                    reason: ChatHostDetachReason::Relaunched,
                }),
                json!({"detached": {"reason": "relaunched"}}),
            ),
            (
                serde_json::to_value(StreamEvent::Relaunching {}),
                json!({"relaunching": {}}),
            ),
            (
                serde_json::to_value(StreamCommand::Detach {}),
                json!({"detach": {}}),
            ),
        ];
        for (actual, expected) in cases {
            let actual = actual.unwrap();
            assert_eq!(actual, expected);
            if actual.get("detach").is_some() {
                assert_eq!(
                    serde_json::from_value::<StreamCommand>(actual).unwrap(),
                    StreamCommand::Detach {}
                );
            } else {
                serde_json::from_value::<StreamEvent>(actual).unwrap();
            }
        }
        assert_eq!(format!("{:?}", StreamCommand::Detach {}), "Detach");
    }
}
