//! What answers the official calls about windows (`crate::plugins::official`).

use cm_plugin_channel::ApiError;
use cm_plugin_channel::official::windows::{
    CLOSE_FLOATING, CLOSE_LINKED, CloseFloating, CloseLinked, NEW_ENDPOINT, OPEN_LINKED,
};
use serde_json::Value;

use crate::app_store::plugin_name;
use crate::plugins::calls::Context;
use crate::plugins::services::{json, parse};

/// Answers `call`, which the gate let through.
pub(in crate::plugins) async fn answer(
    context: &Context,
    call: &str,
    params: Value,
) -> Result<Value, ApiError> {
    let windows = &context.official.windows;
    let services = &context.services;
    let name = plugin_name(&services.names, &services.name, context.language());
    let run = context.run(name);
    match call {
        NEW_ENDPOINT => json(windows.new_endpoint(&run)?),
        OPEN_LINKED => json(windows.open_linked(&run, parse(params)?).await?),
        CLOSE_LINKED => {
            let CloseLinked { id } = parse(params)?;
            windows.close_linked(&run, &id)?;
            Ok(Value::Null)
        }
        CLOSE_FLOATING => {
            let CloseFloating { page } = parse(params)?;
            if !services.floating.iter().any(|known| known.id == page) {
                return Err(ApiError::invalid(format!(
                    "{page:?} is not one of the plugin's floating pages"
                )));
            }
            windows.close_floating(&run, &page);
            Ok(Value::Null)
        }
        _ => Err(ApiError::internal(format!("nothing answers {call}"))),
    }
}
