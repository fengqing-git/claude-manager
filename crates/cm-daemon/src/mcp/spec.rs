//! One MCP server entry as Claude Code writes it, checked and with limits.

use std::collections::BTreeMap;
use std::fmt;

use cm_proto::McpTransport;
use serde_json::Value;
use zeroize::Zeroize;

pub(crate) const MAX_TEXT: usize = 64 * 1024;
pub(crate) const MAX_ARGS: usize = 256;
pub(crate) const MAX_ENV: usize = 256;
pub(crate) const MAX_HEADERS: usize = 64;
const MAX_NAME: usize = 256;

/// A value that may be a secret: an environment variable's or a header's.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Secret(String);

impl Secret {
    pub(crate) fn new(value: String) -> Self {
        Self(value)
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("<secret>")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

pub(crate) type Secrets = BTreeMap<String, Secret>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RemoteKind {
    Http,
    Sse,
}

impl RemoteKind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Sse => "sse",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Spec {
    Stdio {
        command: String,
        args: Vec<String>,
        env: Secrets,
    },
    Remote {
        kind: RemoteKind,
        url: String,
        headers: Secrets,
    },
}

impl Spec {
    /// Reads `{type?, command, args?, env?}` (no type means stdio) or
    /// `{type: "http" | "sse", url, headers?}`. The error says what is wrong, in English.
    pub(crate) fn parse(value: &Value) -> Result<Self, String> {
        let Value::Object(fields) = value else {
            return Err("the entry is not an object".into());
        };
        let kind = match fields.get("type") {
            None if fields.contains_key("command") => "stdio",
            None => return Err("the entry has neither a type nor a command".into()),
            Some(Value::String(kind)) => kind.as_str(),
            Some(_) => return Err("its type is not text".into()),
        };
        match kind {
            "stdio" => Ok(Self::Stdio {
                command: text(fields.get("command"), "command")?
                    .filter(|command| !command.is_empty())
                    .ok_or("it has no command")?,
                args: strings(fields.get("args"))?,
                env: map(fields.get("env"), "env", is_variable_name)?,
            }),
            "http" | "sse" => Ok(Self::Remote {
                kind: if kind == "http" {
                    RemoteKind::Http
                } else {
                    RemoteKind::Sse
                },
                url: text(fields.get("url"), "url")?.ok_or("it has no url")?,
                headers: map(fields.get("headers"), "headers", is_header_name)?,
            }),
            other => Err(format!(
                "its type {:?} is not supported",
                other.chars().take(40).collect::<String>()
            )),
        }
    }

    /// The names of the environment variables or headers, without their values.
    pub(crate) fn secret_names(&self) -> Vec<String> {
        match self {
            Self::Stdio { env, .. } => env.keys().cloned().collect(),
            Self::Remote { headers, .. } => headers.keys().cloned().collect(),
        }
    }

    /// As shown to clients: as written, with the secrets' names only.
    pub(crate) fn view(&self) -> McpTransport {
        match self {
            Self::Stdio { command, args, .. } => McpTransport::Stdio {
                command: command.clone(),
                args: args.clone(),
                env_names: self.secret_names(),
            },
            Self::Remote { kind, url, .. } => {
                let url = url.clone();
                let header_names = self.secret_names();
                match kind {
                    RemoteKind::Http => McpTransport::Http { url, header_names },
                    RemoteKind::Sse => McpTransport::Sse { url, header_names },
                }
            }
        }
    }
}

/// What an entry that could not be read looks like, as far as it can be told.
pub(crate) fn rough_view(value: &Value) -> McpTransport {
    let field = |name: &str| {
        value
            .get(name)
            .and_then(Value::as_str)
            .map(|text| text.chars().take(1024).collect::<String>())
    };
    let names = |name: &str| -> Vec<String> {
        value
            .get(name)
            .and_then(Value::as_object)
            .map(|fields| fields.keys().take(MAX_HEADERS).cloned().collect())
            .unwrap_or_default()
    };
    match (field("url"), field("type").as_deref()) {
        (Some(url), Some("sse")) => McpTransport::Sse {
            url,
            header_names: names("headers"),
        },
        (Some(url), _) => McpTransport::Http {
            url,
            header_names: names("headers"),
        },
        (None, _) => McpTransport::Stdio {
            command: field("command").unwrap_or_default(),
            args: Vec::new(),
            env_names: names("env"),
        },
    }
}

fn text(value: Option<&Value>, what: &str) -> Result<Option<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => check_text(text, what).map(|()| Some(text.clone())),
        Some(_) => Err(format!("its {what} is not text")),
    }
}

pub(crate) fn check_text(text: &str, what: &str) -> Result<(), String> {
    if text.len() > MAX_TEXT {
        Err(format!("its {what} is too long"))
    } else if text.contains('\0') {
        Err(format!("its {what} contains a NUL character"))
    } else {
        Ok(())
    }
}

fn strings(value: Option<&Value>) -> Result<Vec<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) if items.len() <= MAX_ARGS => items
            .iter()
            .map(|item| text(Some(item), "args")?.ok_or_else(|| "its args are not text".into()))
            .collect(),
        Some(Value::Array(_)) => Err("it has too many args".into()),
        Some(_) => Err("its args are not a list".into()),
    }
}

fn map(
    value: Option<&Value>,
    what: &str,
    is_valid_name: fn(&str) -> bool,
) -> Result<Secrets, String> {
    let fields = match value {
        None | Some(Value::Null) => return Ok(Secrets::new()),
        Some(Value::Object(fields)) => fields,
        Some(_) => return Err(format!("its {what} is not an object")),
    };
    let limit = if what == "env" { MAX_ENV } else { MAX_HEADERS };
    if fields.len() > limit {
        return Err(format!("it has too many {what}"));
    }
    fields
        .iter()
        .map(|(name, value)| {
            if !is_valid_name(name) {
                return Err(format!("its {what} has an invalid name"));
            }
            let value =
                text(Some(value), what)?.ok_or_else(|| format!("its {what} are not text"))?;
            if what == "headers" && value.contains(['\r', '\n']) {
                return Err("a header value has a line break".into());
            }
            Ok((name.clone(), Secret::new(value)))
        })
        .collect()
}

pub(crate) fn is_variable_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_NAME && !name.contains(['=', '\0'])
}

pub(crate) fn is_header_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn secrets(pairs: &[(&str, &str)]) -> Secrets {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), Secret::new((*value).to_owned())))
            .collect()
    }

    #[test]
    fn reads_every_form_claude_code_writes() {
        assert_eq!(
            Spec::parse(&json!({"command": "npx", "args": ["-y", "x"], "env": {"A": "1"}})),
            Ok(Spec::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "x".into()],
                env: secrets(&[("A", "1")]),
            })
        );
        assert_eq!(
            Spec::parse(&json!({"type": "stdio", "command": "/bin/server"})),
            Ok(Spec::Stdio {
                command: "/bin/server".into(),
                args: Vec::new(),
                env: Secrets::new(),
            })
        );
        assert_eq!(
            Spec::parse(&json!({"type": "http", "url": "http://localhost:1/mcp",
                "headers": {"Authorization": "Bearer x"}})),
            Ok(Spec::Remote {
                kind: RemoteKind::Http,
                url: "http://localhost:1/mcp".into(),
                headers: secrets(&[("Authorization", "Bearer x")]),
            })
        );
        assert_eq!(
            Spec::parse(&json!({"type": "sse", "url": "https://x.example/sse"})).map(
                |spec| matches!(
                    spec,
                    Spec::Remote {
                        kind: RemoteKind::Sse,
                        ..
                    }
                )
            ),
            Ok(true)
        );
    }

    #[test]
    fn says_what_is_wrong_with_other_entries() {
        let cases = [
            (json!("npx"), "not an object"),
            (json!({}), "neither a type nor a command"),
            (json!({"type": 1}), "type is not text"),
            (
                json!({"type": "ws", "url": "ws://x"}),
                "\"ws\" is not supported",
            ),
            (json!({"type": "sdk"}), "\"sdk\" is not supported"),
            (json!({"type": "stdio"}), "no command"),
            (json!({"command": ""}), "no command"),
            (json!({"command": "x", "args": "y"}), "not a list"),
            (json!({"command": "x", "args": [1]}), "not text"),
            (json!({"command": "x", "env": {"A=B": "1"}}), "invalid name"),
            (json!({"command": "x", "env": {"A": 1}}), "not text"),
            (json!({"command": "x\u{0}"}), "NUL"),
            (json!({"type": "http"}), "no url"),
            (
                json!({"type": "http", "url": "http://x", "headers": {"A B": "1"}}),
                "invalid name",
            ),
            (
                json!({"type": "http", "url": "http://x", "headers": {"A": "1\r\nB: 2"}}),
                "line break",
            ),
        ];
        for (value, expected) in cases {
            let error = Spec::parse(&value).unwrap_err();
            assert!(error.contains(expected), "{value}: {error}");
        }
        let many: Vec<String> = (0..=MAX_ARGS).map(|n| n.to_string()).collect();
        assert!(Spec::parse(&json!({"command": "x", "args": many})).is_err());
    }

    #[test]
    fn secret_values_never_show_in_debug_output() {
        let spec = Spec::parse(&json!({"command": "x", "env": {"TOKEN": "hunter2"}})).unwrap();
        assert!(!format!("{spec:?}").contains("hunter2"));
        assert_eq!(spec.secret_names(), ["TOKEN"]);
    }
}
