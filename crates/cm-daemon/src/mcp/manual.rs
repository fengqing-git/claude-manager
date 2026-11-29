//! MCP servers added in Claude Manager: checked, stored without the values of their secrets,
//! which go to the keychain, and read back as entries like the ones Claude Code has.

use std::collections::BTreeMap;

use cm_proto::{NewMcpServer, NewMcpTransport};
use cm_store::McpServerRecord;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use url::Url;
use zeroize::{Zeroize, Zeroizing};

use super::discovery::{Discovered, Scope};
use super::spec::{
    self, MAX_ARGS, MAX_ENV, MAX_HEADERS, RemoteKind, Secret, Secrets, Spec, check_text,
};

const MAX_NAME: usize = 64;
/// Every value of one server's secrets together.
const MAX_SECRETS: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Stored {
    Stdio {
        command: String,
        args: Vec<String>,
        env: Vec<String>,
    },
    Http {
        url: String,
        headers: Vec<String>,
    },
    Sse {
        url: String,
        headers: Vec<String>,
    },
}

/// The values kept in the keychain.
#[derive(Default, Serialize, Deserialize)]
pub(crate) struct StoredSecrets {
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
}

impl Drop for StoredSecrets {
    fn drop(&mut self) {
        for value in self.env.values_mut().chain(self.headers.values_mut()) {
            value.zeroize();
        }
    }
}

impl StoredSecrets {
    pub(crate) fn to_bytes(&self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(serde_json::to_vec(self).expect("secrets always serialize"))
    }

    pub(crate) fn from_bytes(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice(bytes).ok()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.env.is_empty() && self.headers.is_empty()
    }
}

pub(crate) fn server_id(name: &str) -> String {
    format!("manual:{name}")
}

/// Checks `server` and splits it into what the database keeps and what the keychain keeps.
pub(crate) fn prepare(server: NewMcpServer) -> Result<(McpServerRecord, StoredSecrets), String> {
    let NewMcpServer { name, transport } = server;
    let is_valid_name = (1..=MAX_NAME).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
    if !is_valid_name {
        return Err("the name may only have letters, digits, - and _ (at most 64)".into());
    }
    let mut secrets = StoredSecrets::default();
    let stored = match transport {
        NewMcpTransport::Stdio { command, args, env } => {
            if command.trim().is_empty() {
                return Err("the command is empty".into());
            }
            check_text(&command, "command")?;
            if args.len() > MAX_ARGS {
                return Err("there are too many arguments".into());
            }
            for argument in &args {
                check_text(argument, "arguments")?;
            }
            if env.len() > MAX_ENV {
                return Err("there are too many environment variables".into());
            }
            for (key, value) in &env {
                if !spec::is_variable_name(key) {
                    return Err(format!("{key:?} is not a valid environment variable name"));
                }
                check_text(value, "environment")?;
            }
            secrets.env = env;
            Stored::Stdio {
                command,
                args,
                env: secrets.env.keys().cloned().collect(),
            }
        }
        NewMcpTransport::Http { url, headers } => {
            secrets.headers = check_remote(&url, headers)?;
            let headers = secrets.headers.keys().cloned().collect();
            Stored::Http { url, headers }
        }
        NewMcpTransport::Sse { url, headers } => {
            secrets.headers = check_remote(&url, headers)?;
            let headers = secrets.headers.keys().cloned().collect();
            Stored::Sse { url, headers }
        }
    };
    if secrets.to_bytes().len() > MAX_SECRETS {
        return Err("the environment variables or headers are too long".into());
    }
    let record = McpServerRecord {
        id: uuid::Uuid::new_v4().to_string(),
        name,
        transport: serde_json::to_string(&stored).expect("transports always serialize"),
        has_secrets: !secrets.is_empty(),
        created_at: Timestamp::now(),
    };
    Ok((record, secrets))
}

fn check_remote(
    url: &str,
    headers: BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    check_url(url)?;
    if headers.len() > MAX_HEADERS {
        return Err("there are too many headers".into());
    }
    for (key, value) in &headers {
        if !spec::is_header_name(key) {
            return Err(format!("{key:?} is not a valid header name"));
        }
        check_text(value, "headers")?;
        if value.contains(['\r', '\n']) {
            return Err("a header value has a line break".into());
        }
    }
    Ok(headers)
}

fn check_url(url: &str) -> Result<(), String> {
    check_text(url, "url")?;
    let parsed = Url::parse(url).map_err(|_| "the URL is not valid".to_owned())?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host().is_none() {
        return Err("the URL must start with http:// or https:// and name a host".into());
    }
    Ok(())
}

/// The server as an entry like Claude Code's, with `secrets` filled in when given.
pub(crate) fn entry(record: &McpServerRecord, secrets: Option<&StoredSecrets>) -> Discovered {
    let id = server_id(&record.name);
    let fill = |names: &[String], values: Option<&BTreeMap<String, String>>| -> Secrets {
        names
            .iter()
            .map(|name| {
                let value = values
                    .and_then(|values| values.get(name))
                    .cloned()
                    .unwrap_or_default();
                (name.clone(), Secret::new(value))
            })
            .collect()
    };
    let spec = match serde_json::from_str::<Stored>(&record.transport) {
        Ok(Stored::Stdio { command, args, env }) => Ok(Spec::Stdio {
            command,
            args,
            env: fill(&env, secrets.map(|secrets| &secrets.env)),
        }),
        Ok(Stored::Http { url, headers }) => Ok(Spec::Remote {
            kind: RemoteKind::Http,
            url,
            headers: fill(&headers, secrets.map(|secrets| &secrets.headers)),
        }),
        Ok(Stored::Sse { url, headers }) => Ok(Spec::Remote {
            kind: RemoteKind::Sse,
            url,
            headers: fill(&headers, secrets.map(|secrets| &secrets.headers)),
        }),
        Err(_) => Err("its stored settings cannot be read".to_owned()),
    };
    let view = spec.as_ref().map_or(
        cm_proto::McpTransport::Stdio {
            command: String::new(),
            args: Vec::new(),
            env_names: Vec::new(),
        },
        Spec::view,
    );
    Discovered {
        id,
        name: record.name.clone(),
        scope: Scope::Manual,
        spec,
        view,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stdio(name: &str, env: &[(&str, &str)]) -> NewMcpServer {
        NewMcpServer {
            name: name.into(),
            transport: NewMcpTransport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "unity-mcp".into()],
                env: env
                    .iter()
                    .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                    .collect(),
            },
        }
    }

    #[test]
    fn keeps_secret_values_out_of_the_database() {
        let (record, secrets) = prepare(stdio("unity", &[("TOKEN", "hunter2")])).unwrap();
        assert_eq!(record.name, "unity");
        assert!(record.has_secrets);
        assert!(
            !record.transport.contains("hunter2"),
            "{}",
            record.transport
        );
        assert!(record.transport.contains("TOKEN"));
        let restored = StoredSecrets::from_bytes(&secrets.to_bytes()).unwrap();
        let entry = entry(&record, Some(&restored));
        assert_eq!(entry.id, "manual:unity");
        let Ok(Spec::Stdio { env, args, .. }) = &entry.spec else {
            panic!("expected a stdio server");
        };
        assert_eq!(env["TOKEN"].expose(), "hunter2");
        assert_eq!(args, &["-y", "unity-mcp"]);
        let Ok(Spec::Stdio { env, .. }) = entry_without_secrets(&record) else {
            panic!("expected a stdio server");
        };
        assert_eq!(env["TOKEN"].expose(), "");
    }

    fn entry_without_secrets(record: &McpServerRecord) -> Result<Spec, String> {
        entry(record, None).spec
    }

    #[test]
    fn remote_servers_keep_their_kind() {
        let server = NewMcpServer {
            name: "figma".into(),
            transport: NewMcpTransport::Sse {
                url: "http://127.0.0.1:3845/sse".into(),
                headers: BTreeMap::from([("X-Key".to_owned(), "v".to_owned())]),
            },
        };
        let (record, secrets) = prepare(server).unwrap();
        let entry = entry(&record, Some(&secrets));
        assert!(matches!(
            entry.view,
            cm_proto::McpTransport::Sse { ref header_names, .. } if header_names == &["X-Key"]
        ));
    }

    #[test]
    fn refuses_what_could_not_be_used_safely() {
        let remote = |url: &str, header: (&str, &str)| NewMcpServer {
            name: "x".into(),
            transport: NewMcpTransport::Http {
                url: url.into(),
                headers: BTreeMap::from([(header.0.to_owned(), header.1.to_owned())]),
            },
        };
        for server in [
            stdio("", &[]),
            stdio("has space", &[]),
            stdio("a.b", &[]),
            stdio(&"x".repeat(65), &[]),
            stdio("ok", &[("A=B", "1")]),
            stdio("ok", &[("A", "nul\0")]),
            remote("ftp://host/x", ("A", "1")),
            remote("not a url", ("A", "1")),
            remote("http://host/x", ("Bad Header", "1")),
            remote("http://host/x", ("A", "1\r\nInjected: 2")),
            NewMcpServer {
                name: "x".into(),
                transport: NewMcpTransport::Stdio {
                    command: " ".into(),
                    args: Vec::new(),
                    env: BTreeMap::new(),
                },
            },
        ] {
            assert!(prepare(server.clone()).is_err(), "{server:?}");
        }
    }
}
