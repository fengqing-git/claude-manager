//! Generates TypeScript bindings for the chat contract, as `cm-proto`'s do.
//!
//! Run with an output directory to write the files:
//! `TS_RS_EXPORT_DIR=/path/to/bindings cargo test -p cm-chat-proto --features ts --test ts_export`
//! Without `TS_RS_EXPORT_DIR` the bindings are generated in memory only.
#![cfg(feature = "ts")]

use cm_chat_proto::desktop::{ChatAppRequest, ChatDesktop, ChatDesktopCommand};
use cm_chat_proto::{
    AddChatImage, ChatCommand, ChatCommandResult, ChatEventBatch, ChatHello, ChatHelloReply,
    ChatImageAdded, ChatImageChunk, ChatImageQuery, ChatItemsPage, ChatItemsQuery, ChatListChanged,
    ChatListPage, ChatListQuery, ChatOpened, ChatStarted, CloseChat, ItemTextPage, ItemTextQuery,
    MarkChatSeen, OpenChat, StartChat, WorktreeStart,
};
use ts_rs::{Config, TS};

fn export<T: TS + 'static>(config: &Config, write: bool) {
    if write {
        T::export_all(config).unwrap_or_else(|error| panic!("{}: {error}", T::name(config)));
    } else {
        T::export_to_string(config).unwrap_or_else(|error| panic!("{}: {error}", T::name(config)));
    }
}

#[test]
fn exports_typescript_bindings() {
    let config = Config::from_env();
    let write = std::env::var_os("TS_RS_EXPORT_DIR").is_some();
    export::<ChatHello>(&config, write);
    export::<ChatHelloReply>(&config, write);
    export::<OpenChat>(&config, write);
    export::<ChatOpened>(&config, write);
    export::<CloseChat>(&config, write);
    export::<ChatEventBatch>(&config, write);
    export::<ChatCommand>(&config, write);
    export::<ChatCommandResult>(&config, write);
    export::<StartChat>(&config, write);
    export::<WorktreeStart>(&config, write);
    export::<ChatStarted>(&config, write);
    export::<AddChatImage>(&config, write);
    export::<ChatImageAdded>(&config, write);
    export::<ChatListQuery>(&config, write);
    export::<ChatListPage>(&config, write);
    export::<ChatListChanged>(&config, write);
    export::<ChatItemsQuery>(&config, write);
    export::<ChatItemsPage>(&config, write);
    export::<ItemTextQuery>(&config, write);
    export::<ItemTextPage>(&config, write);
    export::<ChatImageQuery>(&config, write);
    export::<ChatImageChunk>(&config, write);
    export::<MarkChatSeen>(&config, write);
    export::<ChatDesktop>(&config, write);
    export::<ChatDesktopCommand>(&config, write);
    export::<ChatAppRequest>(&config, write);
}
