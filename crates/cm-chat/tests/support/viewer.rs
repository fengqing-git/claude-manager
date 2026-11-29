//! A viewer of the contract: it applies each event as `protocol.md` says viewers do, from a
//! snapshot or from the first event.

use std::collections::BTreeMap;

use cm_chat_proto::{
    ChatControls, ChatEvent, ChatEventBody, ChatItem, ChatSnapshot, ChatStatus, ItemBody,
    QueuedMessage,
};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Viewer {
    /// Each item, and the `seq` of the event its content is as of.
    pub items: BTreeMap<String, (ChatItem, u64)>,
    pub status: Option<ChatStatus>,
    pub controls: Option<ChatControls>,
    pub queue: Vec<QueuedMessage>,
    /// `Ended` or `Cleared`.
    pub end: Option<ChatEventBody>,
    pub next: u64,
}

impl Viewer {
    pub fn from_snapshot(snapshot: &ChatSnapshot) -> Self {
        let version = snapshot.next.saturating_sub(1);
        Self {
            items: snapshot
                .items
                .iter()
                .map(|item| (item.id.clone(), (item.clone(), version)))
                .collect(),
            status: Some(snapshot.status.clone()),
            controls: Some(snapshot.controls.clone()),
            queue: snapshot.queue.clone(),
            end: None,
            next: snapshot.next,
        }
    }

    pub fn apply(&mut self, event: &ChatEvent) {
        if event.seq < self.next {
            return;
        }
        self.next = event.seq + 1;
        match &event.body {
            ChatEventBody::ItemAdded { item } | ChatEventBody::ItemChanged { item } => {
                self.items
                    .insert(item.id.clone(), (item.clone(), event.seq));
            }
            ChatEventBody::TextAppended { id, text } => {
                if let Some((item, version)) = self.items.get_mut(id)
                    && event.seq > *version
                {
                    *version = event.seq;
                    if let ItemBody::Assistant { text: shown, .. }
                    | ItemBody::Thinking { text: shown, .. } = &mut item.body
                    {
                        shown.push_str(text);
                    }
                }
            }
            ChatEventBody::StatusChanged { status } => self.status = Some(status.clone()),
            ChatEventBody::ControlsChanged { controls } => self.controls = Some(controls.clone()),
            ChatEventBody::QueueChanged { queue } => self.queue = queue.clone(),
            body @ (ChatEventBody::Cleared { .. } | ChatEventBody::Ended { .. }) => {
                self.end = Some(body.clone());
            }
            ChatEventBody::Unknown => {}
        }
    }

    /// The items in their order.
    pub fn ordered(&self) -> Vec<&ChatItem> {
        let mut items: Vec<&ChatItem> = self.items.values().map(|(item, _)| item).collect();
        items.sort_by(|first, second| {
            first
                .order
                .cmp(&second.order)
                .then_with(|| first.id.cmp(&second.id))
        });
        items
    }

    /// What the person sees: items, status, controls, queue and the end, without versions.
    pub fn seen(&self) -> Seen {
        Seen {
            items: self.ordered().into_iter().cloned().collect(),
            status: self.status.clone(),
            controls: self.controls.clone(),
            queue: self.queue.clone(),
            end: self.end.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    pub items: Vec<ChatItem>,
    pub status: Option<ChatStatus>,
    pub controls: Option<ChatControls>,
    pub queue: Vec<QueuedMessage>,
    pub end: Option<ChatEventBody>,
}
