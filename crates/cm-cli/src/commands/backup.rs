//! `cm backup`: save the settings to a file encrypted with a password, see what a backup
//! holds, or restore one. Passwords are asked for without showing them; without a terminal,
//! each is read as one line from standard input.

use std::io::IsTerminal;
use std::path::Path;

use cm_model::{BackupPassword, BackupPasswordProblem, ValidationError};
use cm_proto::method;
use cm_proto::{ApiError, BackupSummary, CreateBackup, ErrorCode, OpenBackup};
use secrecy::ExposeSecret;

use super::backup_report::{print_report, print_summary};
use crate::app::{App, Failure, MANAGER_ERROR};
use crate::cli::BackupCommand;
use crate::i18n::Texts;
use crate::output::{home_relative, print_error, print_hint, print_problem};
use crate::terminal::{confirm, read_secret};

/// How many times a mistyped password may be typed again in a terminal.
const ATTEMPTS: usize = 3;
/// Exit status after Ctrl-C at a prompt.
const INTERRUPTED: i32 = 130;

pub(crate) async fn run(app: &mut App, command: BackupCommand) -> Result<i32, Failure> {
    match command {
        BackupCommand::Create { file, overwrite } => create(app, &file, overwrite).await,
        BackupCommand::Inspect { file } => inspect(app, &file).await,
        BackupCommand::Restore { file, yes } => restore(app, &file, yes).await,
    }
}

async fn create(app: &mut App, file: &Path, overwrite: bool) -> Result<i32, Failure> {
    // Connecting first gives the prompts the language the user picked.
    app.client().await?;
    let texts = app.texts();
    let path = backup_path(texts, file)?;
    if !overwrite && std::fs::symlink_metadata(&path).is_ok() {
        // Saves typing a password twice for nothing; the daemon checks again.
        return Err(file_exists(texts, &path));
    }
    let password = new_password(texts).await?;
    let request = CreateBackup {
        path: path.clone(),
        password,
        overwrite,
    };
    let created = match app.call::<method::BackupCreate>(request).await {
        Err(Failure::Api(error)) if error.code == ErrorCode::BackupFileExists => {
            return Err(file_exists(texts, &path));
        }
        other => other?,
    };
    println!(
        "{}",
        texts.format("backup.created", &[("path", &home_relative(&created.path))])
    );
    print_summary(texts, &created.summary);
    Ok(0)
}

async fn inspect(app: &mut App, file: &Path) -> Result<i32, Failure> {
    app.client().await?;
    let texts = app.texts();
    let path = backup_path(texts, file)?;
    let (_, summary) = open(app, &path).await?;
    print_summary(texts, &summary);
    Ok(0)
}

async fn restore(app: &mut App, file: &Path, yes: bool) -> Result<i32, Failure> {
    app.client().await?;
    let texts = app.texts();
    let path = backup_path(texts, file)?;
    let can_ask = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    if !yes && !can_ask {
        return Err(Failure::Message(texts.get("backup.needs_yes").to_owned()));
    }
    let (password, summary) = open(app, &path).await?;
    print_summary(texts, &summary);
    if !yes {
        let accepted = confirm(texts.get("backup.restore_prompt"), false)
            .map_err(|error| Failure::Message(error.to_string()))?;
        if !accepted {
            return Err(Failure::Exit(MANAGER_ERROR));
        }
    }
    let request = OpenBackup { path, password };
    match app.call::<method::BackupRestore>(request).await {
        Ok(report) => {
            print_report(texts, &report);
            Ok(0)
        }
        Err(Failure::Api(error)) if error.code == ErrorCode::Busy => {
            print_error(texts, &error);
            let manager = app.manager_command().await;
            print_hint(&texts.format("backup.busy_hint", &[("manager", &manager)]));
            Err(Failure::Exit(MANAGER_ERROR))
        }
        Err(other) => Err(other),
    }
}

/// Asks for the password and reads the backup's summary. In a terminal, a wrong password
/// may be typed again.
async fn open(app: &mut App, path: &str) -> Result<(BackupPassword, BackupSummary), Failure> {
    let texts = app.texts();
    let can_retry = std::io::stdin().is_terminal();
    for attempt in 1..=ATTEMPTS {
        let password = ask(texts.get("backup.password")).await?;
        let request = OpenBackup {
            path: path.to_owned(),
            password: password.clone(),
        };
        match app.call::<method::BackupInspect>(request).await {
            Ok(summary) => return Ok((password, summary)),
            Err(Failure::Api(error))
                if error.code == ErrorCode::BackupWrongPassword
                    && can_retry
                    && attempt < ATTEMPTS =>
            {
                print_error(texts, &error);
            }
            Err(other) => return Err(other),
        }
    }
    Err(Failure::Exit(MANAGER_ERROR))
}

/// Asks for a new password twice. In a terminal, a mistake may be corrected.
pub(super) async fn new_password(texts: Texts) -> Result<BackupPassword, Failure> {
    let can_retry = std::io::stdin().is_terminal();
    let question = texts.format(
        "backup.new_password",
        &[("min", &BackupPassword::MIN_CHARS)],
    );
    for attempt in 1..=ATTEMPTS {
        let password = ask(&question).await?;
        let problem = match password.validate_new() {
            Ok(()) => {
                let again = ask(texts.get("backup.repeat_password")).await?;
                if again.secret().expose_secret() == password.secret().expose_secret() {
                    return Ok(password);
                }
                Failure::Message(texts.get("backup.password_mismatch").to_owned())
            }
            Err(error) => password_problem(texts, &error),
        };
        if !can_retry || attempt == ATTEMPTS {
            return Err(problem);
        }
        match problem {
            Failure::Api(error) => print_error(texts, &error),
            Failure::Message(message) => print_problem(texts, &message),
            Failure::Exit(status) => return Err(Failure::Exit(status)),
        }
    }
    Err(Failure::Exit(MANAGER_ERROR))
}

fn password_problem(texts: Texts, error: &ValidationError) -> Failure {
    match error {
        ValidationError::BackupPassword(BackupPasswordProblem::TooShort) => Failure::Api(
            ApiError::new(ErrorCode::BackupPasswordTooShort, error.to_string())
                .with_param("min", BackupPassword::MIN_CHARS),
        ),
        _ => Failure::Message(texts.get("backup.password_long").to_owned()),
    }
}

pub(super) async fn ask(question: &str) -> Result<BackupPassword, Failure> {
    let secret = read_secret(question.to_owned())
        .await
        .map_err(|error| Failure::Message(error.to_string()))?
        .ok_or(Failure::Exit(INTERRUPTED))?;
    Ok(BackupPassword::from(secret))
}

fn file_exists(texts: Texts, path: &str) -> Failure {
    let error = ApiError::new(ErrorCode::BackupFileExists, "the backup file exists")
        .with_param("path", home_relative(path));
    print_error(texts, &error);
    print_hint(texts.get("backup.overwrite_hint"));
    Failure::Exit(MANAGER_ERROR)
}

/// The backup file as an absolute path, with its folder spelled the way the file system has
/// it, since the daemon refuses `.` and `..` steps.
pub(super) fn backup_path(texts: Texts, file: &Path) -> Result<String, Failure> {
    let joined = if file.is_absolute() {
        file.to_owned()
    } else {
        let cwd = std::env::current_dir().map_err(|error| Failure::Message(error.to_string()))?;
        cwd.join(file)
    };
    let resolved = match (joined.parent(), joined.file_name()) {
        (Some(folder), Some(name)) => std::fs::canonicalize(folder)
            .map_or_else(|_| joined.clone(), |folder| folder.join(name)),
        _ => joined,
    };
    resolved.into_os_string().into_string().map_err(|_| {
        Failure::Message(texts.format("backup.path_invalid", &[("path", &file.display())]))
    })
}
