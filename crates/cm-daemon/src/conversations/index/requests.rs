//! What `conversations.arrangeProjects` and `conversations.link` accept: bounded project paths
//! named once each, and Claude Code session ids for a link.

use std::collections::HashSet;

use cm_proto::{ApiError, MAX_ARRANGED_PROJECTS, MAX_PROJECT_PATH};

use super::super::labels::{checked_session, checked_title};

/// The person's order of project folders, as kept.
pub(super) fn checked_projects(projects: Vec<String>) -> Result<Vec<String>, ApiError> {
    if projects.len() > MAX_ARRANGED_PROJECTS {
        return Err(
            ApiError::invalid_request("too many project folders").with_param("projects", "tooMany")
        );
    }
    let mut seen = HashSet::new();
    for project in &projects {
        if project.len() > MAX_PROJECT_PATH {
            return Err(
                ApiError::invalid_request("a project folder's path is too long")
                    .with_param("projects", "tooLong"),
            );
        }
        if project.is_empty() || project.chars().any(char::is_control) {
            return Err(ApiError::invalid_request("not a project folder's path")
                .with_param("projects", "invalid"));
        }
        if !seen.insert(project.as_str()) {
            return Err(ApiError::invalid_request("a project folder is named twice")
                .with_param("projects", "duplicate"));
        }
    }
    Ok(projects)
}

/// A link as kept: both ids in Claude Code's spelling, never to itself, and the title it was
/// started with as conversation titles are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Link {
    pub(super) session: String,
    /// `None` takes it out from under any.
    pub(super) parent: Option<String>,
    pub(super) title: Option<String>,
}

pub(super) fn checked_link(
    session: String,
    parent: Option<String>,
    title: Option<String>,
) -> Result<Link, ApiError> {
    let session = checked_session(session)?;
    let parent = parent
        .map(|parent| {
            checked_session(parent).map_err(|_| {
                ApiError::invalid_request("not a conversation id").with_param("parent", "invalid")
            })
        })
        .transpose()?;
    if parent.as_deref() == Some(session.as_str()) {
        return Err(
            ApiError::invalid_request("a conversation can't be started from itself")
                .with_param("parent", "same"),
        );
    }
    let title = checked_title(title)?;
    Ok(Link {
        session,
        parent,
        title,
    })
}

#[cfg(test)]
mod tests {
    use cm_proto::MAX_CONVERSATION_TITLE;

    use super::*;

    const FIRST: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
    const SECOND: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";

    fn refused(projects: Vec<String>) -> String {
        checked_projects(projects)
            .unwrap_err()
            .param("projects")
            .unwrap()
            .to_owned()
    }

    #[test]
    fn an_order_names_each_folder_once_within_the_limits() {
        let order = vec!["/Users/me/b".to_owned(), r"C:\Users\me\a".to_owned()];
        assert_eq!(checked_projects(order.clone()).unwrap(), order);
        assert!(checked_projects(Vec::new()).unwrap().is_empty());
        let many: Vec<String> = (0..=MAX_ARRANGED_PROJECTS)
            .map(|n| format!("/p{n}"))
            .collect();
        assert_eq!(refused(many), "tooMany");
        assert_eq!(refused(vec!["/".repeat(MAX_PROJECT_PATH + 1)]), "tooLong");
        assert!(checked_projects(vec!["/".repeat(MAX_PROJECT_PATH)]).is_ok());
        assert_eq!(refused(vec![String::new()]), "invalid");
        assert_eq!(refused(vec!["/a\nb".into()]), "invalid");
        assert_eq!(refused(vec!["/a".into(), "/a".into()]), "duplicate");
    }

    #[test]
    fn a_link_joins_two_session_ids() {
        let link = checked_link(
            FIRST.to_ascii_uppercase(),
            Some(SECOND.into()),
            Some("  Review the login  ".into()),
        )
        .unwrap();
        assert_eq!(
            link,
            Link {
                session: FIRST.into(),
                parent: Some(SECOND.into()),
                title: Some("Review the login".into()),
            }
        );
        let forget = checked_link(FIRST.into(), None, None).unwrap();
        assert_eq!(forget.parent, None);

        let param = |error: ApiError, name: &str| error.param(name).map(str::to_owned);
        assert_eq!(
            param(
                checked_link("../x".into(), None, None).unwrap_err(),
                "session"
            ),
            Some("invalid".into())
        );
        assert_eq!(
            param(
                checked_link(FIRST.into(), Some("x".into()), None).unwrap_err(),
                "parent"
            ),
            Some("invalid".into())
        );
        assert_eq!(
            param(
                checked_link(FIRST.into(), Some(FIRST.to_ascii_uppercase()), None).unwrap_err(),
                "parent"
            ),
            Some("same".into())
        );
        let long = "字".repeat(MAX_CONVERSATION_TITLE + 1);
        assert_eq!(
            param(
                checked_link(FIRST.into(), Some(SECOND.into()), Some(long)).unwrap_err(),
                "title"
            ),
            Some("tooLong".into())
        );
    }
}
