//! The host's own services, past the gate: `http`, `storage`, `notify` and `ui`.

use std::collections::BTreeMap;

use cm_model::plain_text::{plain_line, plain_paragraphs};
use cm_plugin_channel::host::{
    self, FetchParams, KeyParams, NotifyParams, PageParams, PathParams, PostMessageParams,
    PrefixParams, SetParams, StorageFile, WriteFileParams,
};
use cm_plugin_channel::{ApiError, LogLevel};
use cm_proto::{Event, MAX_PLUGIN_NOTICE_BODY_CHARS, MAX_PLUGIN_NOTICE_TITLE_CHARS, PluginNotice};
use jiff::Timestamp;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::calls::Context;
use super::http::Network;
use super::storage::Storage;
use super::ui;
use super::windows::FloatingPage;
use crate::app_store::plugin_name;

/// One running plugin's services.
pub(crate) struct Services {
    /// The plugin's id in the store, which the app's pages know it by.
    pub(crate) plugin: String,
    pub(crate) slug: String,
    /// As its manifest names it.
    pub(crate) name: String,
    /// Its manifest's names by language.
    pub(crate) names: BTreeMap<String, String>,
    /// The pages its manifest declares.
    pub(crate) pages: Vec<String>,
    /// Those of them that float.
    pub(crate) floating: Vec<FloatingPage>,
    pub(crate) network: Network,
    pub(crate) storage: Storage,
}

pub(super) fn parse<T: DeserializeOwned>(params: Value) -> Result<T, ApiError> {
    serde_json::from_value(params)
        .map_err(|error| ApiError::invalid(format!("the parameters do not fit: {error}")))
}

pub(super) fn json(value: impl Serialize) -> Result<Value, ApiError> {
    serde_json::to_value(value).map_err(|_| ApiError::internal("the answer could not be written"))
}

impl Services {
    pub(crate) async fn answer(
        &self,
        context: &Context,
        name: &str,
        params: Value,
    ) -> Result<Value, ApiError> {
        match name {
            host::HTTP_FETCH => {
                let FetchParams { request } = parse(params)?;
                json(self.network.fetch(request).await?)
            }
            host::STORAGE_GET => {
                let KeyParams { key } = parse(params)?;
                json(self.storage.get(key).await?)
            }
            host::STORAGE_SET => {
                let SetParams { key, value } = parse(params)?;
                self.storage.set(key, value).await.map(|()| Value::Null)
            }
            host::STORAGE_DELETE => {
                let KeyParams { key } = parse(params)?;
                self.storage.delete(key).await.map(|()| Value::Null)
            }
            host::STORAGE_KEYS => {
                let PrefixParams { prefix } = parse(params)?;
                json(self.storage.keys(prefix).await?)
            }
            host::STORAGE_READ_FILE => {
                let PathParams { path } = parse(params)?;
                json(host::encode_bytes(&self.storage.read_file(path).await?))
            }
            host::STORAGE_WRITE_FILE => {
                let WriteFileParams { path, bytes } = parse(params)?;
                self.storage
                    .write_file(path, bytes)
                    .await
                    .map(|()| Value::Null)
            }
            host::STORAGE_DELETE_FILE => {
                let PathParams { path } = parse(params)?;
                self.storage.delete_file(path).await.map(|()| Value::Null)
            }
            host::STORAGE_FILES => {
                let files = self.storage.files().await?;
                json(
                    files
                        .into_iter()
                        .map(|(path, size)| StorageFile { path, size })
                        .collect::<Vec<_>>(),
                )
            }
            host::NOTIFY_SEND => {
                let NotifyParams { title, body } = parse(params)?;
                notify(context, &title, &body).map(|()| Value::Null)
            }
            host::UI_OPEN => {
                let PageParams { page } = parse(params)?;
                ui::open(context, page).await.map(|()| Value::Null)
            }
            host::UI_POST_MESSAGE => {
                let PostMessageParams { page, json } = parse(params)?;
                ui::post(context, page, json).map(|()| Value::Null)
            }
            host::UI_THEME => json(context.host.theme().await),
            host::UI_LOCALE => json(context.host.language()),
            _ => Err(ApiError::unavailable(format!(
                "{name} is not available in this version"
            ))),
        }
    }
}

/// Takes a notification for the app to show as coming from the plugin: its words become plain
/// text, and the app always shows them under the plugin's name in the language it shows.
fn notify(context: &Context, title: &str, body: &str) -> Result<(), ApiError> {
    let too_long = || {
        ApiError::invalid(format!(
            "a title has 1 to {MAX_PLUGIN_NOTICE_TITLE_CHARS} characters"
        ))
    };
    if title.chars().count() > MAX_PLUGIN_NOTICE_TITLE_CHARS {
        return Err(too_long());
    }
    if body.chars().count() > MAX_PLUGIN_NOTICE_BODY_CHARS {
        return Err(ApiError::invalid(format!(
            "a notification's text has at most {MAX_PLUGIN_NOTICE_BODY_CHARS} characters"
        )));
    }
    let title = plain_line(title, MAX_PLUGIN_NOTICE_TITLE_CHARS);
    if title.is_empty() {
        return Err(too_long());
    }
    context
        .log
        .write(LogLevel::Info, &format!("notification: {title}"));
    let services = &context.services;
    let language = context.language();
    context
        .host
        .publish(Event::PluginNotified(Box::new(PluginNotice {
            plugin: services.plugin.clone(),
            slug: services.slug.clone(),
            name: plugin_name(&services.names, &services.name, language).to_owned(),
            title,
            body: plain_paragraphs(body, MAX_PLUGIN_NOTICE_BODY_CHARS),
            page: services.pages.first().cloned(),
            at: Timestamp::now(),
        })));
    Ok(())
}
