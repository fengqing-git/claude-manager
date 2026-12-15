//! `sshServer.list`, `.add`, `.update`, `.remove` and `.setAccess`. The database is written
//! before the keychain and put back when the keychain fails; deletions go the other way, as
//! for MCP servers.

use cm_model::{InstanceId, SshServerId};
use cm_proto::{
    ApiError, ClientKind, ErrorCode, NewSshServer, SetSshServerAccess, SshServer, UpdateSshServer,
};
use cm_store::{SshAuthRecord, SshRouteRecord, SshServerRecord};
use jiff::{SignedDuration, Timestamp};

use super::auth::{self, Prepared};
use super::keychain::Secret;
use super::views::{self, Loaded};
use super::{SshServers, validate};

impl SshServers {
    pub(crate) async fn list(&self) -> Result<Vec<SshServer>, ApiError> {
        Ok(self.load().await?.views())
    }

    pub(crate) async fn add(&self, params: NewSshServer) -> Result<SshServer, ApiError> {
        let (name, host, port, user, note) = checked(
            &params.name,
            &params.host,
            params.port,
            &params.user,
            &params.note,
        )?;
        let host_key = params.host_key.as_deref().map(host_key_line).transpose()?;
        let route = views::route_record(params.route);
        let prepared = auth::prepare(params.auth).await?.ok_or_else(|| {
            ApiError::invalid_request("a new server needs a password or a key")
                .with_param("field", "auth")
        })?;
        let now = Timestamp::now();
        let record = SshServerRecord {
            id: SshServerId::generate(),
            name,
            host,
            port,
            user,
            auth: prepared.auth.clone(),
            route,
            host_key,
            note,
            created_at: now,
            updated_at: now,
        };
        // Installing a key signs in over the network: not while holding the lock.
        let loaded = self.load().await?;
        validate::name_free(&record.name, &loaded.servers, None)?;
        self.check_route(&record, &loaded).await?;
        self.install_if_asked(&record, &loaded, &prepared).await?;
        let _mutation = self.mutation().await;
        let loaded = self.load().await?;
        validate::name_free(&record.name, &loaded.servers, None)?;
        self.check_route(&record, &loaded).await?;
        let (saved, accounts) = (record.clone(), params.accounts);
        self.store
            .call(move |store| store.create_ssh_server(&saved, &accounts))
            .await
            .map_err(|error| name_error(error, &record.name))?;
        if let Err(error) = self.keychain.write(record.id, &prepared.secret).await {
            let id = record.id;
            if let Err(rollback) = self
                .store
                .call(move |store| store.delete_ssh_server(id))
                .await
            {
                tracing::error!(code = %rollback.code, "could not roll back an SSH server's settings");
            }
            // A failing worker may already have written the secret.
            self.keychain.delete(id).await;
            return Err(error);
        }
        tracing::info!(server = %record.id, "added an SSH server");
        self.changed().await;
        self.view(record.id).await
    }

    pub(crate) async fn update(&self, params: UpdateSshServer) -> Result<SshServer, ApiError> {
        let (name, host, port, user, note) = checked(
            &params.name,
            &params.host,
            params.port,
            &params.user,
            &params.note,
        )?;
        let accepted = params.host_key.as_deref().map(host_key_line).transpose()?;
        let route = views::route_record(params.route);
        let prepared = auth::prepare(params.auth).await?;
        let id = params.server;
        let edit = Edit {
            name,
            host,
            port,
            user,
            note,
            route,
            accepted,
            auth: prepared.as_ref().map(|prepared| prepared.auth.clone()),
        };
        // Installing a key signs in over the network: not while holding the lock.
        let loaded = self.load().await?;
        let (current, record, changed) = edited(&loaded, id, &edit)?;
        self.check_route(&record, &changed).await?;
        if let Some(prepared) = &prepared {
            self.install_if_asked(&record, &changed, prepared).await?;
        }
        let _mutation = self.mutation().await;
        let loaded = self.load().await?;
        let (latest, record, changed) = edited(&loaded, id, &edit)?;
        if latest != current {
            return Err(ApiError::new(
                ErrorCode::Busy,
                "the server changed meanwhile; try again",
            ));
        }
        self.check_route(&record, &changed).await?;
        let saved = record.clone();
        self.store
            .call(move |store| store.update_ssh_server(&saved))
            .await
            .map_err(|error| name_error(error, &record.name))?;
        if let Some(prepared) = &prepared
            && let Err(error) = self.keychain.write(id, &prepared.secret).await
        {
            let previous = current.clone();
            if let Err(rollback) = self
                .store
                .call(move |store| store.update_ssh_server(&previous))
                .await
            {
                tracing::error!(code = %rollback.code, "could not roll back an SSH server's settings");
            }
            return Err(error);
        }
        // Everything behind it went through the old connections too.
        self.forget(&validate::behind(id, &loaded.servers));
        tracing::info!(server = %id, "changed an SSH server");
        self.changed().await;
        self.view(id).await
    }

    pub(crate) async fn remove(&self, id: SshServerId) -> Result<(), ApiError> {
        let _mutation = self.mutation().await;
        let loaded = self.load().await?;
        if loaded.server(id).is_none() {
            return Err(ApiError::not_found("SSH server", id));
        }
        let deleted = self
            .store
            .call(move |store| store.delete_ssh_server(id))
            .await;
        deleted?;
        self.forget(&[id]);
        self.keychain.delete(id).await;
        self.work.forget(id);
        tracing::info!(server = %id, "removed an SSH server");
        self.changed().await;
        Ok(())
    }

    /// A plugin only takes accounts away: checked here, under the lock, so an account the
    /// person took away in the meantime stays away.
    pub(crate) async fn set_access(
        &self,
        params: SetSshServerAccess,
        client: ClientKind,
    ) -> Result<SshServer, ApiError> {
        let _mutation = self.mutation().await;
        let id = params.server;
        let before = self.load().await?;
        if before.server(id).is_none() {
            return Err(ApiError::not_found("SSH server", id));
        }
        if client == ClientKind::Plugin {
            only_revokes(&before.accounts(id), &params.accounts)?;
        }
        let accounts = params.accounts.clone();
        self.store
            .call(move |store| store.set_ssh_server_access(id, &accounts))
            .await?;
        let removed: Vec<InstanceId> = before
            .accounts(id)
            .into_iter()
            .filter(|account| !params.accounts.contains(account))
            .collect();
        for account in &removed {
            self.work.end(id, Some(*account));
        }
        tracing::info!(server = %id, accounts = params.accounts.len(), revoked = removed.len(), "changed who may use an SSH server");
        self.changed().await;
        self.view(id).await
    }

    async fn view(&self, id: SshServerId) -> Result<SshServer, ApiError> {
        let loaded = self.load().await?;
        let server = loaded
            .server(id)
            .ok_or_else(|| ApiError::not_found("SSH server", id))?;
        Ok(views::view(server, loaded.accounts(id)))
    }

    /// The jump chain is sound and its servers are trusted; a proxy exists.
    async fn check_route(&self, record: &SshServerRecord, loaded: &Loaded) -> Result<(), ApiError> {
        if let SshRouteRecord::Jump(via) = record.route
            && via == record.id
        {
            return Err(
                ApiError::invalid_request("a server cannot connect through itself")
                    .with_param("field", "route"),
            );
        }
        validate::jumps(record, &loaded.servers)?;
        if let SshRouteRecord::Proxy(proxy) = record.route {
            let (found, is_hidden) = self
                .store
                .call(move |store| Ok((store.proxy(proxy)?, store.is_proxy_hidden(proxy)?)))
                .await?;
            if is_hidden {
                return Err(crate::errors::proxy_managed());
            }
            if found.is_none() {
                return Err(ApiError::not_found("proxy", proxy));
            }
        }
        Ok(())
    }

    /// Puts a generated key on the server by signing in once with the password the user
    /// gave, then checks that the key signs in; nothing is saved when that fails.
    async fn install_if_asked(
        &self,
        record: &SshServerRecord,
        loaded: &Loaded,
        prepared: &Prepared,
    ) -> Result<(), ApiError> {
        let Some(password) = &prepared.install_password else {
            return Ok(());
        };
        let Secret::PrivateKey(text) = &prepared.secret else {
            return Ok(());
        };
        let public_key = match &prepared.auth {
            SshAuthRecord::Key { public_key, .. } => public_key.clone(),
            SshAuthRecord::Password => return Ok(()),
        };
        self.install(record, &loaded.servers, password, &public_key, text)
            .await
    }
}

/// A server's settings as `update` replaces them.
struct Edit {
    name: String,
    host: String,
    port: u16,
    user: String,
    note: String,
    route: SshRouteRecord,
    accepted: Option<String>,
    /// `None` keeps the sign-in.
    auth: Option<SshAuthRecord>,
}

/// The current record, the changed one, and every server with the change, checked.
fn edited(
    loaded: &Loaded,
    id: SshServerId,
    edit: &Edit,
) -> Result<(SshServerRecord, SshServerRecord, Loaded), ApiError> {
    let current = loaded
        .server(id)
        .cloned()
        .ok_or_else(|| ApiError::not_found("SSH server", id))?;
    validate::name_free(&edit.name, &loaded.servers, Some(id))?;
    // A key trusted for another address means nothing for the new one.
    let is_moved = !current.host.eq_ignore_ascii_case(&edit.host) || current.port != edit.port;
    let host_key = edit.accepted.clone().or_else(|| {
        if is_moved {
            None
        } else {
            current.host_key.clone()
        }
    });
    let record = SshServerRecord {
        id,
        name: edit.name.clone(),
        host: edit.host.clone(),
        port: edit.port,
        user: edit.user.clone(),
        auth: edit.auth.clone().unwrap_or_else(|| current.auth.clone()),
        route: edit.route,
        host_key,
        note: edit.note.clone(),
        created_at: current.created_at,
        // Pooled connections are keyed by this, so it must move even within a millisecond.
        updated_at: later(current.updated_at),
    };
    let mut changed = loaded.clone();
    if let Some(slot) = changed.servers.iter_mut().find(|server| server.id == id) {
        *slot = record.clone();
    }
    validate::all_routes(&changed.servers)?;
    Ok((current, record, changed))
}

/// The checked fields: name, normalized host, port, user, note.
fn checked(
    name: &str,
    host: &str,
    port: u16,
    user: &str,
    note: &str,
) -> Result<(String, String, u16, String, String), ApiError> {
    validate::name(name)?;
    let host = validate::host(host)?;
    validate::port(port)?;
    validate::user(user)?;
    validate::note(note)?;
    Ok((
        name.to_owned(),
        host,
        port,
        user.to_owned(),
        note.to_owned(),
    ))
}

/// An accepted host key line, as stored.
pub(crate) fn host_key_line(line: &str) -> Result<String, ApiError> {
    cm_ssh::HostKey::parse_openssh(line.trim())
        .map(|key| key.to_openssh())
        .map_err(|_| {
            ApiError::invalid_request("the host key is not an OpenSSH public key line")
                .with_param("field", "hostKey")
        })
}

fn later(previous: Timestamp) -> Timestamp {
    let now = Timestamp::now();
    if now > previous {
        now
    } else {
        previous
            .checked_add(SignedDuration::from_millis(1))
            .unwrap_or(now)
    }
}

fn name_error(error: ApiError, name: &str) -> ApiError {
    if error.code == ErrorCode::NameTaken {
        validate::name_taken(name)
    } else {
        error
    }
}

/// A plugin's list of accounts may only leave out some of those `allowed` now.
fn only_revokes(allowed: &[InstanceId], wanted: &[InstanceId]) -> Result<(), ApiError> {
    if wanted.iter().all(|account| allowed.contains(account)) {
        return Ok(());
    }
    Err(
        ApiError::invalid_request("only the person lets an account use an SSH server")
            .with_param("reason", "revokes_only")
            .with_param("field", "accounts"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugins_only_leave_accounts_out() {
        let (one, two, three) = (
            InstanceId::generate(),
            InstanceId::generate(),
            InstanceId::generate(),
        );
        let allowed = [one, two];
        for wanted in [&[][..], &[one][..], &[two, one][..]] {
            assert!(only_revokes(&allowed, wanted).is_ok(), "{wanted:?}");
        }
        for wanted in [&[three][..], &[one, three][..]] {
            let error = only_revokes(&allowed, wanted).unwrap_err();
            assert_eq!(error.param("reason"), Some("revokes_only"), "{wanted:?}");
        }
        assert!(only_revokes(&[], &[one]).is_err());
    }
}
