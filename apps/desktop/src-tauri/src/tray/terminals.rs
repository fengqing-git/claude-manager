//! The menu bar extra's row that says a phone is using a conversation's terminal
//! (`ChatHost::phone_terminals`). A snapshot leaves the hosts out, so they are listed once per
//! snapshot; `chatHost.changed` and `chatHost.removed` keep it current after that.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use cm_model::Language;
use cm_proto::method::ChatHostList;
use cm_proto::{ChatHost, ChatHostQuery, ChatHostState};
use tauri::{AppHandle, Manager, Runtime};

use crate::link::DaemonLink;

/// Which phones have which live host's terminal open, as `(phone, name)` in the order they
/// opened it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PhoneTerminals {
    by_host: BTreeMap<String, Vec<(String, String)>>,
}

impl PhoneTerminals {
    pub(crate) const fn new() -> Self {
        Self {
            by_host: BTreeMap::new(),
        }
    }

    pub(crate) fn follow(&mut self, host: &ChatHost) {
        let phones: Vec<(String, String)> = match host.state {
            ChatHostState::Live => host
                .phone_terminals
                .iter()
                .map(|phone| (phone.phone.clone(), phone.name.as_str().to_owned()))
                .collect(),
            ChatHostState::Ended { .. } => Vec::new(),
        };
        if phones.is_empty() {
            self.by_host.remove(&host.id);
        } else {
            self.by_host.insert(host.id.clone(), phones);
        }
    }

    pub(crate) fn forget(&mut self, host: &str) {
        self.by_host.remove(host);
    }

    /// Every host, as `chatHost.list` has them, in place of what was known.
    pub(crate) fn take(&mut self, hosts: &[ChatHost]) {
        self.by_host.clear();
        for host in hosts {
            self.follow(host);
        }
    }

    /// The names of the phones using a terminal now, each phone once.
    pub(crate) fn names(&self) -> Vec<&str> {
        let mut seen: Vec<(&str, &str)> = Vec::new();
        for (phone, name) in self.by_host.values().flatten() {
            if !seen.iter().any(|(known, _)| *known == phone.as_str()) {
                seen.push((phone, name));
            }
        }
        seen.into_iter().map(|(_, name)| name).collect()
    }
}

/// The snapshot whose hosts were last asked for, so each is asked for once.
static ASKED_FOR: AtomicU64 = AtomicU64::new(0);

/// Lists the hosts once per snapshot; the answer goes into the extra's model. A background
/// service that can't say leaves the row out until a host changes.
pub(crate) fn ask_hosts_once<R: Runtime>(app: &AppHandle<R>, snapshot: u64) {
    if snapshot == 0 || ASKED_FOR.swap(snapshot, Ordering::Relaxed) == snapshot {
        return;
    }
    let Some(link) = app.try_state::<DaemonLink>() else {
        return;
    };
    let link = link.inner().clone();
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        match link
            .call_typed::<ChatHostList>(ChatHostQuery { instance: None })
            .await
        {
            Ok(hosts) => crate::native::take_chat_hosts(&handle, &hosts),
            Err(error) => {
                tracing::debug!(code = %error.code, "no chat hosts for the menu bar extra");
            }
        }
    });
}

/// One phone by name, several by how many; menus use title case in English.
pub(crate) fn text(names: &[&str], language: Language) -> Option<String> {
    let text = match (names, language) {
        ([], _) => return None,
        ([name], Language::En) => format!("“{name}” Is Using a Terminal"),
        ([name], Language::ZhTw) => format!("「{name}」正在使用終端機"),
        ([name], Language::ZhCn) => format!("“{name}”正在使用终端"),
        ([name], Language::Ja) => format!("「{name}」がターミナルを使用中"),
        (_, Language::En) => format!("{} Phones Are Using Terminals", names.len()),
        (_, Language::ZhTw) => format!("{} 支手機正在使用終端機", names.len()),
        (_, Language::ZhCn) => format!("{} 部手机正在使用终端", names.len()),
        (_, Language::Ja) => format!("{} 台のスマートフォンがターミナルを使用中", names.len()),
    };
    Some(text)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn host(id: &str, phones: serde_json::Value, state: serde_json::Value) -> ChatHost {
        serde_json::from_value(json!({
            "id": id, "instance": "01927e8c-0000-7000-8000-000000000001", "cwd": "/Users/me/app",
            "record": {}, "revision": 1, "appVersion": "0.1.60", "state": state,
            "terminal": null, "bridge": null, "engine": "daemon", "chat": null,
            "phoneTerminals": phones,
        }))
        .unwrap()
    }

    fn live(id: &str, phones: serde_json::Value) -> ChatHost {
        host(id, phones, json!({"kind": "live"}))
    }

    #[test]
    fn names_each_phone_once_across_the_terminals_it_has_open() {
        let zoe = json!({"phone": "p1", "name": "Zoe 的 iPhone"});
        let pixel = json!({"phone": "p2", "name": "Pixel"});
        let mut terminals = PhoneTerminals::new();
        terminals.follow(&live("a", json!([zoe])));
        terminals.follow(&live("b", json!([zoe, pixel])));
        assert_eq!(terminals.names(), ["Zoe 的 iPhone", "Pixel"]);

        terminals.follow(&live("b", json!([])));
        assert_eq!(terminals.names(), ["Zoe 的 iPhone"]);
        terminals.follow(&host(
            "a",
            json!([zoe]),
            json!({"kind": "ended", "endedBy": "exited"}),
        ));
        assert!(
            terminals.names().is_empty(),
            "an ended host has no terminal"
        );

        terminals.take(&[live("c", json!([pixel])), live("d", json!([]))]);
        assert_eq!(terminals.names(), ["Pixel"]);
        terminals.forget("c");
        assert_eq!(terminals, PhoneTerminals::new());
    }

    #[test]
    fn says_who_uses_a_terminal_in_every_language() {
        assert_eq!(text(&[], Language::ZhTw), None);
        assert_eq!(
            text(&["Zoe 的 iPhone"], Language::ZhTw).as_deref(),
            Some("「Zoe 的 iPhone」正在使用終端機")
        );
        assert_eq!(
            text(&["Zoe 的 iPhone"], Language::En).as_deref(),
            Some("“Zoe 的 iPhone” Is Using a Terminal")
        );
        assert_eq!(
            text(&["A", "B"], Language::ZhTw).as_deref(),
            Some("2 支手機正在使用終端機")
        );
        for &language in Language::ALL {
            let one = text(&["A"], language).unwrap();
            let two = text(&["A", "B"], language).unwrap();
            assert_ne!(one, two, "{language}");
            if language != Language::En {
                assert_ne!(one, text(&["A"], Language::En).unwrap(), "{language}");
            }
        }
    }
}
