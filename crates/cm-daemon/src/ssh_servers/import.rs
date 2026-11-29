//! `sshServer.scanConfig` and `sshServer.import`: the hosts of the user's `~/.ssh/config`.
//! The daemon reads the file itself both times; clients only pick aliases. A key that
//! `known_hosts` holds unambiguously for the host is trusted on import.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use cm_model::InstanceId;
use cm_proto::{
    ApiError, ImportSshHost, ImportSshServers, MAX_SSH_IMPORT, NewSshServer, SshAuthInput,
    SshConfigHost, SshConfigKeyState, SshImportResult, SshRoute,
};
use cm_ssh::import::ConfigHost;

use super::SshServers;
use super::auth::MAX_KEY;
use super::views::key_view;
use crate::errors::api;

/// OpenSSH's own keys, tried when a host names none.
const DEFAULT_KEYS: [&str; 3] = ["id_ed25519", "id_ecdsa", "id_rsa"];

/// What the config says about one host, with what this computer has for it.
struct Found {
    host: ConfigHost,
    user: String,
    identity: Option<PathBuf>,
    key: SshConfigKeyState,
    known: Option<cm_ssh::HostKey>,
}

impl SshServers {
    pub(crate) async fn scan_config(&self) -> Result<Vec<SshConfigHost>, ApiError> {
        let found = self.read_config().await?;
        let loaded = self.load().await?;
        let aliases: Vec<&str> = found
            .iter()
            .map(|found| found.host.alias.as_str())
            .collect();
        Ok(found
            .iter()
            .map(|found| SshConfigHost {
                alias: found.host.alias.clone(),
                host: found.host.host.clone(),
                port: found.host.port,
                user: found.user.clone(),
                identity_file: found
                    .identity
                    .as_ref()
                    .map(|path| path.display().to_string()),
                key: found.key,
                jump: found
                    .host
                    .proxy_jump
                    .clone()
                    .filter(|jump| aliases.contains(&jump.as_str())),
                known_host_key: found.known.as_ref().map(key_view),
                existing: loaded
                    .servers
                    .iter()
                    .find(|server| {
                        server.host.eq_ignore_ascii_case(&found.host.host)
                            && server.port == found.host.port
                            && server.user == found.user
                    })
                    .map(|server| server.id),
            })
            .collect())
    }

    pub(crate) async fn import(
        &self,
        params: ImportSshServers,
    ) -> Result<Vec<SshImportResult>, ApiError> {
        if params.hosts.len() > MAX_SSH_IMPORT {
            return Err(ApiError::invalid_request(format!(
                "import at most {MAX_SSH_IMPORT} hosts at once"
            )));
        }
        let found = self.read_config().await?;
        let by_alias: HashMap<&str, &Found> = found
            .iter()
            .map(|found| (found.host.alias.as_str(), found))
            .collect();
        let mut results: HashMap<String, SshImportResult> = HashMap::new();
        // Jump servers are registered before the servers that go through them.
        for wanted in ordered(&params.hosts, &by_alias) {
            let result = match by_alias.get(wanted.alias.as_str()) {
                Some(found) => {
                    let jump = self.jump_for(found, &results).await;
                    match jump {
                        Ok(route) => {
                            self.import_one(wanted, found, route, &params.accounts)
                                .await
                        }
                        Err(error) => Err(error),
                    }
                }
                None => Err(ApiError::not_found(
                    "host in the SSH settings",
                    &wanted.alias,
                )),
            };
            let (server, error) = match result {
                Ok(server) => (Some(server), None),
                Err(error) => (None, Some(error)),
            };
            results.insert(
                wanted.alias.clone(),
                SshImportResult {
                    alias: wanted.alias.clone(),
                    server,
                    error,
                },
            );
        }
        Ok(params
            .hosts
            .iter()
            .filter_map(|wanted| results.remove(&wanted.alias))
            .collect())
    }

    async fn import_one(
        &self,
        wanted: &ImportSshHost,
        found: &Found,
        route: SshRoute,
        accounts: &[InstanceId],
    ) -> Result<cm_proto::SshServer, ApiError> {
        let auth = match (&found.identity, &wanted.password) {
            (Some(path), _) => SshAuthInput::KeyFile {
                path: path.display().to_string(),
                passphrase: wanted.passphrase.clone(),
            },
            (None, Some(password)) => SshAuthInput::Password {
                password: password.clone(),
            },
            (None, None) => {
                return Err(ApiError::invalid_request(
                    "this host has no key file; give its password",
                )
                .with_param("field", "password"));
            }
        };
        self.add(NewSshServer {
            name: wanted
                .name
                .clone()
                .unwrap_or_else(|| found.host.alias.clone()),
            host: found.host.host.clone(),
            port: found.host.port,
            user: found.user.clone(),
            auth,
            route,
            host_key: found.known.as_ref().map(cm_ssh::HostKey::to_openssh),
            note: String::new(),
            accounts: accounts.to_vec(),
        })
        .await
    }

    /// How `found` is reached: directly, or through its `ProxyJump` host, registered in this
    /// import or before.
    async fn jump_for(
        &self,
        found: &Found,
        imported: &HashMap<String, SshImportResult>,
    ) -> Result<SshRoute, ApiError> {
        let Some(jump) = &found.host.proxy_jump else {
            return Ok(SshRoute::Direct);
        };
        if let Some(server) = imported.get(jump).and_then(|result| result.server.as_ref()) {
            return Ok(SshRoute::Jump { via: server.id });
        }
        let loaded = self.load().await?;
        loaded
            .servers
            .iter()
            .find(|server| server.name.eq_ignore_ascii_case(jump))
            .map(|server| SshRoute::Jump { via: server.id })
            .ok_or_else(|| {
                ApiError::invalid_request(format!(
                    "it connects through {jump}, which is not registered; import {jump} too"
                ))
                .with_param("field", "route")
            })
    }

    async fn read_config(&self) -> Result<Vec<Found>, ApiError> {
        let home = self.home.clone();
        tokio::task::spawn_blocking(move || {
            let hosts = cm_ssh::import::read_config(&home)
                .map_err(|error| super::errors::api(&error, ""))?;
            let user = local_user(&home);
            Ok(hosts
                .into_iter()
                .map(|host| found(host, &home, &user))
                .collect())
        })
        .await
        .map_err(api)?
    }
}

/// Blocking.
fn found(host: ConfigHost, home: &Path, local_user: &str) -> Found {
    let candidates: Vec<PathBuf> = if host.identity_files.is_empty() {
        DEFAULT_KEYS
            .iter()
            .map(|name| home.join(".ssh").join(name))
            .filter(|path| path.is_file())
            .collect()
    } else {
        host.identity_files.clone()
    };
    let (identity, key) = match candidates.first() {
        Some(path) => (Some(path.clone()), key_state(path)),
        None => (None, SshConfigKeyState::None),
    };
    Found {
        user: host.user.clone().unwrap_or_else(|| local_user.to_owned()),
        known: cm_ssh::import::known_host_key(home, &host.host, host.port),
        identity,
        key,
        host,
    }
}

/// Blocking.
fn key_state(path: &Path) -> SshConfigKeyState {
    let Ok(metadata) = std::fs::metadata(path) else {
        return SshConfigKeyState::Unreadable;
    };
    if !metadata.is_file() || metadata.len() > MAX_KEY as u64 {
        return SshConfigKeyState::Unreadable;
    }
    let Ok(text) = std::fs::read_to_string(path).map(zeroize::Zeroizing::new) else {
        return SshConfigKeyState::Unreadable;
    };
    if cm_ssh::is_encrypted_private_key(&text) {
        return SshConfigKeyState::NeedsPassphrase;
    }
    match cm_ssh::decode_private_key(&text, None) {
        Ok(_) => SshConfigKeyState::Ready,
        Err(cm_ssh::Error::PassphraseRequired) => SshConfigKeyState::NeedsPassphrase,
        Err(_) => SshConfigKeyState::Unsupported,
    }
}

/// The name OpenSSH signs in with when the config gives none.
fn local_user(home: &Path) -> String {
    #[cfg(unix)]
    if let Ok(Some(user)) = nix::unistd::User::from_uid(nix::unistd::Uid::current()) {
        return user.name;
    }
    home.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `wanted` with each `ProxyJump` host that is also wanted ahead of the hosts using it.
fn ordered<'a>(
    wanted: &'a [ImportSshHost],
    found: &HashMap<&str, &Found>,
) -> Vec<&'a ImportSshHost> {
    let mut ordered: Vec<&ImportSshHost> = Vec::with_capacity(wanted.len());
    let mut placing: Vec<&str> = Vec::new();
    fn place<'a>(
        host: &'a ImportSshHost,
        wanted: &'a [ImportSshHost],
        found: &HashMap<&str, &Found>,
        ordered: &mut Vec<&'a ImportSshHost>,
        placing: &mut Vec<&'a str>,
    ) {
        if ordered.iter().any(|done| done.alias == host.alias)
            || placing.contains(&host.alias.as_str())
        {
            return;
        }
        placing.push(&host.alias);
        let jump = found
            .get(host.alias.as_str())
            .and_then(|found| found.host.proxy_jump.as_deref());
        if let Some(jump) = jump
            && let Some(first) = wanted.iter().find(|other| other.alias == jump)
        {
            place(first, wanted, found, ordered, placing);
        }
        placing.pop();
        ordered.push(host);
    }
    for host in wanted {
        place(host, wanted, found, &mut ordered, &mut placing);
    }
    ordered
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(alias: &str) -> ImportSshHost {
        ImportSshHost {
            alias: alias.to_owned(),
            name: None,
            passphrase: None,
            password: None,
        }
    }

    fn found(alias: &str, jump: Option<&str>) -> Found {
        Found {
            host: ConfigHost {
                alias: alias.to_owned(),
                host: format!("{alias}.example.com"),
                port: 22,
                user: None,
                identity_files: Vec::new(),
                proxy_jump: jump.map(str::to_owned),
            },
            user: "me".to_owned(),
            identity: None,
            key: SshConfigKeyState::None,
            known: None,
        }
    }

    #[test]
    fn jump_hosts_come_before_the_hosts_behind_them() {
        let all = [
            found("web", Some("bastion")),
            found("bastion", Some("edge")),
            found("edge", None),
            found("loop", Some("loop")),
        ];
        let by_alias: HashMap<&str, &Found> = all
            .iter()
            .map(|found| (found.host.alias.as_str(), found))
            .collect();
        let hosts = [
            wanted("web"),
            wanted("loop"),
            wanted("edge"),
            wanted("bastion"),
        ];
        let order: Vec<&str> = ordered(&hosts, &by_alias)
            .iter()
            .map(|host| host.alias.as_str())
            .collect();
        assert_eq!(order, ["edge", "bastion", "web", "loop"]);
    }

    #[test]
    fn key_files_are_classified_without_keeping_them() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            key_state(&dir.path().join("missing")),
            SshConfigKeyState::Unreadable
        );
        let junk = dir.path().join("junk");
        std::fs::write(&junk, "not a key").unwrap();
        assert_eq!(key_state(&junk), SshConfigKeyState::Unsupported);
        let key = cm_ssh::generate_ed25519();
        let good = dir.path().join("good");
        std::fs::write(&good, cm_ssh::encode_private_key(&key).unwrap().as_bytes()).unwrap();
        assert_eq!(key_state(&good), SshConfigKeyState::Ready);
    }
}
