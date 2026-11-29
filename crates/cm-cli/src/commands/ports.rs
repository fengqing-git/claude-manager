use crate::app::{App, Failure};
use crate::cli::PortCommand;
use cm_proto::{ApiError, NewPortForward, PortForwardTarget, UpdatePortForward, method};
use serde::Serialize;

pub(crate) async fn run(app: &mut App, command: PortCommand) -> Result<i32, Failure> {
    match execute(app, command).await {
        Err(Failure::Api(error)) => {
            let key = match error.param("reason") {
                Some("port_in_use") => "port.error.in_use",
                Some("address_unavailable") => "port.error.address_unavailable",
                Some("invalid_bind_address") => "port.error.address_invalid",
                Some("invalid_port") => "port.error.port_invalid",
                Some("bind_failed") => "port.error.bind_failed",
                Some("too_many_rules") => "port.error.too_many",
                _ => return Err(Failure::Api(error)),
            };
            Err(Failure::Message(app.texts().get(key).to_owned()))
        }
        result => result,
    }
}

async fn execute(app: &mut App, command: PortCommand) -> Result<i32, Failure> {
    match command {
        PortCommand::List { json } => {
            let rules = app.call::<method::PortList>(()).await?;
            if json {
                print_json(&rules)?;
            } else {
                for rule in rules {
                    println!(
                        "{}  {}:{} → {}:{}  {:?}{}",
                        rule.id,
                        rule.bind_address,
                        rule.host_port,
                        rule.account_name,
                        rule.guest_port,
                        rule.state,
                        rule.error
                            .map_or_else(String::new, |error| format!(" ({error})"))
                    );
                }
            }
        }
        PortCommand::Interfaces => print_json(&app.call::<method::PortInterfaces>(()).await?)?,
        PortCommand::Add {
            account,
            host_port,
            guest_port,
            bind,
        } => {
            print_json(
                &app.call::<method::PortAdd>(NewPortForward {
                    instance: account,
                    bind_address: bind,
                    host_port,
                    guest_port,
                    enabled: true,
                })
                .await?,
            )?;
        }
        PortCommand::Enable { id } => set_enabled(app, id, true).await?,
        PortCommand::Disable { id } => set_enabled(app, id, false).await?,
        PortCommand::Remove { id } => {
            app.call::<method::PortRemove>(PortForwardTarget { id })
                .await?
        }
    }
    Ok(0)
}

async fn set_enabled(app: &mut App, id: String, enabled: bool) -> Result<(), Failure> {
    let rule = app
        .call::<method::PortList>(())
        .await?
        .into_iter()
        .find(|rule| rule.id == id)
        .ok_or_else(|| Failure::Api(ApiError::not_found("TCP forwarding rule", &id)))?;
    print_json(
        &app.call::<method::PortUpdate>(UpdatePortForward {
            id,
            bind_address: rule.bind_address,
            host_port: rule.host_port,
            guest_port: rule.guest_port,
            enabled,
        })
        .await?,
    )
}

fn print_json(value: &impl Serialize) -> Result<(), Failure> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|_| Failure::Api(ApiError::internal("cannot encode TCP forwarding settings")))?;
    println!("{text}");
    Ok(())
}
