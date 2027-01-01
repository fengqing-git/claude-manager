//! Words for states and phases in the user's language.

use cm_model::Provider;
use cm_proto::catalog::describe;
use cm_proto::{
    ApiKeyAnswer, BootPhase, ClaudeEngineStanding, ClaudeSignInKind, CodexSetup, CodexSignIn,
    CodexStatus, ComponentId, ComponentState, DesktopSignIn, FolderState, InstanceState,
    InstanceStatus, InstanceView, Notice, NoticeCode, ProviderProblem, ProviderSetup,
    ProviderSignIn, RestoredFolderState, SshAccess, SshAccessState,
};

use crate::i18n::Texts;

pub(crate) fn state(texts: Texts, state: &InstanceState) -> String {
    match state {
        InstanceState::Stopped => texts.get("state.stopped").to_owned(),
        InstanceState::Starting { phase } => {
            texts.format("state.starting", &[("phase", &phase_label(texts, *phase))])
        }
        InstanceState::Running => texts.get("state.running").to_owned(),
        InstanceState::Stopping => texts.get("state.stopping").to_owned(),
        InstanceState::Failed { .. } => texts.get("state.failed").to_owned(),
        InstanceState::Moving { .. } => texts.get("state.moving").to_owned(),
        InstanceState::Deleting => texts.get("state.deleting").to_owned(),
    }
}

pub(crate) fn phase_label(texts: Texts, phase: BootPhase) -> &'static str {
    let key = match phase {
        BootPhase::WaitingForDownload => "phase.waiting_for_download",
        BootPhase::CheckingProxy => "phase.checking_proxy",
        BootPhase::PreparingDisk => "phase.preparing_disk",
        BootPhase::FirstTimeSetup => "phase.first_time_setup",
        BootPhase::StartingLinux => "phase.starting_linux",
        BootPhase::TidyingFirmware => "phase.tidying_firmware",
        BootPhase::WaitingForLinux => "phase.waiting_for_linux",
        BootPhase::ConnectingFolders => "phase.connecting_folders",
        BootPhase::Ready => "phase.ready",
    };
    texts.get(key)
}

/// Who is signed in to an account's Claude, or what it works with instead of an account; `None`
/// for nobody.
pub(crate) fn claude(texts: Texts, status: &InstanceStatus) -> Option<String> {
    let engines = status.engines.as_deref();
    let is_ready = engines.is_none_or(|engines| engines.cli.state == ClaudeEngineStanding::Ready);
    let key = match (
        engines.and_then(|engines| engines.cli.sign_in_kind),
        &status.signed_in_as,
    ) {
        (Some(ClaudeSignInKind::Api), _) => "sign_in.api",
        (Some(ClaudeSignInKind::Token), _) => "sign_in.token",
        (Some(ClaudeSignInKind::Unsure), _) => "sign_in.unsure",
        (None, Some(email)) => return Some(email.clone()),
        (None, None) if !is_ready => {
            let engines = engines?;
            // In the app's order; a key the person declined says more than what terminals read.
            let is_declined = engines.api_key == Some(ApiKeyAnswer::Refused);
            let terminal = engines.terminal_sign_in.filter(|_| !is_declined);
            match (terminal, engines.desktop_sign_in) {
                (Some(ClaudeSignInKind::Api), _) => "sign_in.terminal_api",
                (Some(ClaudeSignInKind::Token), _) => "sign_in.terminal_token",
                (_, Some(DesktopSignIn::Api)) => "sign_in.desktop_api",
                (_, Some(DesktopSignIn::Unsure) | None) => return None,
            }
        }
        (None, None) => return None,
    };
    Some(texts.get(key).to_owned())
}

/// Who is signed in to an account's Codex, or why nobody is.
pub(crate) fn codex(texts: Texts, codex: &CodexStatus) -> String {
    let key = match (&codex.sign_in, &codex.setup) {
        (
            CodexSignIn::SignedIn {
                email: Some(email), ..
            },
            _,
        ) => return email.clone(),
        (CodexSignIn::SignedIn { is_key: true, .. }, _) => "sign_in.api",
        (CodexSignIn::SignedIn { .. }, _) => "codex.signed_in",
        (CodexSignIn::SignedOut, _) => "codex.signed_out",
        (CodexSignIn::Ended { .. } | CodexSignIn::LeftBehind, _) => "codex.ended",
        (_, CodexSetup::Waiting) => "codex.waiting",
        (_, CodexSetup::Installing { .. }) => "codex.installing",
        (_, CodexSetup::Failed { .. }) => "codex.failed",
        (_, CodexSetup::Ready | CodexSetup::Unknown) => "codex.unsure",
    };
    texts.get(key).to_owned()
}

/// Who is signed in to an account's Antigravity, or why nobody can work with it; none where the
/// account does not have it.
pub(crate) fn antigravity(texts: Texts, view: &InstanceView) -> Option<String> {
    if !view.instance.has_antigravity {
        return None;
    }
    let status = view
        .status
        .providers
        .iter()
        .find(|status| status.provider == Provider::Antigravity);
    let key = match status {
        None => "codex.unsure",
        Some(status) => match (&status.problem, &status.sign_in, &status.setup) {
            (Some(ProviderProblem::Suspended { .. }), ..) => "antigravity.suspended",
            (Some(ProviderProblem::KeyRefused { .. }), ..) => "antigravity.key_refused",
            (Some(ProviderProblem::SettingsBroken { .. }), ..) => "antigravity.settings_broken",
            (
                _,
                ProviderSignIn::Account {
                    email: Some(email), ..
                },
                _,
            ) => return Some(email.clone()),
            (_, ProviderSignIn::Account { .. }, _) => "codex.signed_in",
            (_, ProviderSignIn::ApiKey { .. }, _) => "sign_in.api",
            (_, ProviderSignIn::SignedOut, _) => "codex.signed_out",
            (_, ProviderSignIn::Ended { .. } | ProviderSignIn::LeftBehind, _) => "codex.ended",
            (_, _, ProviderSetup::Waiting) => "codex.waiting",
            (_, _, ProviderSetup::Installing { .. }) => "codex.installing",
            (_, _, ProviderSetup::Failed { .. }) => "codex.failed",
            (_, _, ProviderSetup::Ready | ProviderSetup::Unknown) => "codex.unsure",
        },
    };
    Some(texts.get(key).to_owned())
}

pub(crate) fn folder_state(texts: Texts, state: FolderState) -> &'static str {
    texts.get(match state {
        FolderState::Ok => "folder.state.ok",
        FolderState::Missing => "folder.state.missing",
        FolderState::Changed => "folder.state.changed",
        FolderState::Inaccessible => "folder.state.inaccessible",
    })
}

pub(crate) fn restored_folder_state(texts: Texts, state: RestoredFolderState) -> &'static str {
    texts.get(match state {
        RestoredFolderState::Ok => "folder.state.ok",
        RestoredFolderState::Missing => "folder.state.missing",
        RestoredFolderState::Changed => "folder.state.changed",
        RestoredFolderState::Inaccessible => "folder.state.inaccessible",
        RestoredFolderState::Forbidden => "folder.state.forbidden",
    })
}

/// Whether `ssh` can reach the account, with the reason when it cannot.
pub(crate) fn ssh_state(texts: Texts, access: &SshAccess) -> String {
    let key = match access.state {
        SshAccessState::Disabled => "ssh.state.disabled",
        SshAccessState::Stopped => "ssh.state.stopped",
        SshAccessState::Ready => "ssh.state.ready",
        SshAccessState::Error => match &access.problem {
            Some(problem) => {
                let title = describe(problem, texts.language()).title;
                return texts.format("ssh.state.error_because", &[("problem", &title)]);
            }
            None => "ssh.state.error",
        },
    };
    texts.get(key).to_owned()
}

/// What a notice says; nothing of the browser that only versions up to 0.1.62 had.
pub(crate) fn notice(texts: Texts, notice: &Notice) -> Option<&'static str> {
    // A crew worker's quota holds new tasks only from a point of its own.
    let is_held = notice
        .params
        .get("holds")
        .is_some_and(|holds| holds == "true");
    // A crew member that is Codex has no terminal to wait in.
    let is_in_conversation = notice
        .params
        .get("place")
        .is_some_and(|place| place == "conversation");
    let key = match notice.code {
        NoticeCode::DaemonRecovered => "notice.daemon_recovered",
        NoticeCode::DaemonUpdated => "notice.daemon_updated",
        NoticeCode::DaemonStopping => "notice.daemon_stopping",
        NoticeCode::InstanceStopping => "notice.instance_stopping",
        NoticeCode::IdleStopped => "notice.idle_stopped",
        NoticeCode::SetupFailed => "notice.setup_failed",
        NoticeCode::GitConfigReverted => "notice.git_config_reverted",
        NoticeCode::GitHookQuarantined => "notice.git_hook_quarantined",
        NoticeCode::GitLinkQuarantined => "notice.git_link_quarantined",
        NoticeCode::GitGuardFailed => "notice.git_guard_failed",
        NoticeCode::GitGuardThrottled => "notice.git_guard_throttled",
        NoticeCode::AccessEnded => "notice.access_ended",
        NoticeCode::BrowserMemoryWarning
        | NoticeCode::BrowserMemoryPageStopped
        | NoticeCode::BrowserMemoryClosed => return None,
        NoticeCode::OpenFilesLow => "notice.open_files_low",
        NoticeCode::CrewQuotaNearlyFull if is_held => "notice.crew_quota_nearly_full",
        NoticeCode::CrewQuotaNearlyFull => "notice.crew_quota_high",
        NoticeCode::CrewAskDue => "notice.crew_ask_due",
        NoticeCode::CrewLeadNearlyFull => "notice.crew_lead_nearly_full",
        NoticeCode::CrewTerminalWaits if is_in_conversation => "notice.crew_conversation_waits",
        NoticeCode::CrewTerminalWaits => "notice.crew_terminal_waits",
        NoticeCode::DiskMoveUnfinished => "notice.disk_move_unfinished",
        NoticeCode::DiskLeftover => "notice.disk_leftover",
        NoticeCode::DiskLeftoverRemoved => "notice.disk_leftover_removed",
    };
    Some(texts.get(key))
}

pub(crate) fn component(texts: Texts, id: ComponentId) -> &'static str {
    texts.get(match id {
        ComponentId::Linux => "component.linux",
    })
}

pub(crate) fn component_state(texts: Texts, state: &ComponentState) -> String {
    match state {
        ComponentState::NotInstalled => texts.get("component.state.not_installed").to_owned(),
        ComponentState::Resolving => texts.get("component.state.resolving").to_owned(),
        ComponentState::Downloading {
            percent: Some(percent),
            received_mib,
            ..
        } => texts.format(
            "component.state.downloading",
            &[("percent", percent), ("received", received_mib)],
        ),
        ComponentState::Downloading { received_mib, .. } => texts.format(
            "component.state.downloading_size",
            &[("received", received_mib)],
        ),
        ComponentState::Extracting {
            percent: Some(percent),
        } => texts.format("component.state.extracting", &[("percent", percent)]),
        ComponentState::Extracting { percent: None } => {
            texts.format("component.state.extracting", &[("percent", &0)])
        }
        ComponentState::Installed => texts.get("component.state.installed").to_owned(),
        ComponentState::Failed { .. } => texts.get("component.state.failed").to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use cm_model::Language;

    use super::*;

    #[test]
    fn a_notice_of_the_browser_that_is_gone_says_nothing() {
        for &language in Language::ALL {
            let said = |code| notice(Texts::new(language), &Notice::new(code, None));
            for code in [
                NoticeCode::BrowserMemoryWarning,
                NoticeCode::BrowserMemoryPageStopped,
                NoticeCode::BrowserMemoryClosed,
            ] {
                assert_eq!(said(code), None, "{language} {code:?}");
            }
            let stopped = said(NoticeCode::IdleStopped).expect("words of its own");
            assert_ne!(stopped, "notice.idle_stopped", "{language}");
        }
    }
}
