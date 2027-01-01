//! Whose sign-in Claude Code works with (`docs/engines.md`): what an account's sign-ins are, which
//! one a session gets, signing Claude Code in to one (`authorize`), and asking about a sign-in of
//! Claude Desktop's (`offers`). The rule of which place holds what is
//! `cm_instance::SignIns::engines`; which engine a session takes is `ClaudeEngines::resolve`; what
//! stands of a reading Claude Code did not answer in time is `reading`; its first screens are
//! `first_start`. All are used here and nowhere else.

pub(crate) mod authorize;
pub(crate) mod choice;
pub(crate) mod conversations;
pub(crate) mod first_start;
pub(crate) mod launch;
pub(crate) mod offers;
pub(crate) mod places;
pub(crate) mod reading;
pub(crate) mod seen;
pub(crate) mod standing;
pub(crate) mod unverified;

pub(crate) use authorize::Authorizations;
pub(crate) use choice::{EngineUse, SessionEngine};
pub(crate) use first_start::FirstStart;
pub(crate) use offers::Offers;
pub(crate) use places::Places;
pub(crate) use reading::Reading;
pub(crate) use unverified::Unverified;
