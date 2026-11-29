//! What each `cm-pages` tool does: publish, change, list, turn off or on, delete. Answers are
//! JSON with a `message` saying what to tell the user; refusals are text for Claude.

use std::sync::Arc;

use jiff::Timestamp;
use serde_json::{Value, json};

use super::SharePages;
use super::collect::{self, Collected, File, SKIPPED_SHOWN};
use super::messages::{self, size, when};
use super::pack::{self, Bundle};
use super::request::{self, Content, Expiry, PageRef};
use super::rules::ENTRY;
use super::server::{Change, NewPage, Page};
use super::slots::Slot;
use super::upload::{self, Finish};
use crate::mcp::Launcher;

/// A page's content, packed.
struct Packed {
    bundle: Bundle,
    skipped: Vec<String>,
    skipped_count: usize,
}

impl SharePages {
    /// `publish_page`. Waits for the account's turn, checks the call is still allowed for the
    /// same person once it has it and again before sending; once uploading starts it finishes
    /// even if the call is cancelled.
    pub(crate) async fn publish(
        self: &Arc<Self>,
        instance: cm_model::InstanceId,
        cwd: &str,
        launcher: &dyn Launcher,
        arguments: Value,
    ) -> Result<Value, String> {
        let request = request::publish(arguments, cwd, Timestamp::now())?;
        let user = self.admit(instance).await?;
        let slot = self.slots.take(instance).await?;
        self.readmit(instance, &user).await?;
        let (packed, slot) = packed(launcher, &request.content, slot).await?;
        let new = NewPage {
            upload_id: String::new(),
            title: request.title,
            expires_at: request.expires_at,
            account: self.account(instance).await,
        };
        self.readmit(instance, &user).await?;
        let (files, bytes) = (packed.bundle.files, packed.bundle.bytes);
        let page = self
            .deliver(packed.bundle, Finish::Create(new), slot)
            .await?;
        tracing::info!(%instance, files, "Claude published a share page");
        let mut answer = describe(&page);
        answer["message"] = Value::from(format!(
            "Published \"{}\" at {} ({files} files, {}). Anyone with the link can open it; {}. Give the user the link.",
            page.title,
            page.url,
            size(bytes),
            expiry(&page)
        ));
        add_skipped(&mut answer, &packed.skipped, packed.skipped_count);
        Ok(answer)
    }

    /// `update_page`; new content takes the same turns and checks as `publish_page`.
    pub(crate) async fn update(
        self: &Arc<Self>,
        instance: cm_model::InstanceId,
        cwd: &str,
        launcher: &dyn Launcher,
        arguments: Value,
    ) -> Result<Value, String> {
        let request = request::update(arguments, cwd, Timestamp::now())?;
        let user = self.admit(instance).await?;
        let current = self.find(&request.page).await?;
        let mut changed = Vec::new();
        if request.title.is_some() {
            changed.push("the title".to_owned());
        }
        if request.expiry.is_some() {
            changed.push("the expiry".to_owned());
        }
        let change = Change {
            title: request.title,
            expires_at: request.expiry.map(|expiry| match expiry {
                Expiry::Never => None,
                Expiry::At(at) => Some(at),
            }),
            ..Change::default()
        };
        let (mut skipped, mut skipped_count) = (Vec::new(), 0);
        let page = match &request.content {
            Some(content) => {
                let slot = self.slots.take(instance).await?;
                self.readmit(instance, &user).await?;
                let (packed, slot) = packed(launcher, content, slot).await?;
                changed.insert(
                    0,
                    format!(
                        "every file replaced ({} files, {})",
                        packed.bundle.files,
                        size(packed.bundle.bytes)
                    ),
                );
                (skipped, skipped_count) = (packed.skipped, packed.skipped_count);
                let finish = Finish::Change {
                    id: current.id.clone(),
                    change,
                };
                self.readmit(instance, &user).await?;
                self.deliver(packed.bundle, finish, slot).await?
            }
            None => {
                let page = self
                    .server
                    .change(&current.id, &change)
                    .await
                    .map_err(|refusal| messages::server(&refusal, Timestamp::now()))?;
                self.changed();
                page
            }
        };
        tracing::info!(%instance, "Claude changed a share page");
        let mut answer = describe(&page);
        answer["message"] = Value::from(format!(
            "Updated \"{}\" at {}: {}. The link stays the same; {}.",
            page.title,
            page.url,
            changed.join(", "),
            expiry(&page)
        ));
        add_skipped(&mut answer, &skipped, skipped_count);
        Ok(answer)
    }

    /// `list_pages`.
    pub(crate) async fn list_for(&self, instance: cm_model::InstanceId) -> Result<Value, String> {
        self.admit(instance).await?;
        let listing = self
            .server
            .list()
            .await
            .map_err(|refusal| messages::server(&refusal, Timestamp::now()))?;
        let usage = listing.usage;
        let message = if listing.pages.is_empty() {
            "The user has no pages yet.".to_owned()
        } else {
            format!(
                "The user has {} of at most {} pages, taking {} of their {}.",
                usage.pages,
                usage.max_pages,
                size(usage.bytes),
                size(usage.quota_bytes)
            )
        };
        Ok(json!({
            "pages": listing.pages.iter().map(describe).collect::<Vec<_>>(),
            "usage": {
                "pages": usage.pages, "max_pages": usage.max_pages,
                "bytes": usage.bytes, "quota_bytes": usage.quota_bytes,
            },
            "message": message,
        }))
    }

    /// `set_page_enabled`.
    pub(crate) async fn enable_for(
        &self,
        instance: cm_model::InstanceId,
        arguments: Value,
    ) -> Result<Value, String> {
        let (reference, enabled) = request::enable(arguments)?;
        self.admit(instance).await?;
        let current = self.find(&reference).await?;
        let change = Change {
            enabled: Some(enabled),
            ..Change::default()
        };
        let page = self
            .server
            .change(&current.id, &change)
            .await
            .map_err(|refusal| messages::server(&refusal, Timestamp::now()))?;
        self.changed();
        tracing::info!(%instance, enabled, "Claude turned a share page off or on");
        let message = if !enabled {
            format!(
                "Turned off {}: visitors now see a note that the page was turned off. It can be turned on again with set_page_enabled.",
                page.url
            )
        } else if page.status == cm_proto::SharePageStatus::Expired {
            format!(
                "Turned on {}, but its link has expired; give it a new expiry with update_page for it to open again.",
                page.url
            )
        } else {
            format!(
                "Turned on {} again; anyone with the link can open it.",
                page.url
            )
        };
        let mut answer = describe(&page);
        answer["message"] = Value::from(message);
        Ok(answer)
    }

    /// `delete_page`.
    pub(crate) async fn delete_for(
        &self,
        instance: cm_model::InstanceId,
        arguments: Value,
    ) -> Result<Value, String> {
        let reference = request::target(arguments)?;
        self.admit(instance).await?;
        let current = self.find(&reference).await?;
        self.server
            .delete(&current.id)
            .await
            .map_err(|refusal| messages::server(&refusal, Timestamp::now()))?;
        self.changed();
        tracing::info!(%instance, "Claude deleted a share page");
        Ok(json!({
            "deleted": true,
            "id": current.id,
            "url": current.url,
            "message": format!(
                "Deleted \"{}\"; {} no longer works. This cannot be undone.",
                current.title, current.url
            ),
        }))
    }

    /// The person's page Claude named.
    async fn find(&self, reference: &PageRef) -> Result<Page, String> {
        let listing = self
            .server
            .list()
            .await
            .map_err(|refusal| messages::server(&refusal, Timestamp::now()))?;
        listing
            .pages
            .into_iter()
            .find(|page| match reference {
                PageRef::Id(id) => page.id == *id,
                PageRef::Slug(slug) => page.slug == *slug,
            })
            .ok_or_else(|| {
                "none of the user's pages matches that; list_pages shows their pages".to_owned()
            })
    }

    /// Uploads and finishes on a task of its own, so a cancelled call never leaves it halfway.
    /// Holds `slot` until done, so pages left uploading still take their turn.
    async fn deliver(
        self: &Arc<Self>,
        bundle: Bundle,
        finish: Finish,
        slot: Slot,
    ) -> Result<Page, String> {
        let this = Arc::clone(self);
        tokio::spawn(async move {
            let _slot = slot;
            let delivered = upload::deliver(this.server.as_ref(), &bundle, finish).await;
            if delivered.is_ok() {
                this.changed();
            }
            delivered
        })
        .await
        .map_err(|_| "Claude Manager could not finish uploading the page".to_owned())?
        .map_err(|refusal| messages::server(&refusal, Timestamp::now()))
    }
}

/// Reads and packs a page's files in `slot`'s turn. Packing keeps the turn even when the call
/// is cancelled meanwhile, so it never runs beyond the limit; it is handed back when done.
async fn packed(
    launcher: &dyn Launcher,
    content: &Content,
    slot: Slot,
) -> Result<(Packed, Slot), String> {
    let collected = match content {
        Content::Path(path) => collect::read(launcher, path)
            .await
            .map_err(|error| messages::unreadable(path, &error))?,
        Content::Html(html) => Collected {
            files: vec![File {
                path: ENTRY.to_owned(),
                bytes: html.as_bytes().to_vec(),
            }],
            ..Collected::default()
        },
    };
    let Collected {
        files,
        skipped,
        skipped_count,
    } = collected;
    let (slot, packing) = tokio::task::spawn_blocking(move || (slot, pack::pack(files)))
        .await
        .map_err(|_| "the page could not be packed".to_owned())?;
    let bundle = packing.map_err(|refused| messages::refused(&refused))?;
    let packed = Packed {
        bundle,
        skipped,
        skipped_count,
    };
    Ok((packed, slot))
}

/// A page as the tools answer it.
fn describe(page: &Page) -> Value {
    json!({
        "id": page.id,
        "url": page.url,
        "title": page.title,
        "status": page.status,
        "enabled": page.enabled,
        "locked": page.locked,
        "expires_at": page.expires_at,
        "created_at": page.created_at,
        "updated_at": page.updated_at,
        "files": page.files,
        "bytes": page.bytes,
        "account": page.account.as_ref().map(|account| account.name.as_str()),
    })
}

fn expiry(page: &Page) -> String {
    match page.expires_at {
        None => "it does not expire".to_owned(),
        Some(at) => format!("it stops working at {}", when(at, Timestamp::now())),
    }
}

/// Names the first dot-entries left out, and says how many there were.
fn add_skipped(answer: &mut Value, skipped: &[String], count: usize) {
    if count == 0 {
        return;
    }
    answer["skipped"] = json!(skipped.iter().take(SKIPPED_SHOWN).collect::<Vec<_>>());
    if let Some(message) = answer["message"].as_str() {
        answer["message"] = Value::from(format!(
            "{message} Left out {count} hidden entr{} (names starting with a dot).",
            if count == 1 { "y" } else { "ies" }
        ));
    }
}

#[cfg(test)]
#[path = "flows_tests.rs"]
mod tests;
