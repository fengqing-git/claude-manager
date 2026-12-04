//! Keeping up with the server: the profile, announcements, and the accounts this computer
//! has (design §3.5). Accounts are created here first, even offline; every sync registers
//! the ones the server lacks (new ones, restored or imported ones, and those made before
//! signing in) and gives it the names it has wrong. Renames and deletes are queued and sent
//! with the next sync when the server can't be reached at once.

use cm_model::InstanceId;
use cm_proto::{Announcement, ErrorCode};

use super::client::Call;
use super::service::{Remote, is_unasked, is_unreachable};
use super::wire::{AccountCreated, AccountList, AccountRename, AccountRenamed, Me, NewAccount};

/// The most accounts one sync registers; the rest wait for the next one.
const MAX_REGISTERED: usize = 200;

impl Remote {
    /// Everything at once: pending account changes, the profile, the accounts, the
    /// announcements, the picture. Returns whether the server answered.
    pub(super) async fn sync(&self) -> bool {
        if !self.is_signed_in() {
            self.announcements().await;
            self.publish();
            return true;
        }
        self.flush_outbox().await;
        let me = self.authed::<Me>(Call::get("/v1/me")).await;
        let reached = match me {
            Ok(me) => {
                self.update_me(me);
                true
            }
            Err(error) => !is_unasked(&error),
        };
        // After the profile, which renewed the sign-in: some are only for whom it names.
        self.announcements().await;
        if reached && self.is_signed_in() {
            self.register_accounts().await;
            self.fetch_avatar().await;
        }
        self.publish();
        reached
    }

    /// The profile alone, between syncs: switches staff turn in the console, such as the team
    /// browser, reach the app within minutes.
    pub(super) async fn refresh_profile(&self) {
        if !self.is_signed_in() {
            return;
        }
        if let Ok(me) = self.authed::<Me>(Call::get("/v1/me")).await {
            self.update_me(me);
        }
        self.publish();
    }

    /// Registers the accounts this computer has and the server lacks, and queues a rename for
    /// those it knows under another name. Registering an id again changes nothing, so a
    /// sync cut short only leaves work for the next one.
    async fn register_accounts(&self) {
        let listed = match self.authed::<AccountList>(Call::get("/v1/accounts")).await {
            Ok(listed) => listed.accounts,
            Err(error) => {
                if !is_unasked(&error) {
                    tracing::info!(code = %error.code, "could not list the accounts the server has");
                }
                return;
            }
        };
        let mut local = match self.store.call(|store| store.list_instances()).await {
            Ok(local) => local,
            Err(error) => {
                tracing::warn!(code = %error.code, "could not list this computer's accounts");
                return;
            }
        };
        local.sort_by_key(|instance| instance.slot);
        let mut registered = 0;
        let mut is_renamed = false;
        for instance in &local {
            let id = instance.id.to_string();
            let name = instance.name.as_str();
            match listed.iter().find(|account| account.id == id) {
                Some(account) if account.name != name => {
                    self.queue_rename(instance.id, name);
                    is_renamed = true;
                }
                Some(_) => {}
                None if registered < MAX_REGISTERED => {
                    registered += 1;
                    if !self.register_account(&id, name).await {
                        return;
                    }
                }
                None => {}
            }
        }
        if is_renamed {
            self.flush_outbox().await;
        }
    }

    /// Registers one account; `false` when the server can't be asked now, so the rest wait.
    async fn register_account(&self, id: &str, name: &str) -> bool {
        let request = NewAccount {
            id: id.to_owned(),
            name: name.to_owned(),
        };
        match self
            .authed::<AccountCreated>(Call::post("/v1/accounts", &request))
            .await
        {
            Ok(created) if created.account.id == request.id => {
                tracing::info!(instance = %id, "registered an account with the server");
                true
            }
            Ok(_) => {
                tracing::warn!(instance = %id, "the server registered another account");
                true
            }
            Err(error) if is_unasked(&error) || error.code == ErrorCode::AuthRequired => false,
            // The id belongs to someone else (a copy made under another sign-in), or an older
            // server's limits; it is tried again with the next sync.
            Err(error) => {
                tracing::info!(instance = %id, code = %error.code, "the server did not register an account");
                true
            }
        }
    }

    /// Tells the server about a new name, now or with the next sync.
    pub(super) async fn rename_account(&self, id: InstanceId, name: &str) {
        if !self.is_signed_in() {
            return;
        }
        self.queue_rename(id, name);
        self.flush_outbox().await;
    }

    fn queue_rename(&self, id: InstanceId, name: &str) {
        let mut inner = self.lock();
        inner.outbox.renames.insert(id.to_string(), name.to_owned());
        self.save_locked(&inner);
    }

    /// Tells the server an account is gone, now or with the next sync.
    pub(super) async fn remove_account(&self, id: InstanceId) {
        if !self.is_signed_in() {
            return;
        }
        {
            let mut inner = self.lock();
            let id = id.to_string();
            inner.outbox.renames.remove(&id);
            inner.outbox.deletes.insert(id);
            self.save_locked(&inner);
        }
        self.flush_outbox().await;
        self.publish();
    }

    /// Sends the account changes the server hasn't heard about, stopping at the first one it
    /// can't be reached for.
    async fn flush_outbox(&self) {
        let outbox = self.lock().outbox.clone();
        for id in &outbox.deletes {
            let result = self
                .authed_answer(Call::delete(format!("/v1/accounts/{id}")))
                .await;
            match result {
                Ok(_) => {}
                Err(error) if is_unasked(&error) || error.code == ErrorCode::AuthRequired => {
                    return;
                }
                Err(error) if error.code != ErrorCode::NotFound => {
                    tracing::warn!(code = %error.code, "the account server did not remove an account");
                }
                Err(_) => {}
            }
            self.done(|outbox| {
                outbox.deletes.remove(id);
            });
        }
        for (id, name) in &outbox.renames {
            let call = Call::patch(
                format!("/v1/accounts/{id}"),
                &AccountRename { name: name.clone() },
            );
            match self.authed::<AccountRenamed>(call).await {
                Ok(_) => {}
                Err(error) if is_unasked(&error) || error.code == ErrorCode::AuthRequired => {
                    return;
                }
                Err(error) if error.code != ErrorCode::NotFound => {
                    tracing::warn!(code = %error.code, "the account server did not rename an account");
                }
                Err(_) => {}
            }
            self.done(|outbox| {
                if outbox.renames.get(id) == Some(name) {
                    outbox.renames.remove(id);
                }
            });
        }
    }

    fn done(&self, change: impl FnOnce(&mut super::sealed::Outbox)) {
        let mut inner = self.lock();
        change(&mut inner.outbox);
        self.save_locked(&inner);
    }

    pub(super) async fn announcements(&self) {
        let token = self.current_access().await;
        let fetched = self
            .public::<Vec<Announcement>>(
                Call::get("/v1/announcements"),
                token.as_deref().map(String::as_str),
            )
            .await;
        match fetched {
            Ok(announcements) => self.lock().announcements = announcements,
            Err(error) if !is_unreachable(&error) => {
                tracing::info!(code = %error.code, "could not fetch announcements");
            }
            Err(_) => {}
        }
    }
}
