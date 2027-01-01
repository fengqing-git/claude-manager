//! The Google project agy works in, which it keeps for whoever is signed in (`project.sh`).

use cm_guest::GuestClient;

use super::script;
use super::sign_in::{failed, options};
use crate::error::Result;

/// A sum of what agy keeps of it. The name itself never leaves Linux.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgyProject(pub String);

/// `None` where agy keeps none.
pub(super) async fn kept(client: &GuestClient) -> Result<Option<AgyProject>> {
    let sum = run(client, "", "looking at agy's Google project").await?;
    Ok((!sum.is_empty()).then_some(AgyProject(sum)))
}

/// It goes only where it is still `was`.
pub(super) async fn forget(client: &GuestClient, was: &AgyProject) -> Result<()> {
    run(client, &was.0, "forgetting agy's Google project").await?;
    Ok(())
}

async fn run(client: &GuestClient, was: &str, action: &'static str) -> Result<String> {
    let output = client.run(&project_script(was), options()).await?;
    if !output.status.is_success() {
        return Err(failed(action, &output));
    }
    Ok(output.stdout_text().trim().to_owned())
}

pub(super) fn project_script(was: &str) -> String {
    script("project", &[("was", was)], include_str!("project.sh"))
}
