//! Sharing a folder, asking before anyone gets more than what was asked for. Shared folders
//! never overlap, so a folder inside a shared one means sharing that whole folder, and a folder
//! around shared ones replaces them.

use std::io::IsTerminal;

use cm_proto::method;
use cm_proto::{AddFolder, ApiError, ErrorCode, FolderView};

use crate::app::{App, Failure, MANAGER_ERROR};
use crate::output::{home_relative, print_error, print_hint, quoted};
use crate::terminal::ScratchLines;

/// Shares `path` with `accounts`. In a terminal, broader sharing is offered and needs a yes,
/// asked in `scratch`; otherwise the command that would do it is shown instead.
pub(crate) async fn share(
    app: &mut App,
    path: String,
    accounts: Vec<String>,
    replace: bool,
    scratch: &mut ScratchLines,
) -> Result<FolderView, Failure> {
    let can_ask = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    let mut path = path;
    let mut replace = replace;
    loop {
        let added = app
            .call::<method::FolderAdd>(AddFolder {
                path: path.clone(),
                instances: accounts.clone(),
                replace,
            })
            .await;
        let error = match added {
            Ok(folder) => return Ok(folder),
            Err(Failure::Api(error)) => error,
            Err(other) => return Err(other),
        };
        let texts = app.texts();
        match error.code {
            ErrorCode::FolderInsideShared => {
                let folder = error.param("folder").unwrap_or_default().to_owned();
                let missing = error.param("accounts").unwrap_or_default().to_owned();
                if !can_ask {
                    let flags: Vec<String> = missing
                        .split(", ")
                        .map(|account| format!("--account {account}"))
                        .collect();
                    let manager = app.manager_command().await;
                    let hint = texts.format(
                        "share.inside_hint",
                        &[
                            ("manager", &manager),
                            ("folder", &quoted(&folder)),
                            ("accounts", &flags.join(" ")),
                        ],
                    );
                    return explain(app, &error, &hint);
                }
                let question = texts.format(
                    "share.inside_prompt",
                    &[
                        ("path", &home_relative(error.param("path").unwrap_or(&path))),
                        ("folder", &home_relative(&folder)),
                        ("accounts", &missing),
                    ],
                );
                ask(scratch, &question)?;
                path = folder;
            }
            ErrorCode::FolderContainsShared if !replace => {
                let folders = error.param("folders").unwrap_or_default().to_owned();
                if !can_ask {
                    return explain(app, &error, texts.get("share.replace_hint"));
                }
                let question = texts.format(
                    "share.replace_prompt",
                    &[
                        ("path", &home_relative(error.param("path").unwrap_or(&path))),
                        ("folders", &folders),
                    ],
                );
                ask(scratch, &question)?;
                replace = true;
            }
            _ => return Err(Failure::Api(error)),
        }
    }
}

/// A no (the default) leaves everything as it was.
fn ask(scratch: &mut ScratchLines, question: &str) -> Result<(), Failure> {
    let accepted = scratch
        .confirm(question, false)
        .map_err(|error| Failure::Message(error.to_string()))?;
    if accepted {
        Ok(())
    } else {
        Err(Failure::Exit(MANAGER_ERROR))
    }
}

fn explain(app: &App, error: &ApiError, hint: &str) -> Result<FolderView, Failure> {
    print_error(app.texts(), error);
    print_hint(hint);
    Err(Failure::Exit(MANAGER_ERROR))
}
