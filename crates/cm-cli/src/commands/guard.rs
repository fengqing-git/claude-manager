//! `cm guard`: what the git guard took out of shared repositories, and putting it back.

use cm_proto::method;
use cm_proto::{ApiError, GuardItem, GuardItemKind, GuardItemState, GuardTarget};
use jiff::tz::TimeZone;

use crate::app::{App, Failure};
use crate::cli::GuardCommand;
use crate::i18n::Texts;
use crate::output::{BOLD, DIM, home_relative};

pub(crate) async fn run(app: &mut App, command: GuardCommand) -> Result<i32, Failure> {
    match command {
        GuardCommand::List { json } => list(app, json).await,
        GuardCommand::Restore { id } => restore(app, &id).await,
    }
}

async fn list(app: &mut App, json: bool) -> Result<i32, Failure> {
    let items = app.call::<method::GuardList>(()).await?;
    if json {
        let text = serde_json::to_string_pretty(&items)
            .map_err(|error| Failure::Api(ApiError::internal(error.to_string())))?;
        println!("{text}");
        return Ok(0);
    }
    let texts = app.texts();
    if items.is_empty() {
        println!("{}", texts.get("guard.none"));
        return Ok(0);
    }
    for item in &items {
        let time = item
            .time
            .to_zoned(TimeZone::system())
            .strftime("%Y-%m-%d %H:%M")
            .to_string();
        anstream::println!("{BOLD}{}{BOLD:#}  {time}  {}", item.id, what(texts, item));
        let accounts = if item.accounts.is_empty() {
            texts.get("guard.no_account").to_owned()
        } else {
            item.accounts.join(", ")
        };
        anstream::println!(
            "{DIM}    {}{DIM:#}",
            texts.format(
                "guard.where",
                &[
                    ("repo", &home_relative(&item.repo)),
                    ("accounts", &accounts),
                    ("state", &state(texts, item)),
                ]
            )
        );
    }
    if items.iter().any(|item| item.restorable) {
        let command = app.manager_command().await;
        anstream::println!(
            "\n{DIM}{}{DIM:#}",
            app.texts()
                .format("guard.restore_hint", &[("command", &command)])
        );
    }
    Ok(0)
}

fn what(texts: Texts, item: &GuardItem) -> String {
    let details = if item.details == ["*"] {
        texts.get("guard.whole_file").to_owned()
    } else {
        item.details.join(", ")
    };
    let key = match item.kind {
        GuardItemKind::Config => "guard.kind.config",
        GuardItemKind::Hook => "guard.kind.hook",
        GuardItemKind::Link => "guard.kind.link",
    };
    texts.format(key, &[("details", &details)])
}

fn state(texts: Texts, item: &GuardItem) -> String {
    let key = match item.state {
        GuardItemState::Quarantined if item.restorable => "guard.state.restorable",
        GuardItemState::Quarantined => "guard.state.kept",
        GuardItemState::Restored => "guard.state.restored",
        GuardItemState::Expired => "guard.state.expired",
    };
    texts.get(key).to_owned()
}

async fn restore(app: &mut App, id: &str) -> Result<i32, Failure> {
    let id = id.trim_start_matches('#').to_owned();
    let item = app.call::<method::GuardRestore>(GuardTarget { id }).await?;
    println!(
        "{}",
        app.texts().format(
            "guard.restored",
            &[("id", &item.id), ("path", &home_relative(&item.path))]
        )
    );
    Ok(0)
}
