//! What a conversation hears of the account it works with goes to whoever keeps the account.

use cm_chat::agy::AgyNews;
use cm_proto::ProviderProblem;
use cm_proto::chat::Timestamp;

use super::runner::AgyRunner;
use crate::providers::accounts::ProviderNews;

impl AgyRunner {
    /// A key or a sign-in that was changed meanwhile is not to blame for what the program heard as
    /// it worked with the one before.
    pub(super) fn tell_news(&self, news: AgyNews) {
        let is_of_sign_in = matches!(news, AgyNews::KeyRefused { .. } | AgyNews::SignedOut);
        if is_of_sign_in && self.is_outdated() {
            return;
        }
        if let Some(news) = told(news) {
            self.around.accounts.heard(self.host.instance, news);
        }
    }
}

/// None for what is read of the account itself: a used-up quota.
fn told(news: AgyNews) -> Option<ProviderNews> {
    let at = Timestamp::now();
    Some(match news {
        AgyNews::Suspended { words, appeal_page } => {
            ProviderNews::Problem(ProviderProblem::Suspended {
                words,
                appeal_page,
                at,
            })
        }
        AgyNews::KeyRefused { words } => {
            ProviderNews::Problem(ProviderProblem::KeyRefused { words, at })
        }
        AgyNews::QuotaReached { .. } => return None,
        AgyNews::SignedOut => ProviderNews::SignedOut,
        AgyNews::Worked => ProviderNews::Worked,
        AgyNews::Models {
            models,
            default_model,
        } => ProviderNews::Models {
            models,
            default_model,
        },
    })
}
