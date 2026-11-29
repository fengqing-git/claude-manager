//! `sshServer.test`. A host key nobody trusted stops a test before
//! it signs in, so a password never goes to a server the user did not confirm.

use std::time::Duration;

use cm_proto::{
    ApiError, ErrorCode, SshAuthInput, SshHostKeyStatus, SshPresentedHostKey, SshTestResult,
    TestSshServer,
};
use cm_store::{SshAuthRecord, SshRouteRecord, SshServerRecord};

use super::auth;
use super::handlers::host_key_line;
use super::routes::{Last, Refusal};
use super::views::Loaded;
use super::{SshServers, errors, validate};

const SYSTEM_COMMAND: &str = "uname -srm";
/// The same on Windows: name and version, then the processor, e.g. `Microsoft Windows 11 Pro
/// 10.0.26100 AMD64`.
const WINDOWS_SYSTEM_SCRIPT: &str = "$cmSystem = Get-CimInstance Win32_OperatingSystem; \"$($cmSystem.Caption) $($cmSystem.Version) $env:PROCESSOR_ARCHITECTURE\"\n";
const SYSTEM_LIMIT: Duration = Duration::from_secs(5);
const MAX_SYSTEM: usize = 200;

/// What a test signs in to and with.
struct Subject {
    record: SshServerRecord,
    /// The key trusted before this test, if any.
    trusted: Option<String>,
    credentials: cm_ssh::Credentials,
    is_saved: bool,
    /// A key the app just made is on no server yet: only the host key is checked, and the
    /// test never signs in.
    is_key_only: bool,
}

impl SshServers {
    pub(crate) async fn test(&self, params: TestSshServer) -> Result<SshTestResult, ApiError> {
        let accepted = params
            .accept_host_key
            .as_deref()
            .map(host_key_line)
            .transpose()?;
        let loaded = self.load().await?;
        let subject = match (params.server, params.draft) {
            (Some(id), None) => {
                let record = loaded
                    .server(id)
                    .cloned()
                    .ok_or_else(|| ApiError::not_found("SSH server", id))?;
                let credentials = match self.stored_credentials(&record).await {
                    Ok(credentials) => credentials,
                    Err(refused) => return Ok(failed(None, refused.api)),
                };
                Subject {
                    trusted: record.host_key.clone(),
                    record,
                    credentials,
                    is_saved: true,
                    is_key_only: false,
                }
            }
            (None, Some(draft)) => match self.draft(*draft, &loaded).await? {
                Ok(subject) => subject,
                Err(refused) => return Ok(failed(None, refused.api)),
            },
            _ => {
                return Err(ApiError::invalid_request(
                    "test either a saved server or a draft",
                ));
            }
        };
        Ok(self.run_test(subject, accepted, &loaded).await)
    }

    async fn draft(
        &self,
        draft: cm_proto::DraftSshServer,
        loaded: &Loaded,
    ) -> Result<Result<Subject, Refusal>, ApiError> {
        let host = validate::host(&draft.host)?;
        validate::port(draft.port)?;
        validate::user(&draft.user)?;
        let base = draft
            .base
            .map(|id| {
                loaded
                    .server(id)
                    .cloned()
                    .ok_or_else(|| ApiError::not_found("SSH server", id))
            })
            .transpose()?;
        let route = super::views::route_record(draft.route);
        let mut record = base.clone().unwrap_or_else(|| SshServerRecord {
            id: cm_model::SshServerId::generate(),
            name: "draft".to_owned(),
            host: String::new(),
            port: 0,
            user: String::new(),
            auth: SshAuthRecord::Password,
            route,
            host_key: None,
            note: String::new(),
            created_at: jiff::Timestamp::now(),
            updated_at: jiff::Timestamp::now(),
        });
        let trusted = base
            .as_ref()
            .filter(|base| base.host.eq_ignore_ascii_case(&host) && base.port == draft.port)
            .and_then(|base| base.host_key.clone());
        record.host = host;
        record.port = draft.port;
        record.user = draft.user;
        record.route = route;
        record.host_key = None;
        if let SshRouteRecord::Jump(via) = route
            && via == record.id
        {
            return Err(ApiError::invalid_request(
                "a server cannot connect through itself",
            ));
        }
        let is_key_only = matches!(
            draft.auth,
            SshAuthInput::Generate {
                install_password: None
            }
        );
        let credentials = match auth::prepare(draft.auth).await? {
            Some(prepared) => match (prepared.install_password, prepared.secret) {
                // The key is installed on saving; a test signs in with the password.
                (Some(password), _) => cm_ssh::Credentials::Password(password),
                (None, secret) => match super::routes::credentials(secret) {
                    Ok(credentials) => credentials,
                    Err(detail) => {
                        return Err(ApiError::new(
                            ErrorCode::SshKeyInvalid,
                            "the key cannot be used",
                        )
                        .with_param("detail", detail));
                    }
                },
            },
            None => match &base {
                Some(base) => match self.stored_credentials(base).await {
                    Ok(credentials) => credentials,
                    Err(refused) => return Ok(Err(refused)),
                },
                None => {
                    return Err(ApiError::invalid_request(
                        "keeping the sign-in needs the saved server it comes from",
                    ));
                }
            },
        };
        Ok(Ok(Subject {
            record,
            trusted,
            credentials,
            is_saved: false,
            is_key_only,
        }))
    }

    async fn run_test(
        &self,
        subject: Subject,
        accepted: Option<String>,
        loaded: &Loaded,
    ) -> SshTestResult {
        let Subject {
            record,
            trusted,
            credentials,
            is_saved,
            is_key_only,
        } = subject;
        let expected = accepted.clone().or_else(|| trusted.clone());
        let check = match expected
            .as_deref()
            .and_then(|line| cm_ssh::HostKey::parse_openssh(line).ok())
        {
            // Stopping at the host key keeps the test from signing in.
            Some(key) if !is_key_only => cm_ssh::HostKeyCheck::Expect(key),
            _ => cm_ssh::HostKeyCheck::Unknown,
        };
        let last = Last {
            credentials,
            host_key: check,
        };
        let route = match self.route_to(&record, &loaded.servers, last).await {
            Ok(route) => route,
            Err(refused) => return failed(None, refused.api),
        };
        let opened = cm_ssh::Connection::open(&route, &cm_ssh::ConnectOptions::default()).await;
        let (connection, info) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                let jump = jump_with_changed_key(&error, &record, &loaded.servers);
                if let Some(jump) = jump {
                    let error = ApiError::new(
                        ErrorCode::SshHostKeyChanged,
                        "a jump server's host key is not the trusted one",
                    )
                    .with_param("name", &jump.name)
                    .with_param("host", &jump.host);
                    return failed(None, error);
                }
                if is_key_only && let cm_ssh::Error::HostKeyUnknown { presented } = &error {
                    let shown = presented_key(presented, trusted.as_deref(), accepted.as_deref());
                    let error = ApiError::new(
                        ErrorCode::SshAuthFailed,
                        "the new key is not on the server yet",
                    )
                    .with_param("user", &record.user);
                    return failed(Some(shown), error);
                }
                let shown = match &error {
                    cm_ssh::Error::HostKeyUnknown { presented }
                    | cm_ssh::Error::HostKeyChanged { presented, .. } => {
                        Some(presented_key(presented, trusted.as_deref(), None))
                    }
                    // Signing in failed after the server showed the accepted key: the user
                    // confirmed it, so it is trusted whatever the sign-in does.
                    _ if is_saved && signed_in_at_last_hop(&error, &record, &loaded.servers) => {
                        self.accepted_on_failure(&record, accepted.as_deref(), trusted.as_deref())
                            .await
                    }
                    _ => None,
                };
                return failed(shown, errors::api(&error, &record.host));
            }
        };
        let system = system(&connection).await;
        connection.disconnect().await;
        let presented = info.host_key.to_openssh();
        if is_saved
            && accepted.as_deref() == Some(presented.as_str())
            && trusted.as_deref() != Some(presented.as_str())
            && let Err(error) = self.pin(&record, &presented).await
        {
            tracing::warn!(server = %record.id, code = %error.code, "could not keep a trusted host key");
            return failed(
                Some(presented_key(&info.host_key, trusted.as_deref(), None)),
                error,
            );
        }
        SshTestResult {
            is_ok: true,
            host_key: Some(presented_key(
                &info.host_key,
                trusted.as_deref(),
                accepted.as_deref(),
            )),
            latency_ms: Some(u32::try_from(info.elapsed.as_millis()).unwrap_or(u32::MAX)),
            server_version: Some(errors::clean(&info.server_version)),
            system,
            error: None,
        }
    }

    /// The accepted key, shown as trusted once pinned; `None` without one.
    async fn accepted_on_failure(
        &self,
        record: &SshServerRecord,
        accepted: Option<&str>,
        trusted: Option<&str>,
    ) -> Option<SshPresentedHostKey> {
        let accepted = accepted?;
        let key = cm_ssh::HostKey::parse_openssh(accepted).ok()?;
        if trusted != Some(accepted)
            && let Err(error) = self.pin(record, accepted).await
        {
            tracing::warn!(server = %record.id, code = %error.code, "could not keep a trusted host key");
            return Some(presented_key(&key, trusted, None));
        }
        Some(presented_key(&key, trusted, Some(accepted)))
    }

    /// Keeps `key` as the saved server's trusted host key.
    async fn pin(&self, record: &SshServerRecord, key: &str) -> Result<(), ApiError> {
        let _mutation = self.mutation().await;
        let id = record.id;
        let loaded = self.load().await?;
        let mut current = loaded
            .server(id)
            .cloned()
            .ok_or_else(|| ApiError::not_found("SSH server", id))?;
        if current.host != record.host || current.port != record.port {
            return Err(ApiError::new(
                ErrorCode::Busy,
                "the server's address changed during the test; test it again",
            ));
        }
        current.host_key = Some(key.to_owned());
        current.updated_at = jiff::Timestamp::now().max(
            current
                .updated_at
                .checked_add(jiff::SignedDuration::from_millis(1))
                .unwrap_or(current.updated_at),
        );
        let saved = current.clone();
        self.store
            .call(move |store| store.update_ssh_server(&saved))
            .await?;
        self.forget(&validate::behind(id, &loaded.servers));
        tracing::info!(server = %id, "trusted an SSH server's host key");
        self.changed().await;
        Ok(())
    }
}

fn failed(host_key: Option<SshPresentedHostKey>, error: ApiError) -> SshTestResult {
    SshTestResult {
        is_ok: false,
        host_key,
        latency_ms: None,
        server_version: None,
        system: None,
        error: Some(error),
    }
}

/// `presented` as the user sees it next to what was trusted (or accepted) before.
fn presented_key(
    presented: &cm_ssh::HostKey,
    trusted: Option<&str>,
    accepted: Option<&str>,
) -> SshPresentedHostKey {
    let line = presented.to_openssh();
    let status = if trusted == Some(line.as_str()) || accepted == Some(line.as_str()) {
        SshHostKeyStatus::Trusted
    } else if trusted.is_some() {
        SshHostKeyStatus::Changed
    } else {
        SshHostKeyStatus::New
    };
    SshPresentedHostKey {
        algorithm: presented.algorithm(),
        fingerprint: presented.fingerprint(),
        key: line,
        status,
    }
}

/// Whether `error` is the server itself refusing the sign-in, which comes after it showed
/// the expected host key. A jump server signing in as the same user would be
/// indistinguishable, so that counts as no.
fn signed_in_at_last_hop(
    error: &cm_ssh::Error,
    record: &SshServerRecord,
    servers: &[SshServerRecord],
) -> bool {
    let cm_ssh::Error::AuthFailed { user } = error else {
        return false;
    };
    let jumps = validate::jumps(record, servers).unwrap_or_default();
    *user == record.user && !jumps.iter().any(|jump| jump.user == record.user)
}

/// The jump server whose trusted key a changed-key error is about, when it is not the
/// server itself.
fn jump_with_changed_key<'a>(
    error: &cm_ssh::Error,
    record: &'a SshServerRecord,
    servers: &'a [SshServerRecord],
) -> Option<&'a SshServerRecord> {
    let cm_ssh::Error::HostKeyChanged { expected, .. } = error else {
        return None;
    };
    let expected = expected.to_openssh();
    validate::jumps(record, servers)
        .ok()?
        .into_iter()
        .find(|jump| jump.host_key.as_deref() == Some(expected.as_str()))
}

/// The first line of `uname -srm` (or its Windows counterpart), when the server has it.
async fn system(connection: &cm_ssh::Connection) -> Option<String> {
    let command = match connection.platform() {
        cm_ssh::Platform::Unix => SYSTEM_COMMAND.to_owned(),
        cm_ssh::Platform::Windows => cm_ssh::powershell::command(WINDOWS_SYSTEM_SCRIPT),
    };
    let request = cm_ssh::ExecRequest {
        command,
        stdin: None,
        timeout: SYSTEM_LIMIT,
        max_output: 4096,
    };
    let output = connection.exec(request).await.ok()?;
    if !matches!(output.exit, cm_ssh::Exit::Code(0)) {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().next()?.trim();
    (!line.is_empty()).then(|| errors::clean(line).chars().take(MAX_SYSTEM).collect())
}
