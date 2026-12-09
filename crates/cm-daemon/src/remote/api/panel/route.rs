//! Where a slash command lands when a phone sends it, as the computer's own app sorts them
//! (`apps/desktop/src/features/claudeChat/slashRoutes.ts`), by the table both read
//! (`super::super::slash`).

use cm_remote::api::SlashRoute;

/// The route of command `name` (without its `/`), as the computer checks it when it comes.
pub(super) fn route_of(name: &str) -> SlashRoute {
    super::super::slash::route_of(&name.to_ascii_lowercase())
}
