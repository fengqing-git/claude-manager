use std::io::IsTerminal;
use std::path::Path;

use cm_proto::{
    AccountArchiveCreated, CreateAccountArchive, ErrorCode, OpenAccountArchive, method,
};

use crate::app::{App, Failure, MANAGER_ERROR};
use crate::cli::AccountArchiveCommand;
use crate::output::{print_error, print_hint};
use crate::terminal::confirm;

pub(crate) async fn run(app: &mut App, command: AccountArchiveCommand) -> Result<i32, Failure> {
    app.client().await?;
    match command {
        AccountArchiveCommand::Export {
            account,
            file,
            overwrite,
            without_worktrees,
        } => {
            let instance = super::accounts::get(app, &account).await?.instance;
            if instance.has_codex {
                print_hint(app.texts().get("archive.codex_sign_in"));
            }
            if instance.has_antigravity {
                print_hint(app.texts().get("archive.antigravity_sign_in"));
                print_hint(app.texts().get("archive.antigravity_added"));
                print_hint(app.texts().get("archive.antigravity_rules"));
            }
            let path = super::backup::backup_path(app.texts(), &file)?;
            let password = super::backup::new_password(app.texts()).await?;
            let request = CreateAccountArchive {
                instance_id: instance.id,
                path,
                password,
                overwrite,
                without_browser: false,
                without_codex_worktrees: without_worktrees,
                without_antigravity_worktrees: without_worktrees,
                with_antigravity_sign_in: false,
                operation: None,
            };
            print_json(&export(app, request).await?)?;
        }
        AccountArchiveCommand::Inspect { file } => {
            let request = open(app, &file).await?;
            let result = app.call::<method::AccountArchiveInspect>(request).await?;
            print_json(&result)?;
        }
        AccountArchiveCommand::Import { file, yes } => {
            if !yes && !can_ask() {
                return Err(Failure::Message(
                    app.texts().get("archive.needs_yes").to_owned(),
                ));
            }
            let request = open(app, &file).await?;
            let summary = app
                .call::<method::AccountArchiveInspect>(request.clone())
                .await?;
            print_json(&summary)?;
            if summary.has_codex {
                print_hint(app.texts().get("archive.codex_sign_in"));
            }
            if summary.has_antigravity {
                print_hint(app.texts().get("archive.antigravity_sign_in"));
            }
            if !yes
                && !confirm(app.texts().get("archive.import_prompt"), false)
                    .map_err(|error| Failure::Message(error.to_string()))?
            {
                return Err(Failure::Exit(MANAGER_ERROR));
            }
            let result = app.call::<method::AccountArchiveImport>(request).await?;
            print_json(&result)?;
        }
    }
    Ok(0)
}

/// Asks whether to go on when there are worktrees of Codex or Antigravity, which no copy has: of
/// each apart, as the daemon says how many there are of one at a time. That a sign-in goes along
/// is said, and asked where somebody can answer: a script gets the copy it always got.
async fn export(
    app: &mut App,
    mut request: CreateAccountArchive,
) -> Result<AccountArchiveCreated, Failure> {
    loop {
        let created = app
            .call::<method::AccountArchiveCreate>(request.clone())
            .await;
        let Err(Failure::Api(left_out)) = created else {
            return created;
        };
        let goes_without = match left_out.code {
            ErrorCode::CodexWorktreesLeftOut => &mut request.without_codex_worktrees,
            ErrorCode::ProviderWorktreesLeftOut => &mut request.without_antigravity_worktrees,
            ErrorCode::ProviderSignInGoesAlong => {
                print_error(app.texts(), &left_out);
                if can_ask() {
                    ask(app, "archive.goes_along_prompt")?;
                }
                request.with_antigravity_sign_in = true;
                continue;
            }
            _ => return Err(Failure::Api(left_out)),
        };
        print_error(app.texts(), &left_out);
        if !can_ask() {
            print_hint(app.texts().get("archive.worktrees_hint"));
            return Err(Failure::Exit(MANAGER_ERROR));
        }
        ask(app, "archive.worktrees_prompt")?;
        *goes_without = true;
    }
}

/// Ends the command unless the person is fine with it.
fn ask(app: &App, prompt: &str) -> Result<(), Failure> {
    let is_fine = confirm(app.texts().get(prompt), false)
        .map_err(|error| Failure::Message(error.to_string()))?;
    if is_fine {
        Ok(())
    } else {
        Err(Failure::Exit(MANAGER_ERROR))
    }
}

pub(super) fn can_ask() -> bool {
    std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
}

async fn open(app: &App, file: &Path) -> Result<OpenAccountArchive, Failure> {
    let path = super::backup::backup_path(app.texts(), file)?;
    let password = super::backup::ask(app.texts().get("backup.password")).await?;
    Ok(OpenAccountArchive {
        path,
        password,
        operation: None,
    })
}

fn print_json(value: &impl serde::Serialize) -> Result<(), Failure> {
    println!(
        "{}",
        serde_json::to_string_pretty(value).map_err(|error| Failure::Message(error.to_string()))?
    );
    Ok(())
}
