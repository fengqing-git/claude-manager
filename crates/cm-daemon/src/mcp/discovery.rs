//! The MCP servers Claude Code on this computer is configured with: user scope (top-level
//! `mcpServers` of `~/.claude.json`), local scope (`projects.<folder>.mcpServers` there) and
//! project scope (`<folder>/.mcp.json` for the folders listed there). Files are read again
//! only when their size or modification time changes.

use std::collections::HashMap;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Deserialize;
use serde_json::{Map, Value};

use cm_proto::McpTransport;

use super::catalog::same_folder;
use super::spec::{Spec, rough_view};
use crate::errors::Chain;

/// `~/.claude.json` also holds Claude Code's caches and history.
const MAX_CLAUDE_JSON: u64 = 64 * 1024 * 1024;
const MAX_MCP_JSON: u64 = 1024 * 1024;
const MAX_SERVERS_PER_LIST: usize = 256;
const WRITABLE: &str = "its .mcp.json is in a folder an account's sandbox can change; add it in \
                        Claude Manager or to Claude Code's local or user scope instead";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Scope {
    User,
    /// Claude Code's local scope: for sessions whose project folder is this one.
    Local(PathBuf),
    /// A `.mcp.json`: for sessions working in this folder or below.
    Project(PathBuf),
    Manual,
    /// Claude Manager's own `host` server; off for an account until turned on.
    BuiltIn,
}

#[derive(Debug, Clone)]
pub(crate) struct Discovered {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) scope: Scope,
    /// The problem, in English, when it cannot be offered as configured.
    pub(crate) spec: Result<Spec, String>,
    pub(crate) view: McpTransport,
}

impl Discovered {
    /// An entry read from a file; `refused` overrides whatever the entry says.
    fn read(id: String, name: &str, scope: Scope, value: &Value, refused: Option<&str>) -> Self {
        let parsed = Spec::parse(value);
        let view = parsed
            .as_ref()
            .map_or_else(|_| rough_view(value), Spec::view);
        Self {
            id,
            name: name.to_owned(),
            scope,
            spec: match refused {
                Some(reason) => Err(reason.to_owned()),
                None => parsed,
            },
            view,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct ClaudeJson {
    #[serde(default, rename = "mcpServers")]
    mcp_servers: Option<Map<String, Value>>,
    #[serde(default)]
    projects: Option<HashMap<String, ProjectEntry>>,
}

#[derive(Debug, Default, Deserialize)]
struct ProjectEntry {
    #[serde(default, rename = "mcpServers")]
    mcp_servers: Option<Map<String, Value>>,
}

#[derive(Debug, Default, Deserialize)]
struct McpJson {
    #[serde(default, rename = "mcpServers")]
    mcp_servers: Option<Map<String, Value>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    length: u64,
    modified: Option<SystemTime>,
}

#[derive(Debug, Default)]
struct Cached<T> {
    stamp: Option<Stamp>,
    value: T,
}

/// What the files said last time, by file.
#[derive(Debug, Default)]
pub(crate) struct Discovery {
    claude: Cached<Vec<Discovered>>,
    projects: Vec<PathBuf>,
    mcp_json: HashMap<PathBuf, Cached<Vec<(String, Value)>>>,
}

impl Discovery {
    /// Every server configured in Claude Code. `.mcp.json` files are read only in folders
    /// `is_relevant` accepts (folders some account can work in), and refused when
    /// `is_writable` says a VM can change the file. Blocking.
    pub(crate) fn read(
        &mut self,
        claude_json: &Path,
        shared: &[PathBuf],
        is_relevant: impl Fn(&Path) -> bool,
        is_writable: impl Fn(&Path) -> bool,
    ) -> Vec<Discovered> {
        self.refresh_claude_json(claude_json);
        let mut found = self.claude.value.clone();
        if unsafe_source(claude_json, &is_writable) {
            for entry in &mut found {
                entry.spec = Err(
                    "its Claude Code configuration can be changed by an account's sandbox".into(),
                );
            }
        }
        let mut projects: Vec<PathBuf> = shared
            .iter()
            .flat_map(|folder| [folder.clone(), super::project_folder(folder)])
            .collect();
        // Claude Code names a folder shared from Windows without the `\\?\` it was shared with.
        let named: Vec<PathBuf> = self
            .projects
            .iter()
            .filter(|project| is_relevant(project))
            .filter(|project| !projects.iter().any(|known| same_folder(known, project)))
            .cloned()
            .collect();
        projects.extend(named);
        projects.sort_unstable();
        projects.dedup();
        self.mcp_json.retain(|folder, _| projects.contains(folder));
        for project in projects {
            let file = project.join(".mcp.json");
            let cached = self.mcp_json.entry(project.clone()).or_default();
            if let Some(entries) = refresh(&file, cached, MAX_MCP_JSON, parse_mcp_json) {
                cached.value = entries;
            }
            if cached.value.is_empty() {
                continue;
            }
            let writable = unsafe_source(&file, &is_writable);
            let refused = writable.then_some(WRITABLE);
            for (name, value) in &cached.value {
                found.push(Discovered::read(
                    format!("project:{}:{name}", project.display()),
                    name,
                    Scope::Project(project.clone()),
                    value,
                    refused,
                ));
            }
        }
        found
    }

    fn refresh_claude_json(&mut self, path: &Path) {
        let mut projects = Vec::new();
        let parse = |bytes: &[u8]| -> Result<Vec<Discovered>, serde_json::Error> {
            let parsed: ClaudeJson = serde_json::from_slice(bytes)?;
            let mut found = Vec::new();
            for (name, value) in limited(parsed.mcp_servers.as_ref()) {
                found.push(Discovered::read(
                    format!("user:{name}"),
                    name,
                    Scope::User,
                    value,
                    None,
                ));
            }
            let mut folders: Vec<(PathBuf, ProjectEntry)> = parsed
                .projects
                .unwrap_or_default()
                .into_iter()
                .filter_map(|(key, entry)| folder(&key).map(|folder| (folder, entry)))
                .collect();
            folders.sort_by(|first, second| first.0.cmp(&second.0));
            for (folder, entry) in &folders {
                for (name, value) in limited(entry.mcp_servers.as_ref()) {
                    found.push(Discovered::read(
                        format!("local:{}:{name}", folder.display()),
                        name,
                        Scope::Local(folder.clone()),
                        value,
                        None,
                    ));
                }
            }
            projects = folders.into_iter().map(|(folder, _)| folder).collect();
            Ok(found)
        };
        if let Some(found) = refresh(path, &mut self.claude, MAX_CLAUDE_JSON, parse) {
            self.claude.value = found;
            self.projects = projects;
        }
    }
}

fn unsafe_source(path: &Path, is_writable: &impl Fn(&Path) -> bool) -> bool {
    if is_writable(path) {
        return true;
    }
    for ancestor in path.ancestors() {
        match std::fs::canonicalize(ancestor) {
            Ok(real) if is_writable(&cm_platform::without_verbatim_prefix(&real)) => return true,
            Err(_) if ancestor == path => return true,
            _ => {}
        }
    }
    false
}

fn parse_mcp_json(bytes: &[u8]) -> Result<Vec<(String, Value)>, serde_json::Error> {
    let parsed: McpJson = serde_json::from_slice(bytes)?;
    Ok(limited(parsed.mcp_servers.as_ref())
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect())
}

fn limited(servers: Option<&Map<String, Value>>) -> impl Iterator<Item = (&String, &Value)> {
    servers.into_iter().flatten().take(MAX_SERVERS_PER_LIST)
}

/// A project key as a folder on this computer; Claude Code on Windows may write `/`.
fn folder(key: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    let key = key.replace('/', "\\");
    let path = PathBuf::from(key);
    path.is_absolute().then_some(path)
}

/// Reads `path` again when it changed since `cached` was filled. Returns the new value, or
/// `None` when nothing changed. A file that is missing, too large or unreadable counts as
/// empty.
fn refresh<T: Default>(
    path: &Path,
    cached: &mut Cached<T>,
    limit: u64,
    parse: impl FnOnce(&[u8]) -> Result<T, serde_json::Error>,
) -> Option<T> {
    let stamp = std::fs::metadata(path)
        .ok()
        .filter(std::fs::Metadata::is_file)
        .map(|metadata| Stamp {
            length: metadata.len(),
            modified: metadata.modified().ok(),
        });
    if stamp.is_some() && stamp == cached.stamp {
        return None;
    }
    cached.stamp = stamp;
    let Some(stamp) = stamp else {
        return Some(T::default());
    };
    if stamp.length > limit {
        tracing::warn!(path = %path.display(), "ignoring an MCP configuration file that is too large");
        return Some(T::default());
    }
    let bytes = match read_regular_config(path, limit) {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::warn!(path = %path.display(), error = %Chain(&error), "cannot read an MCP configuration file");
            return Some(T::default());
        }
    };
    match parse(&bytes) {
        Ok(value) => Some(value),
        Err(error) => {
            tracing::warn!(path = %path.display(), line = error.line(), column = error.column(), "ignoring an MCP configuration file that is not valid");
            Some(T::default())
        }
    }
}

fn read_regular_config(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;

        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the MCP configuration is not a regular file within its size limit",
        ));
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the MCP configuration exceeds its size limit",
        ));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::mcp::spec::RemoteKind;

    struct Fixture {
        _dir: tempfile::TempDir,
        home: PathBuf,
        work: PathBuf,
        shared: PathBuf,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let work = home.join("work");
        let shared = home.join("shared");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(&shared).unwrap();
        let claude = json!({
            "numStartups": 3,
            "mcpServers": {
                "chrome": {"type": "stdio", "command": "npx", "args": ["chrome-devtools-mcp"]},
                "broken": {"type": "ws", "url": "ws://localhost"},
            },
            "projects": {
                work.to_str().unwrap(): {
                    "allowedTools": [],
                    "mcpServers": {"unity": {"type": "http", "url": "http://localhost:8090/mcp"}}
                },
                shared.to_str().unwrap(): {"history": []},
                "relative/folder": {"mcpServers": {"x": {"command": "x"}}},
            }
        });
        std::fs::write(home.join(".claude.json"), claude.to_string()).unwrap();
        let project =
            json!({"mcpServers": {"figma": {"type": "sse", "url": "http://127.0.0.1:3845/sse"}}});
        std::fs::write(work.join(".mcp.json"), project.to_string()).unwrap();
        std::fs::write(shared.join(".mcp.json"), project.to_string()).unwrap();
        Fixture {
            _dir: dir,
            home,
            work,
            shared,
        }
    }

    fn ids(found: &[Discovered]) -> Vec<String> {
        found.iter().map(|server| server.id.clone()).collect()
    }

    #[test]
    fn finds_every_scope_with_stable_ids() {
        let fixture = fixture();
        let mut discovery = Discovery::default();
        let found = discovery.read(&fixture.home.join(".claude.json"), &[], |_| true, |_| false);
        let work = fixture.work.display();
        let shared = fixture.shared.display();
        assert_eq!(
            ids(&found),
            [
                "user:broken".to_owned(),
                "user:chrome".to_owned(),
                format!("local:{work}:unity"),
                format!("project:{shared}:figma"),
                format!("project:{work}:figma"),
            ]
        );
        assert!(found[0].spec.as_ref().unwrap_err().contains("\"ws\""));
        assert!(matches!(found[1].spec, Ok(Spec::Stdio { .. })));
        assert_eq!(found[2].scope, Scope::Local(fixture.work.clone()));
        assert!(matches!(
            found[4].spec,
            Ok(Spec::Remote {
                kind: RemoteKind::Sse,
                ..
            })
        ));
    }

    #[test]
    fn project_files_linux_can_change_are_refused_and_others_are_not_read() {
        let fixture = fixture();
        let mut discovery = Discovery::default();
        let shared = fixture.shared.clone();
        let work = fixture.work.clone();
        let found = discovery.read(
            &fixture.home.join(".claude.json"),
            &[],
            |folder| folder != work,
            |file| file.starts_with(&shared),
        );
        let projects: Vec<&Discovered> = found
            .iter()
            .filter(|server| matches!(server.scope, Scope::Project(_)))
            .collect();
        assert_eq!(projects.len(), 1);
        assert!(
            projects[0]
                .spec
                .as_ref()
                .unwrap_err()
                .contains("can change")
        );
    }

    #[test]
    fn rereads_files_only_when_they_change_and_survives_bad_ones() {
        let fixture = fixture();
        let path = fixture.home.join(".claude.json");
        let mut discovery = Discovery::default();
        assert_eq!(discovery.read(&path, &[], |_| false, |_| false).len(), 3);
        std::fs::write(&path, r#"{"mcpServers": {"only": {"command": "x"}}}"#).unwrap();
        assert_eq!(
            ids(&discovery.read(&path, &[], |_| false, |_| false)),
            ["user:only"]
        );
        std::fs::write(&path, "{ not json").unwrap();
        assert!(discovery.read(&path, &[], |_| false, |_| false).is_empty());
        std::fs::remove_file(&path).unwrap();
        assert!(discovery.read(&path, &[], |_| true, |_| false).is_empty());
    }

    #[test]
    fn shared_projects_are_found_before_claude_code_has_seen_them() {
        let fixture = fixture();
        std::fs::write(fixture.home.join(".claude.json"), "{}").unwrap();
        std::fs::create_dir(fixture.work.join(".git")).unwrap();
        let child = fixture.work.join("src");
        std::fs::create_dir(&child).unwrap();
        let mut discovery = Discovery::default();
        let found = discovery.read(
            &fixture.home.join(".claude.json"),
            &[child],
            |_| true,
            |_| false,
        );
        assert_eq!(
            ids(&found),
            [format!("project:{}:figma", fixture.work.display())]
        );
    }

    #[test]
    fn writable_claude_configuration_is_never_trusted() {
        let fixture = fixture();
        let path = fixture.home.join(".claude.json");
        let mut discovery = Discovery::default();
        let found = discovery.read(&path, &[], |_| false, |file| file == path);
        assert_eq!(found.len(), 3);
        assert!(found.iter().all(|entry| entry.spec.is_err()));
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_in_a_writable_folder_does_not_make_cached_content_trusted() {
        use std::os::unix::fs::symlink;

        let fixture = fixture();
        let path = fixture.home.join(".claude.json");
        let file = fixture.shared.join(".mcp.json");
        let trusted = fixture.work.join(".mcp.json");
        let mut discovery = Discovery::default();
        let read = |discovery: &mut Discovery| {
            discovery.read(
                &path,
                &[],
                |_| true,
                |file| file.starts_with(&fixture.shared),
            )
        };
        assert!(read(&mut discovery).iter().any(|entry| {
            entry.scope == Scope::Project(fixture.shared.clone()) && entry.spec.is_err()
        }));
        std::fs::remove_file(&file).unwrap();
        symlink(trusted, file).unwrap();
        assert!(read(&mut discovery).iter().any(|entry| {
            entry.scope == Scope::Project(fixture.shared.clone()) && entry.spec.is_err()
        }));
    }

    #[test]
    fn a_directory_replacing_a_configuration_clears_cached_servers() {
        let fixture = fixture();
        let path = fixture.home.join(".claude.json");
        let mut discovery = Discovery::default();
        assert_eq!(discovery.read(&path, &[], |_| false, |_| false).len(), 3);
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(discovery.read(&path, &[], |_| false, |_| false).is_empty());
    }

    #[cfg(unix)]
    fn fifo_result<T: Send + 'static>(path: &Path, read: impl FnOnce() -> T + Send + 'static) -> T {
        use std::os::unix::fs::OpenOptionsExt;
        use std::sync::mpsc;
        use std::time::Duration;

        let (send, receive) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let _ = send.send(read());
        });
        let result = receive.recv_timeout(Duration::from_secs(1));
        if result.is_err() {
            // A writer releases a regressed blocking open, so the test can still finish.
            let rescue = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(path)
                .unwrap();
            drop(rescue);
        }
        worker.join().unwrap();
        result.expect("non-regular configuration sources must be rejected without waiting")
    }

    #[cfg(unix)]
    #[test]
    fn a_fifo_in_a_writable_shared_project_cannot_block_discovery() {
        let fixture = fixture();
        std::fs::write(fixture.home.join(".claude.json"), "{}").unwrap();
        let fifo = fixture.shared.join(".mcp.json");
        std::fs::remove_file(&fifo).unwrap();
        nix::unistd::mkfifo(
            &fifo,
            nix::sys::stat::Mode::S_IRUSR | nix::sys::stat::Mode::S_IWUSR,
        )
        .unwrap();
        let shared = fixture.shared.clone();
        let path = fixture.home.join(".claude.json");
        let found = fifo_result(&fifo, move || {
            Discovery::default().read(&path, std::slice::from_ref(&shared), |_| true, |_| true)
        });
        assert!(found.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_regular_source_replaced_with_a_fifo_before_open_is_rejected() {
        let fixture = fixture();
        let path = fixture.work.join(".mcp.json");
        assert!(std::fs::metadata(&path).unwrap().is_file());
        std::fs::remove_file(&path).unwrap();
        nix::unistd::mkfifo(
            &path,
            nix::sys::stat::Mode::S_IRUSR | nix::sys::stat::Mode::S_IWUSR,
        )
        .unwrap();
        let source = path.clone();
        let result = fifo_result(&path, move || read_regular_config(&source, MAX_MCP_JSON));
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
    }

    #[cfg(unix)]
    #[test]
    fn a_trusted_symlink_to_a_regular_configuration_remains_readable() {
        use std::os::unix::fs::symlink;

        let fixture = fixture();
        let source = fixture.work.join(".mcp.json");
        let link = fixture.home.join("trusted-mcp.json");
        symlink(source, &link).unwrap();
        let mut cached = Cached::<Vec<(String, Value)>>::default();
        let found = refresh(&link, &mut cached, MAX_MCP_JSON, parse_mcp_json).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "figma");
    }

    #[cfg(unix)]
    #[test]
    fn aliases_do_not_hide_that_a_configuration_is_in_a_writable_folder() {
        use std::os::unix::fs::symlink;

        let fixture = fixture();
        let alias = fixture.home.join("shared-alias");
        symlink(&fixture.shared, &alias).unwrap();
        let file = fixture.shared.join(".mcp.json");
        std::fs::remove_file(&file).unwrap();
        symlink(fixture.work.join(".mcp.json"), &file).unwrap();
        assert!(unsafe_source(&alias.join(".mcp.json"), &|path| {
            path.starts_with(&fixture.shared)
        }));
    }
}
