//! Whose agents a client can name, as its hello said (`Hello::knows_providers`). A window may be
//! older than the daemon: a list with one entry that names an agent it does not know would not
//! read at all, so it is given the others. Nor would a failure whose code came with that agent:
//! such a window waits for ever for the answer, so it is told one it knows.

use cm_model::Provider;
use cm_proto::{
    ApiError, ConversationIndex, DeskNotice, DeskNotices, ErrorCode, Event, Hello, Response,
    ResponseBody,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ClientKnows([bool; Provider::ALL.len()]);

impl ClientKnows {
    pub(crate) const ALL: Self = Self([true; Provider::ALL.len()]);

    pub(crate) fn of(hello: &Hello) -> Self {
        Self(Provider::ALL.map(|provider| hello.knows_providers.contains(&provider)))
    }

    pub(crate) fn has(self, provider: Provider) -> bool {
        let mut each = Provider::ALL.into_iter().zip(self.0);
        each.any(|(known, is_known)| is_known && known == provider)
    }

    pub(crate) fn index(self, mut index: ConversationIndex) -> ConversationIndex {
        index
            .conversations
            .retain(|conversation| self.has(conversation.provider));
        index
    }

    pub(crate) fn notices(self, mut listed: DeskNotices) -> DeskNotices {
        let is_known = |notice: &DeskNotice| notice.providers().all(|provider| self.has(provider));
        listed.notices.retain(is_known);
        listed
    }

    /// `None` for one that is about such an agent alone.
    pub(crate) fn event(self, event: Event) -> Option<Event> {
        match event {
            Event::ChatHostChanged(host) if !self.has(host.provider) => None,
            Event::DeskNoticesChanged(listed) => {
                Some(Event::DeskNoticesChanged(Box::new(self.notices(*listed))))
            }
            event => Some(event),
        }
    }

    /// The answer to a request, which every connection sends through here.
    pub(crate) fn response(self, response: Response) -> Response {
        let body = match response.body {
            ResponseBody::Error(error) => ResponseBody::Error(self.error(error)),
            result @ ResponseBody::Result(_) => result,
        };
        Response { body, ..response }
    }

    /// `error` as the client can read it: what it says stays, for the log and whoever reads on.
    /// Every code that came with Antigravity or later has its older one here.
    pub(crate) fn error(self, error: ApiError) -> ApiError {
        if self.has(Provider::Antigravity) {
            return error;
        }
        let code = match error.code {
            ErrorCode::ProviderWorktreesLeftOut
            | ErrorCode::ProviderSignInInKeyring
            | ErrorCode::ProviderSignInGoesAlong => ErrorCode::AccountArchiveUnsupported,
            // Its words ask the person to update the app, which is what helps.
            ErrorCode::ProviderNotInstalled
            | ErrorCode::ProviderSignedOut
            | ErrorCode::ProviderKeyRefused
            | ErrorCode::ProviderSuspended
            | ErrorCode::ProviderQuotaReached
            | ErrorCode::ProviderSettingsBroken
            | ErrorCode::ProviderFailed
            | ErrorCode::ProviderSignInFailed
            | ErrorCode::ProviderSignInTimedOut
            | ErrorCode::ProviderNotRemoved
            | ErrorCode::ProviderFolderNotTrusted
            | ErrorCode::ProviderConversationMissing => ErrorCode::Unavailable,
            code => code,
        };
        ApiError { code, ..error }
    }

    /// Refuses what is with an agent the client does not know: it could read nothing of it.
    pub(crate) fn require(self, provider: Provider) -> Result<(), ApiError> {
        if self.has(provider) {
            return Ok(());
        }
        Err(ApiError::new(
            ErrorCode::Unavailable,
            format!("this version of the app does not know {}", provider.name()),
        ))
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::ClientKind;
    use pretty_assertions::assert_eq;
    use serde_json::{Value, json};

    use super::*;

    const ACCOUNT: &str = "11111111-2222-4333-8444-555555555555";
    const AT: &str = "2026-12-01T08:00:00Z";
    /// Every code of 0.1.73, the last version before Antigravity, as it was released.
    const CODES_BEFORE_ANTIGRAVITY: &str = "
        invalid_request not_found busy internal cancelled disconnected incompatible_version
        invalid_name name_taken invalid_host invalid_port invalid_resources invalid_timezone
        invalid_locale invalid_claude_version claude_version_too_old confirmation_mismatch
        proxy_unreachable proxy_auth_failed proxy_rejected proxy_timeout proxy_in_use
        proxy_not_set proxy_managed proxy_link_invalid proxy_core_failed
        proxy_front_unreachable proxy_exit_unreachable proxy_exit_no_internet
        proxy_front_invalid proxy_location_unknown virtualization_unavailable
        vm_start_failed vm_crashed guest_unreachable timezone_not_set not_enough_disk
        disk_missing disk_location_unusable disk_move_failed disk_move_in_progress
        instance_not_running claude_not_installed claude_version_unavailable
        claude_version_switch_failed component_missing download_failed checksum_mismatch
        folder_not_shared folder_missing folder_changed folder_forbidden
        folder_replaces_linux folder_access_denied not_a_directory too_many_folders
        folder_inside_shared folder_contains_shared workspace_overlaps_shared
        shortcut_conflict shortcut_dir_not_on_path shortcut_dir_not_writable
        shell_config_not_writable keychain_denied keychain_failed login_expired
        engine_not_authorized engine_signed_out engine_sign_in_ended login_callback_failed
        gui_unavailable backup_wrong_password backup_corrupt backup_unsupported_version
        backup_password_too_short backup_file_exists account_archive_conflict
        account_archive_unsupported account_archive_source_changed account_copy_restricted
        codex_worktrees_left_out codex_sign_in_in_keyring file_in_use file_name_invalid
        file_too_large browser_core_damaged auth_required server_unreachable email_taken
        email_not_registered email_code_invalid email_code_expired rate_limited
        turnstile_failed user_banned avatar_invalid update_required update_invalid
        update_failed update_location_read_only app_move_failed exit_ip_unavailable
        folder_unresponsive guard_file_changed guard_not_restorable instructions_changed
        instructions_unsupported instructions_too_large ssh_access_disabled
        ssh_config_not_writable ssh_alias_conflict ssh_client_missing ssh_host_key_unknown
        ssh_host_key_changed ssh_auth_failed ssh_connect_failed ssh_key_invalid
        ssh_key_passphrase_required ssh_key_install_failed ssh_server_in_use
        ssh_server_name_invalid feedback_too_large conversation_in_use conflict
        phone_limit_reached presence_cancelled presence_failed presence_timed_out
        phone_remote_off desktop_install_failed desktop_unsupported desktop_keyring_failed
        unavailable store_closed muted store_suspended plugin_unavailable plugin_maintenance
        plugin_not_installed plugin_package_invalid plugin_blocked plugin_needs_newer_app
        plugin_unsupported plugin_start_failed not_developer developer_mode_off
        presence_unavailable folder_not_trusted application_pending already_developer
        developer_suspended too_many_keys voice_not_configured voice_auth_failed
        voice_quota_exceeded voice_unreachable voice_timeout voice_no_speech
        voice_service_failed voice_too_long voice_models_unsupported
        voice_resource_not_granted chat_limit_reached conversations_not_mounted
        provider_missing codex_not_installed codex_server_failed codex_signed_out
        codex_settings_broken codex_sign_in_timed_out codex_device_code_off
        codex_not_removed claude_not_removed codex_conversation_archived
        codex_conversation_missing worktree_failed
    ";

    fn older() -> ClientKnows {
        let hello = json!({"protocol": 4, "client": "gui", "version": "0.1.73"});
        ClientKnows::of(&serde_json::from_value(hello).unwrap())
    }

    fn known(knows: ClientKnows) -> Vec<Provider> {
        let mut all = Provider::ALL.to_vec();
        all.retain(|provider| knows.has(*provider));
        all
    }

    #[test]
    fn a_client_knows_whom_its_hello_names() {
        let now = ClientKnows::of(&Hello::new(ClientKind::Gui));
        assert_eq!(now, ClientKnows::ALL);
        assert_eq!(known(now), Provider::ALL);
        assert_eq!(known(older()), [Provider::Claude, Provider::Codex]);
    }

    #[test]
    fn an_older_window_gets_an_index_without_the_conversations_it_cannot_read() {
        let conversation = |provider: &str| {
            json!({
                "session": provider, "provider": provider, "project": "/app", "cwd": "/app",
                "isTitleCustom": false, "isPasteOnly": false, "updatedAt": AT, "isOpen": false,
            })
        };
        let conversations = ["claude", "antigravity", "codex"].map(conversation);
        let whole: ConversationIndex = serde_json::from_value(json!({
            "instance": ACCOUNT, "source": "live", "projects": [], "readAt": AT,
            "isArranged": false, "isPartial": false, "conversations": conversations,
        }))
        .unwrap();
        assert_eq!(ClientKnows::ALL.index(whole.clone()), whole);
        let left = older().index(whole).conversations.into_iter();
        let left: Vec<_> = left.map(|conversation| conversation.session).collect();
        assert_eq!(left, ["claude", "codex"]);
    }

    #[test]
    fn an_older_window_gets_the_notices_without_those_it_cannot_read() {
        let notice = |id: &str, body: Value, opens: Value| {
            json!({
                "id": id, "group": "failed", "at": AT,
                "brief": {"who": "Work", "what": "Sign in again"}, "body": body, "opens": opens,
            })
        };
        let app = || json!({"kind": "app"});
        let listed: DeskNotices = serde_json::from_value(json!({
            "epoch": "e", "revision": 7, "more": 2,
            "notices": [
                notice("n1", json!({"kind": "signInNeeded", "provider": "codex"}), app()),
                notice("n2", json!({"kind": "signInNeeded", "provider": "antigravity"}), app()),
                notice("n3", json!({"kind": "chatFailed"}), app()),
                notice(
                    "n4",
                    json!({"kind": "quotaReached", "provider": "antigravity",
                           "window": "gemini_weekly", "until": AT}),
                    app(),
                ),
                notice(
                    "n5",
                    json!({"kind": "hidden"}),
                    json!({"kind": "account", "instance": ACCOUNT, "provider": "antigravity"}),
                ),
                notice(
                    "n6",
                    json!({"kind": "providerStopped", "provider": "antigravity",
                           "problem": "suspended"}),
                    app(),
                ),
            ],
        }))
        .unwrap();
        let changed = Event::DeskNoticesChanged(Box::new(listed.clone()));
        assert_eq!(
            ClientKnows::ALL.event(changed.clone()),
            Some(changed.clone())
        );
        let Some(Event::DeskNoticesChanged(told)) = older().event(changed) else {
            panic!("the others are told");
        };
        assert_eq!(*told, older().notices(listed));
        let left: Vec<_> = told.notices.iter().map(|notice| &*notice.id).collect();
        assert_eq!(left, ["n1", "n3"]);
        assert_eq!((told.revision, told.more), (7, 2));
    }

    /// A code added from here on belongs in `ClientKnows::error`, where this finds it missing.
    #[test]
    fn an_older_window_is_told_no_code_it_cannot_read() {
        let known: Vec<_> = CODES_BEFORE_ANTIGRAVITY.split_whitespace().collect();
        assert_eq!(known.len(), 176);
        for code in ErrorCode::ALL {
            let error = ApiError::new(*code, "why").with_param("provider", "Antigravity");
            assert_eq!(ClientKnows::ALL.error(error.clone()), error);
            let told = older().error(error.clone());
            assert!(known.contains(&told.code.as_str()), "{code}: {told:?}");
            if known.contains(&code.as_str()) {
                assert_eq!(told, error, "it knows that one");
            }
            assert_eq!((told.message, told.params), (error.message, error.params));
        }
    }

    #[test]
    fn what_an_older_window_is_told_instead_says_what_to_do() {
        let told = |code| older().error(ApiError::new(code, "why")).code;
        let of_a_copy = [
            ErrorCode::ProviderWorktreesLeftOut,
            ErrorCode::ProviderSignInInKeyring,
            ErrorCode::ProviderSignInGoesAlong,
        ];
        assert_eq!(
            of_a_copy.map(told),
            [ErrorCode::AccountArchiveUnsupported; 3]
        );
        let refused = older().require(Provider::Antigravity).unwrap_err();
        for code in [
            ErrorCode::ProviderNotInstalled,
            ErrorCode::ProviderFailed,
            ErrorCode::ProviderConversationMissing,
        ] {
            assert_eq!(told(code), refused.code, "to update the app");
        }
        for provider in [Provider::Claude, Provider::Codex] {
            assert_eq!(older().require(provider), Ok(()));
        }
        assert_eq!(ClientKnows::ALL.require(Provider::Antigravity), Ok(()));
    }

    #[test]
    fn an_answer_keeps_its_request_and_what_it_found() {
        let found = Response::new(7, Ok(json!({"providers": ["antigravity"]})));
        assert_eq!(older().response(found.clone()), found);
        let failed = Response::new(8, Err(ApiError::new(ErrorCode::ProviderFailed, "why")));
        assert_eq!(ClientKnows::ALL.response(failed.clone()), failed);
        let told = older().response(failed);
        assert_eq!(told.id, 8);
        let expected = ApiError::new(ErrorCode::Unavailable, "why");
        assert_eq!(told.into_result(), Err(expected));
    }
}
