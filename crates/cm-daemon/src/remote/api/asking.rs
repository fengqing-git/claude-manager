//! The entries of `chat.list` and `chatListChanged` as a phone reads them: the chat service's, and
//! beside each who asks what it waits on the person for, as in the account's list.

use cm_chat_proto::{ChatListEntry, ChatListPage};
use cm_remote::api::{PhoneListEntry, PhoneListPage};

use super::Chats;
use crate::remote::list::build::asked_by;

pub(super) fn entry(chats: &dyn Chats, listed: ChatListEntry) -> PhoneListEntry {
    let by_us = listed.need.is_some() && chats.asks_itself(&listed);
    PhoneListEntry {
        asked_by: asked_by(&listed, by_us),
        listed,
    }
}

pub(super) fn page(chats: &dyn Chats, page: ChatListPage) -> PhoneListPage {
    let entries = |listed: Vec<ChatListEntry>| {
        let each = listed.into_iter().map(|one| entry(chats, one));
        each.collect()
    };
    PhoneListPage {
        live: entries(page.live),
        recent: entries(page.recent),
        cursor: page.cursor,
    }
}
