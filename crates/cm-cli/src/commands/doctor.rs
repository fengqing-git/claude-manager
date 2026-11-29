//! `cm doctor`: what accounts need, with a fix for each problem.

use cm_proto::catalog::describe_check;
use cm_proto::method;
use cm_proto::{ApiError, Check, CheckId, CheckOutcome, CheckStatus, PROTOCOL_VERSION, VERSION};
use serde::Serialize;

use crate::app::{App, Failure, invoked_manager_name};
use crate::i18n::Texts;
use crate::output::{BAD, DIM, GOOD, WARN, print_error};

/// A check as `--json` prints it: the daemon's fields plus the text people read.
#[derive(Serialize)]
struct Reported<'a> {
    #[serde(flatten)]
    check: &'a Check,
    message: String,
}

/// Exits with 1 when any check found an error.
pub(crate) async fn run(app: &mut App, json: bool) -> Result<i32, Failure> {
    let checks = match app.client().await {
        Ok(client) => {
            let daemon_version = client.welcome().daemon_version.clone();
            let mut checks = client.call::<method::SystemDoctor>(()).await?;
            if daemon_version != VERSION {
                for check in checks
                    .iter_mut()
                    .filter(|check| check.id == CheckId::Daemon)
                {
                    *check = version_differs(&daemon_version);
                }
            }
            checks
        }
        Err(Failure::Api(error)) => {
            print_error(app.texts(), &error);
            vec![unreachable()]
        }
        Err(other) => return Err(other),
    };
    let texts = app.texts();
    if json {
        let reported: Vec<Reported<'_>> = checks
            .iter()
            .map(|check| Reported {
                check,
                message: describe_check(check, texts.language()),
            })
            .collect();
        let text = serde_json::to_string_pretty(&reported)
            .map_err(|error| Failure::Api(ApiError::internal(error.to_string())))?;
        println!("{text}");
    } else {
        for check in &checks {
            print_check(texts, check);
        }
    }
    let has_errors = checks
        .iter()
        .any(|check| check.status == CheckStatus::Error);
    Ok(i32::from(has_errors))
}

fn print_check(texts: Texts, check: &Check) {
    let message = describe_check(check, texts.language());
    match check.status {
        CheckStatus::Ok => anstream::println!("{GOOD}✓{GOOD:#} {message}"),
        CheckStatus::Info => anstream::println!("{DIM}ℹ{DIM:#} {message}"),
        CheckStatus::Warning => anstream::println!("{WARN}⚠{WARN:#} {message}"),
        CheckStatus::Error => anstream::println!("{BAD}✗{BAD:#} {message}"),
    }
    if let Some(fix) = &check.fix {
        let line = texts.format("doctor.fix", &[("command", fix)]);
        anstream::println!("  {DIM}{line}{DIM:#}");
    }
}

fn unreachable() -> Check {
    Check::new(
        CheckId::Daemon,
        CheckStatus::Error,
        CheckOutcome::Unreachable,
    )
    .with_fix(format!("{} daemon run --foreground", program_name()))
}

/// The manager command as the user just typed it.
fn program_name() -> String {
    invoked_manager_name().unwrap_or_else(|| "cm".to_owned())
}

/// The daemon speaks our protocol but is another build; restarting it picks up this one.
fn version_differs(daemon_version: &str) -> Check {
    Check::new(
        CheckId::Daemon,
        CheckStatus::Warning,
        CheckOutcome::VersionDiffers,
    )
    .with_param("daemonVersion", daemon_version)
    .with_param("clientVersion", VERSION)
    .with_param("protocol", PROTOCOL_VERSION)
    .with_fix(format!("{} daemon stop", program_name()))
}
