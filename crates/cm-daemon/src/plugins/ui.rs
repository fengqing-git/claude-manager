//! Plugins' pages in the app (`docs/desktop.md`〈插件畫面〉): a plugin asks for one of its pages to
//! open or sends it JSON text, and what a page sends its plugin goes to the plugin's `ui-messages`
//! export.

use cm_model::Language;
use cm_plugin_channel::ApiError;
use cm_plugin_channel::exports::{MessageArgs, UI_MESSAGES_ON_MESSAGE};
use cm_proto::{
    ErrorCode, Event, MAX_PLUGIN_UI_MESSAGE_BYTES, PluginUiCall, PluginUiMessage, PluginUiPage,
};

use super::calls::Context;
use super::install::pick;
use super::windows::Run;
use super::{InvokeError, Plugins};
use crate::app_store::plugin_name;

fn check_page(pages: &[String], page: &str) -> Result<(), ApiError> {
    if pages.iter().any(|declared| declared == page) {
        Ok(())
    } else {
        Err(ApiError::invalid(format!(
            "the plugin declares no page {page:?}"
        )))
    }
}

fn check_json(json: &str) -> Result<(), ApiError> {
    if json.len() > MAX_PLUGIN_UI_MESSAGE_BYTES {
        return Err(ApiError::invalid("a message has at most 1 MiB").with_app_code("too_large"));
    }
    serde_json::from_str::<serde::de::IgnoredAny>(json)
        .map(drop)
        .map_err(|_| ApiError::invalid("a message is JSON text"))
}

/// `ui.open`: the app shows the page as if the person opened it, or a floating one above
/// everything else.
pub(crate) async fn open(context: &Context, page: String) -> Result<(), ApiError> {
    let services = &context.services;
    check_page(&services.pages, &page)?;
    if let Some(floating) = services.floating.iter().find(|known| known.id == page) {
        let language = context.language();
        let title = pick(&floating.titles, language).unwrap_or(&page).to_owned();
        let name = plugin_name(&services.names, &services.name, language);
        return context
            .official
            .windows
            .open_floating(&context.run(name), floating, title)
            .await;
    }
    context.host.publish(Event::PluginUiOpen(PluginUiPage {
        plugin: context.services.plugin.clone(),
        page,
    }));
    Ok(())
}

/// `ui.postMessage`: the page gets `json` if it is open.
pub(crate) fn post(context: &Context, page: String, json: String) -> Result<(), ApiError> {
    check_page(&context.services.pages, &page)?;
    check_json(&json)?;
    context
        .host
        .publish(Event::PluginUiMessage(Box::new(PluginUiMessage {
            plugin: context.services.plugin.clone(),
            page,
            json,
        })));
    Ok(())
}

impl Context {
    /// The language the app shows.
    pub(crate) fn language(&self) -> Language {
        self.host.language().parse().unwrap_or(Language::En)
    }

    /// This run of the plugin, as the app's windows know it by `name`.
    pub(crate) fn run<'a>(&'a self, name: &'a str) -> Run<'a> {
        Run {
            plugin: &self.services.plugin,
            slug: &self.services.slug,
            name,
            process: self.process.as_ref(),
            ended: &self.caller.ended,
        }
    }
}

fn unavailable(reason: &str, message: impl Into<String>) -> cm_proto::ApiError {
    cm_proto::ApiError::new(ErrorCode::Unavailable, message).with_param("reason", reason)
}

/// `plugin.uiCall`: hands what a page sends to its plugin, and answers once the plugin did.
pub(crate) async fn call(plugins: &Plugins, call: PluginUiCall) -> Result<(), cm_proto::ApiError> {
    let invalid = |error: ApiError| cm_proto::ApiError::invalid_request(error.message);
    check_json(&call.json).map_err(invalid)?;
    let pages = plugins
        .pages(&call.plugin)
        .ok_or_else(|| unavailable("not_running", "the plugin is not running"))?;
    check_page(&pages, &call.page).map_err(invalid)?;
    let args = serde_json::to_value(MessageArgs {
        page: call.page,
        json: call.json,
    })
    .map_err(|_| cm_proto::ApiError::new(ErrorCode::Internal, "the message could not be sent"))?;
    match plugins
        .invoke(&call.plugin, UI_MESSAGES_ON_MESSAGE, args)
        .await
    {
        Ok(_) => Ok(()),
        Err(InvokeError::NotRunning | InvokeError::Closed) => {
            Err(unavailable("not_running", "the plugin is not running"))
        }
        Err(InvokeError::Timeout) => Err(unavailable(
            "timeout",
            "the plugin did not take the message in time",
        )),
        Err(InvokeError::Export(error)) => Err(unavailable(
            error.code.as_str(),
            format!("the plugin did not take the message: {}", error.message),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_and_messages_are_checked() {
        let pages = vec!["panel".to_owned()];
        assert!(check_page(&pages, "panel").is_ok());
        assert!(check_page(&pages, "other").is_err());
        assert!(check_json(r#"{"a":1}"#).is_ok());
        assert!(check_json("not json").is_err());
        let big = format!("\"{}\"", "x".repeat(MAX_PLUGIN_UI_MESSAGE_BYTES));
        assert_eq!(
            check_json(&big).unwrap_err().app_code.as_deref(),
            Some("too_large")
        );
    }
}
