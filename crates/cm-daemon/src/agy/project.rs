//! The Google project that agy keeps for whoever is signed in, and goes on with whoever signs in
//! next: somebody else must not work in it.

use cm_instance::AgyProject;
use cm_proto::{ApiError, ProviderSignIn};

use super::line::Line;

/// What agy kept as somebody began to sign in.
pub(super) struct Project {
    project: AgyProject,
    /// Whose it was, where that is known.
    email: Option<String>,
}

impl Project {
    /// `None` where agy keeps none.
    pub(super) async fn kept(line: &Line) -> Option<Self> {
        let project = match line.account.agy_project().await {
            Ok(project) => project?,
            Err(error) => {
                warn(line, &error);
                return None;
            }
        };
        let email = match line.known()?.seen.sign_in {
            ProviderSignIn::Account { email, .. } | ProviderSignIn::Ended { email } => email,
            _ => None,
        };
        Some(Self { project, email })
    }

    /// Now that `who` is signed in it goes, unless it is theirs: they are who was signed in
    /// before, or agy keeps another by now. When agy writes it is not known.
    pub(super) async fn forget_for(self, line: &Line, who: &ProviderSignIn) {
        let ProviderSignIn::Account { email, .. } = who else {
            return;
        };
        if self.email.is_some() && self.email == *email {
            return;
        }
        if let Err(error) = line.account.forget_agy_project(&self.project).await {
            // They are signed in all the same.
            warn(line, &error);
        }
    }
}

fn warn(line: &Line, error: &ApiError) {
    tracing::warn!(instance = %line.id, code = %error.code, "could not see to the Google project of an account's agy");
}
