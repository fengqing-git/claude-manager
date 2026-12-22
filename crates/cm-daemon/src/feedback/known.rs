//! What this computer knows to be secret and masks wherever it shows up: the hidden proxies'
//! addresses, credentials and node settings, the home folder, and the folders and disks a person
//! chose for accounts' Linux. The signed-in person's own email stays, so support can answer them.

use std::path::Path;

use cm_model::redact::Known;
use secrecy::ExposeSecret;
use serde_json::Value;

use crate::daemon::Daemon;
use crate::hidden_proxy::{self, HiddenProxy};

/// Strings of a node's settings that are worth masking: addresses, ids and keys, not the
/// short words every node shares (`tcp`, `tls`, `chrome`).
const MIN_NODE_VALUE: usize = 6;
/// Who a node is used as: masked whatever it looks like.
const ACCOUNT_FIELDS: &[&str] = &["user", "pass", "password", "auth"];
const SEPARATORS: [char; 2] = ['/', '\\'];

pub(super) async fn gather(daemon: &Daemon) -> Known {
    let own_email = daemon.auth.status().user.map(|user| user.email);
    let mut homes = vec![
        daemon.shortcuts.home().display().to_string(),
        daemon.mcp.home().display().to_string(),
    ];
    if let Ok(home) = cm_platform::user_home_dir() {
        homes.push(home.display().to_string());
    }
    let chosen = chosen_folders(&disk_places(daemon).await, &homes);
    homes.extend(chosen);
    Known {
        own_email,
        homes,
        hidden: hidden_values(daemon).await,
    }
}

/// The folders outside the data folder that accounts' disks are in, or were when an account whose
/// disk is still there was deleted.
async fn disk_places(daemon: &Daemon) -> Vec<String> {
    let mut places: Vec<String> = daemon
        .disk_locations
        .roots()
        .iter()
        .map(|root| root.display().to_string())
        .collect();
    match daemon.store.call(|store| store.disk_leftovers()).await {
        Ok(leftovers) => places.extend(leftovers.into_iter().map(|leftover| leftover.path)),
        Err(error) => {
            tracing::warn!(code = %error.code, "could not list what deleted accounts left for a report");
        }
    }
    places
}

/// What a person chose for `places`, to be masked as a home folder is: the folder each was made
/// in, and the disk that is on. The last name of a place is the app's own and stays, and so does
/// what is below a home folder.
fn chosen_folders(places: &[String], homes: &[String]) -> Vec<String> {
    places
        .iter()
        .flat_map(|place| [parent(place), mac_volume(place)])
        .flatten()
        .filter(|folder| !is_on_every_computer(folder))
        .filter(|folder| !homes.iter().any(|home| Path::new(folder).starts_with(home)))
        // JSON writes a quote in a name with a backslash.
        .flat_map(|folder| [folder.to_owned(), folder.replace('"', "\\\"")])
        .collect()
}

/// Such as `/Volumes` or `D:\`.
fn is_on_every_computer(folder: &str) -> bool {
    let names = folder.split(SEPARATORS).filter(|name| !name.is_empty());
    names.count() < 2
}

fn parent(place: &str) -> Option<&str> {
    place.rfind(SEPARATORS).map(|end| &place[..end])
}

/// `/Volumes/<name>`, for a place on such a disk.
fn mac_volume(place: &str) -> Option<&str> {
    let name = place.strip_prefix("/Volumes/")?.split('/').next()?;
    Some(&place[.."/Volumes/".len() + name.len()])
}

async fn hidden_values(daemon: &Daemon) -> Vec<String> {
    let ids = match daemon.store.call(|store| store.hidden_proxies()).await {
        Ok(ids) => ids,
        Err(error) => {
            tracing::warn!(code = %error.code, "could not list hidden proxies for a report");
            return Vec::new();
        }
    };
    let mut values = Vec::new();
    for id in ids {
        match hidden_proxy::load(&daemon.secrets, id).await {
            Ok(proxy) => values.extend(values_of(&proxy)),
            Err(error) => {
                tracing::debug!(code = %error.code, "a hidden proxy could not be read for a report");
            }
        }
    }
    values
}

fn values_of(proxy: &HiddenProxy) -> Vec<String> {
    let mut values = vec![proxy.host.to_string()];
    if let Some(credentials) = &proxy.credentials {
        values.push(credentials.username.clone());
        values.push(credentials.password.expose_secret().to_owned());
    }
    if let Some(core) = &proxy.core {
        strings(&core.value(), &mut values);
    }
    values
}

fn strings(value: &Value, into: &mut Vec<String>) {
    match value {
        Value::String(text) => {
            let is_specific = text.chars().count() >= MIN_NODE_VALUE
                && text
                    .chars()
                    .any(|c| c.is_ascii_digit() || matches!(c, '.' | ':' | '/' | '='));
            if is_specific || text.chars().count() >= 16 {
                into.push(text.clone());
            }
        }
        Value::Array(items) => items.iter().for_each(|item| strings(item, into)),
        Value::Object(fields) => {
            for (name, field) in fields {
                match field {
                    Value::String(text) if ACCOUNT_FIELDS.contains(&name.as_str()) => {
                        into.push(text.clone());
                    }
                    _ => strings(field, into),
                }
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use cm_model::redact::{Counts, Scrubber};
    use serde_json::json;

    use super::*;

    /// `line` in a report from a computer with `places` for disks, whose home is `/Users/me`.
    fn cleaned(places: &[&str], line: &str) -> String {
        let places: Vec<String> = places.iter().map(|place| (*place).to_owned()).collect();
        let mut homes = vec!["/Users/me".to_owned()];
        let chosen = chosen_folders(&places, &homes);
        homes.extend(chosen);
        let known = Known {
            homes,
            ..Known::default()
        };
        Scrubber::new(&known, 2000).line(line, &mut Counts::default())
    }

    #[test]
    fn the_folder_and_the_disk_a_person_chose_are_masked() {
        let places = [
            "/Volumes/Jane's Disk/Claude Manager Linux",
            "/Volumes/Work/Jane/Linux/Claude Manager Linux",
            r"D:\Jane\Claude Manager Linux",
            r"E:\Claude Manager Linux",
            "/Users/me/Documents/Claude Manager Linux",
        ];
        for (line, expected) in [
            (
                "opening /Volumes/Jane's Disk/Claude Manager Linux/one/disk.img: gone",
                "opening ~/Claude Manager Linux/one/disk.img: gone",
            ),
            (
                "at /Volumes/Work/Jane/Linux/Claude Manager Linux, on /Volumes/Work",
                "at ~/Claude Manager Linux, on ~",
            ),
            (
                r"at D:\Jane\Claude Manager Linux\one",
                r"at ~\Claude Manager Linux\one",
            ),
            (
                r#"{"path": "D:\\Jane\\Claude Manager Linux"}"#,
                r#"{"path": "~\\Claude Manager Linux"}"#,
            ),
            // Nothing in it is a person's choice, or nothing more than in any other path.
            (
                r"at E:\Claude Manager Linux\one",
                r"at E:\Claude Manager Linux\one",
            ),
            (
                "at /Users/me/Documents/Claude Manager Linux",
                "at ~/Documents/Claude Manager Linux",
            ),
            (
                r"/Volumes/Other/x, /Volumes, D:\x and E:\x",
                r"/Volumes/Other/x, /Volumes, D:\x and E:\x",
            ),
        ] {
            assert_eq!(cleaned(&places, line), expected);
        }
    }

    #[test]
    fn a_disk_with_a_quote_in_its_name_is_masked_in_json_too() {
        let place = r#"/Volumes/The "Big" One/Claude Manager Linux"#;
        let line = json!({ "path": place }).to_string();
        assert_eq!(
            cleaned(&[place], &line),
            r#"{"path":"~/Claude Manager Linux"}"#
        );
    }

    #[test]
    fn node_settings_give_their_specific_strings() {
        let mut values = Vec::new();
        strings(
            &json!({
                "protocol": "vless",
                "settings": {"vnext": [{"address": "node.corp.test", "port": 443,
                    "users": [{"id": "5f8c2a1e-0000-4000-8000-1234567890ab", "flow": "xtls-rprx-vision"}]}]},
                "streamSettings": {"network": "tcp", "security": "reality",
                    "realitySettings": {"publicKey": "Zx9fK2mQ8sL4", "shortId": "6ba85179", "fingerprint": "chrome"}}
            }),
            &mut values,
        );
        values.sort();
        assert_eq!(
            values,
            [
                "5f8c2a1e-0000-4000-8000-1234567890ab",
                "6ba85179",
                "Zx9fK2mQ8sL4",
                "node.corp.test",
                "xtls-rprx-vision",
            ]
        );
    }

    #[test]
    fn a_socks5_servers_account_is_masked_behind_a_front_node_too() {
        let mut values = Vec::new();
        strings(
            &json!({"outbounds": [
                {"protocol": "socks", "settings": {"address": "exit.corp.test", "port": 1080,
                    "user": "exit-user", "pass": "word"},
                    "streamSettings": {"sockopt": {"dialerProxy": "proxy-1"}}},
                {"protocol": "shadowsocks", "settings": {"address": "front.corp.test",
                    "port": 8388, "method": "aes-128-gcm", "password": "front"}}
            ]}),
            &mut values,
        );
        for secret in [
            "exit.corp.test",
            "exit-user",
            "word",
            "front.corp.test",
            "front",
        ] {
            assert!(values.iter().any(|value| value == secret), "{secret}");
        }
    }
}
