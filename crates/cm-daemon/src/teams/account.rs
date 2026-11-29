//! What a deleted account means for the teams. Its assignments go with its row (the store's
//! references), its old tasks with it (`cm_store`'s deletion), and [`super::Teams::follow`]
//! reads the teams again once it is gone. A team still called after it gets that name first,
//! as words in the person's language, so it keeps one.

use cm_model::{InstanceId, Language};
use cm_proto::MAX_TEAM_NAME_CHARS;

use crate::daemon::Daemon;

pub(crate) async fn before_delete(daemon: &Daemon, account: InstanceId, account_name: &str) {
    let name = team_name(daemon.language(), account_name);
    let named = daemon
        .store
        .call(move |store| store.name_teams_of_account(account, &name))
        .await;
    match named {
        Ok(teams) if !teams.is_empty() => {
            tracing::info!(instance = %account, teams = teams.len(), "named the teams called after an account that goes");
            daemon.teams.reload(true).await;
        }
        Ok(_) => {}
        Err(error) => {
            tracing::warn!(instance = %account, code = %error.code, "could not name the teams called after an account");
        }
    }
}

/// «Work 的團隊», cut to fit a team name.
pub(crate) fn team_name(language: Language, account: &str) -> String {
    let suffix = match language {
        Language::ZhTw => " 的團隊",
        Language::ZhCn => " 的团队",
        Language::Ja => " のチーム",
        Language::En => "’s team",
    };
    let room = MAX_TEAM_NAME_CHARS - suffix.chars().count();
    let account: String = account.chars().take(room).collect();
    format!("{}{suffix}", account.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_a_team_after_its_account_in_every_language() {
        assert_eq!(team_name(Language::ZhTw, "Work"), "Work 的團隊");
        assert_eq!(team_name(Language::ZhCn, "Work"), "Work 的团队");
        assert_eq!(team_name(Language::Ja, "Work"), "Work のチーム");
        assert_eq!(team_name(Language::En, "Work"), "Work’s team");
        let long = team_name(Language::ZhTw, &"長".repeat(80));
        assert_eq!(long.chars().count(), MAX_TEAM_NAME_CHARS);
        assert!(long.ends_with(" 的團隊"));
    }
}
