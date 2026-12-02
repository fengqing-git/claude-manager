//! Whose sign-in Claude Code works with (`docs/engines.md`): what an account's sign-ins are, which
//! one a session gets, and signing Claude Code in to one (`authorize`). The rule of which place
//! holds what is `cm_instance::SignIns::engines`; which engine a session takes is
//! `ClaudeEngines::resolve`. Both are used here and nowhere else.

pub(crate) mod authorize;
pub(crate) mod choice;
pub(crate) mod conversations;
pub(crate) mod launch;
pub(crate) mod places;
pub(crate) mod seen;
pub(crate) mod standing;
pub(crate) mod unverified;

pub(crate) use authorize::Authorizations;
pub(crate) use choice::{EngineUse, SessionEngine};
pub(crate) use places::Places;
pub(crate) use unverified::Unverified;
