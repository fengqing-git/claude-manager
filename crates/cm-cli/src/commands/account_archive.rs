use std::io::IsTerminal;
use std::path::Path;

use cm_proto::{CreateAccountArchive, OpenAccountArchive, method};

use crate::app::{App, Failure, MANAGER_ERROR};
use crate::cli::AccountArchiveCommand;
use crate::terminal::confirm;

pub(crate) async fn run(app: &mut App, command: AccountArchiveCommand) -> Result<i32, Failure> {
    app.client().await?;
    match command {
        AccountArchiveCommand::Export {
            account,
            file,
            overwrite,
        } => {
            let instance = super::accounts::get(app, &account).await?.instance;
            let path = super::backup::backup_path(app.texts(), &file)?;
            let password = super::backup::new_password(app.texts()).await?;
            let result = app
                .call::<method::AccountArchiveCreate>(CreateAccountArchive {
                    instance_id: instance.id,
                    path,
                    password,
                    overwrite,
                    without_browser: false,
                    operation: None,
                })
                .await?;
            print_json(&result)?;
        }
        AccountArchiveCommand::Inspect { file } => {
            let request = open(app, &file).await?;
            let result = app.call::<method::AccountArchiveInspect>(request).await?;
            print_json(&result)?;
        }
        AccountArchiveCommand::Import { file, yes } => {
            if !yes && !(std::io::stdin().is_terminal() && std::io::stderr().is_terminal()) {
                return Err(Failure::Message(
                    app.texts().get("archive.needs_yes").to_owned(),
                ));
            }
            let request = open(app, &file).await?;
            let summary = app
                .call::<method::AccountArchiveInspect>(request.clone())
                .await?;
            print_json(&summary)?;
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
