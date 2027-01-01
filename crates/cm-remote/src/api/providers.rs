//! An account's agents as a phone sees them, for those that have no fields of their own: Claude's
//! is `hasClaude` and the account's own fields, Codex's is `codex` ([`super::codex`]), and neither
//! is ever in these lists. A phone is told only of those it knows ([`KnownProviders`]), and of no
//! account that has none of them.

use cm_chat_proto::Provider;
use serde::{Deserialize, Serialize};

use super::accounts::{AccountIdentity, AccountSummary};
use super::computer::Account;
use super::known::KnownProviders;
use super::quota::AccountQuota;

/// Whether one can be talked to, as last seen: said while the account's Linux is stopped too. The
/// provider's own words, and the address a key goes to, stay on the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProviderStanding {
    /// It waits to be installed, is being installed, or is being removed.
    SettingUp,
    /// Somebody is signed in, or a key is kept.
    Ready,
    /// It is there, and who is signed in was not read yet.
    Unread,
    SignedOut,
    /// The sign-in is over: it needs a new one.
    SignInEnded,
    KeyRefused,
    /// It could not be installed, or it does not start.
    Failed,
    /// The provider switched it off for whoever is signed in.
    Suspended,
    #[default]
    #[serde(other)]
    Unknown,
}

/// One of an account's agents, where the accounts are only named.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountProvider {
    pub provider: Provider,
    #[serde(default, deserialize_with = "super::lenient::or_unknown")]
    pub standing: ProviderStanding,
}

/// One of an account's agents in the overview.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSummary {
    pub provider: Provider,
    #[serde(default, deserialize_with = "super::lenient::or_unknown")]
    pub standing: ProviderStanding,
    /// Whose sign-in it is, masked as [`AccountSummary::identity`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<AccountIdentity>,
    /// The plan in the provider's own word. None with `isKey`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    /// It works with an API key, which has no address, plan or usage to show.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_key: bool,
    /// Its windows, by names that begin with [`ANTIGRAVITY_WINDOW`](super::ANTIGRAVITY_WINDOW).
    #[serde(default)]
    pub quota: AccountQuota,
}

/// Whether a phone hears of an account at all. One whose state was not read yet may show nobody;
/// a phone that knows Codex heard of those before there were others, and still does.
fn is_told(
    known: KnownProviders,
    has_claude: bool,
    has_codex: bool,
    mut others: impl ExactSizeIterator<Item = Provider>,
) -> bool {
    let shows_nobody = others.len() == 0;
    has_claude
        || (known.has(Provider::Codex) && (has_codex || shows_nobody))
        || others.any(|provider| known.has(provider))
}

impl Account {
    /// Whether a phone that knows `known` hears of it at all.
    pub fn is_told_to(&self, known: KnownProviders) -> bool {
        let others = self.providers.iter().map(|one| one.provider);
        is_told(known, self.has_claude, self.codex.is_some(), others)
    }

    /// As a phone that knows `known` is told of it; `None` for one it is not told of at all.
    pub fn told_to(mut self, known: KnownProviders) -> Option<Self> {
        if !self.is_told_to(known) {
            return None;
        }
        self.codex = self.codex.filter(|_| known.has(Provider::Codex));
        self.providers.retain(|one| known.has(one.provider));
        Some(self)
    }
}

impl AccountSummary {
    /// As a phone that knows `known` is told of it; `None` for one it is not told of at all.
    pub fn told_to(mut self, known: KnownProviders) -> Option<Self> {
        let others = self.providers.iter().map(|one| one.provider);
        if !is_told(known, self.has_claude, self.codex.is_some(), others) {
            return None;
        }
        self.codex = self.codex.filter(|_| known.has(Provider::Codex));
        self.providers.retain(|one| known.has(one.provider));
        Some(self)
    }
}
