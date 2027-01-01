//! What the person allowed for the rest of the conversation. `agy` knows only a yes to one call,
//! so this app keeps it and says yes to the next by itself. It ends with the engine.

use serde_json::Value;

use super::call::Call;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Grant {
    /// This very command, to the letter. One that leaves `agy`'s own sandbox is asked about each
    /// time.
    Command(String),
    /// Changing, or reading, the files below this folder.
    Files { tool: &'static str, folder: String },
    /// Any use of the tool, by the name `agy` has for it.
    Tool(String),
}

const EDIT: &str = "edit";
const READ: &str = "read";

impl Grant {
    /// What a yes to `call` would hold for from then on; `tool` is its full name and `cwd` where
    /// the conversation works.
    pub(crate) fn of(call: &Call, tool: &str, cwd: &str) -> Option<Self> {
        let files = |tool| {
            let path = whole_path(call.arg("Path"))?;
            let folder = if is_below(path, cwd) {
                cwd
            } else {
                path.rsplit_once('/')?.0
            };
            // All there is on the disk is no folder to allow.
            (!folder.is_empty()).then(|| Self::Files {
                tool,
                folder: folder.to_owned(),
            })
        };
        match call.name.as_str() {
            "run_command" if call.leaves_sandbox() => None,
            "run_command" => {
                let command = call.args.get("CommandLine").and_then(Value::as_str)?;
                (!command.trim().is_empty()).then(|| Self::Command(command.to_owned()))
            }
            "write_file" | "edit_file" => files(EDIT),
            "read_file" => files(READ),
            "" => None,
            _ => Some(Self::Tool(tool.to_owned())),
        }
    }

    pub(crate) fn is_edits(&self) -> bool {
        matches!(self, Self::Files { tool, .. } if *tool == EDIT)
    }

    fn covers(&self, call: &Call, tool: &str) -> bool {
        match (self, call.name.as_str()) {
            (Self::Command(command), "run_command") => {
                !call.leaves_sandbox()
                    && call.args.get("CommandLine").and_then(Value::as_str) == Some(command)
            }
            (Self::Files { tool, folder }, "write_file" | "edit_file") => {
                *tool == EDIT && whole_path(call.arg("Path")).is_some_and(|at| is_below(at, folder))
            }
            (Self::Files { tool, folder }, "read_file") => {
                *tool == READ && whole_path(call.arg("Path")).is_some_and(|at| is_below(at, folder))
            }
            (Self::Tool(allowed), _) => allowed == tool,
            _ => false,
        }
    }
}

/// A path that says where it leads: from the root on, and never back up.
fn whole_path(path: &str) -> Option<&str> {
    let is_whole = path.starts_with('/') && !path.split('/').any(|part| part == "..");
    is_whole.then_some(path)
}

fn is_below(path: &str, folder: &str) -> bool {
    let folder = folder.trim_end_matches('/');
    let rest = path.strip_prefix(folder);
    !folder.is_empty() && rest.is_some_and(|rest| rest.starts_with('/'))
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Allowed(Vec<Grant>);

impl Allowed {
    pub(crate) fn add(&mut self, grant: Grant) {
        if !self.0.contains(&grant) {
            self.0.push(grant);
        }
    }

    pub(crate) fn has(&self, call: &Call, tool: &str) -> bool {
        self.0.iter().any(|grant| grant.covers(call, tool))
    }
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::Timestamp;
    use serde_json::json;

    use super::*;

    const CWD: &str = "/home/lab/work";

    fn call(name: &str, args: &Value) -> Call {
        let told = json!({ "toolCallId": "1", "name": name, "rawInput": args });
        Call::new(&told, Timestamp::UNIX_EPOCH).expect("a call")
    }

    fn allowed(call: &Call, tool: &str) -> Allowed {
        let mut allowed = Allowed::default();
        allowed.add(Grant::of(call, tool, CWD).expect("something to allow"));
        allowed
    }

    #[test]
    fn a_command_is_allowed_to_the_letter() {
        let run = |line: &str| call("run_command", &json!({ "CommandLine": line }));
        let allowed = allowed(&run("npm test"), "Bash");
        assert!(allowed.has(&run("npm test"), "Bash"));
        for other in ["npm test; rm -rf .", "npm  test", "npm", ""] {
            assert!(!allowed.has(&run(other), "Bash"), "{other}");
        }
    }

    #[test]
    fn a_command_that_leaves_the_sandbox_is_asked_about_each_time() {
        let run = |leaves: Value| {
            let args = json!({ "CommandLine": "npm test", "BypassSandbox": leaves });
            call("run_command", &args)
        };
        let inside = allowed(&run(json!(false)), "Bash");
        for leaves in [json!(true), json!("true"), json!("false"), json!(1)] {
            let outside = run(leaves);
            assert_eq!(Grant::of(&outside, "Bash", CWD), None, "{outside:?}");
            assert!(!inside.has(&outside, "Bash"), "{outside:?}");
        }
        for stays in [json!(false), Value::Null] {
            assert!(inside.has(&run(stays), "Bash"));
        }
    }

    #[test]
    fn a_file_is_allowed_with_its_folder_and_no_further() {
        let file = |name: &str, path: &str| call(name, &json!({ "Path": path }));
        let work = allowed(&file("edit_file", "/home/lab/work/src/a.rs"), "Edit");
        assert!(work.has(&file("write_file", "/home/lab/work/b.txt"), "Write"));
        for other in [
            "/home/lab/work2/b.txt",
            "/home/lab/.bashrc",
            "/home/lab/work/../.bashrc",
            "b.txt",
        ] {
            assert!(!work.has(&file("write_file", other), "Write"), "{other}");
        }
        assert!(!work.has(&file("read_file", "/home/lab/work/b.txt"), "Read"));
        let outside = allowed(&file("read_file", "/etc/ssl/a.pem"), "Read");
        assert!(outside.has(&file("read_file", "/etc/ssl/b.pem"), "Read"));
        assert!(!outside.has(&file("read_file", "/etc/hostname"), "Read"));
        assert_eq!(
            Grant::of(&file("read_file", "/hostname"), "Read", CWD),
            None
        );
    }

    #[test]
    fn another_tool_is_allowed_by_its_name() {
        let echo = |tool: &str| {
            let args = json!({ "ServerName": "cm", "ToolName": tool });
            (call("call_mcp_tool", &args), format!("mcp__cm__{tool}"))
        };
        let (call, name) = echo("echo");
        let allowed = allowed(&call, &name);
        assert!(allowed.has(&call, &name));
        let (other, name) = echo("delete");
        assert!(!allowed.has(&other, &name));
    }
}
