//! A project still called after the account it came from keeps that name once the account goes,
//! as the app showed it.

use cm_model::{InstanceId, Language};
use cm_proto::MAX_CREW_NAME_CHARS;

use crate::crew::Crew;

impl Crew {
    /// `account`, called `name`, is about to go.
    pub(crate) async fn account_goes(&self, account: InstanceId, name: &str) {
        let name = project_name((self.language)(), name);
        let _writing = self.writing.lock().await;
        let named = self
            .store
            .call(move |store| store.name_crew_projects_of_account(account, &name))
            .await;
        let read = match named {
            Ok(0) => return,
            Ok(projects) => {
                tracing::info!(instance = %account, projects, "named the projects called after an account that goes");
                self.reload_projects().await
            }
            Err(error) => Err(error),
        };
        if let Err(error) = read {
            tracing::warn!(instance = %account, code = %error.code, "could not name the projects called after an account");
        }
    }
}

/// 「Work 的專案」, cut to fit a project's name.
fn project_name(language: Language, account: &str) -> String {
    let suffix = match language {
        Language::ZhTw => " 的專案",
        Language::ZhCn => " 的项目",
        Language::Ja => " のプロジェクト",
        Language::En => "’s project",
    };
    let room = MAX_CREW_NAME_CHARS - suffix.chars().count();
    let account: String = account.chars().take(room).collect();
    format!("{}{suffix}", account.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_a_project_after_its_account_in_every_language() {
        assert_eq!(project_name(Language::ZhTw, "Work"), "Work 的專案");
        assert_eq!(project_name(Language::ZhCn, "Work"), "Work 的项目");
        assert_eq!(project_name(Language::Ja, "Work"), "Work のプロジェクト");
        assert_eq!(project_name(Language::En, "Work"), "Work’s project");
        let long = project_name(Language::ZhTw, &"長".repeat(40));
        assert_eq!(long.chars().count(), MAX_CREW_NAME_CHARS);
        assert!(long.ends_with(" 的專案"));
    }
}
