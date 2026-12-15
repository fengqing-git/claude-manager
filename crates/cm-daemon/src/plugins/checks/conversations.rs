//! Organizing an account's conversations: plugins name only conversations and folders the
//! account's list has. Each title and pin takes one of the account's places for them, and made-up
//! ids would fill them up until the person could not name their own conversations any more.

use cm_plugin_channel::ApiError;
use cm_proto::method::{
    ConversationsArrangeProjects, ConversationsIndex, ConversationsLink, ConversationsPin,
    ConversationsRename,
};
use cm_proto::{ConversationIndex, InstanceTarget};
use serde_json::Value;

use super::{Call, refused};

async fn index(call: &Call<'_>, instance: &str) -> Result<ConversationIndex, ApiError> {
    let account = InstanceTarget {
        instance: instance.to_owned(),
    };
    call.ask::<ConversationsIndex>(&account).await
}

fn has(index: &ConversationIndex, session: &str) -> bool {
    let session = session.to_ascii_lowercase();
    index
        .conversations
        .iter()
        .any(|conversation| conversation.session == session)
}

fn unknown(field: &str, what: &str) -> ApiError {
    refused(
        "unknown",
        Some(field),
        format!("the account's list has no such {what}"),
    )
}

async fn labelled(
    call: &Call<'_>,
    instance: &str,
    session: &str,
    params: Value,
) -> Result<Value, ApiError> {
    if !has(&index(call, instance).await?, session) {
        return Err(unknown("session", "conversation"));
    }
    call.daemon(params).await
}

pub(super) async fn rename(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    let rename = super::params::<ConversationsRename>(&params)?;
    labelled(call, &rename.instance, &rename.session, params).await
}

pub(super) async fn pin(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    let pin = super::params::<ConversationsPin>(&params)?;
    labelled(call, &pin.instance, &pin.session, params).await
}

pub(super) async fn link(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    let link = super::params::<ConversationsLink>(&params)?;
    let index = index(call, &link.instance).await?;
    if !has(&index, &link.session) {
        return Err(unknown("session", "conversation"));
    }
    if link
        .parent
        .as_deref()
        .is_some_and(|parent| !has(&index, parent))
    {
        return Err(unknown("parent", "conversation"));
    }
    call.daemon(params).await
}

pub(super) async fn arrange(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    let arrange = super::params::<ConversationsArrangeProjects>(&params)?;
    let index = index(call, &arrange.instance).await?;
    let is_known = |path: &String| index.projects.iter().any(|project| project.path == *path);
    if !arrange.projects.iter().all(is_known) {
        return Err(unknown("projects", "folder"));
    }
    call.daemon(params).await
}
