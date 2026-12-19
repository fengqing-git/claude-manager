//! The service's messages, each answered once it was carried out, in order of arrival.

use cm_chat::conversation::{
    CommandOutcome, CommandRefused, HistoryBoundary, Input, ItemText, ViewerCommand,
    ViewerDesktopCommand,
};
use cm_proto::chat::desktop::{ChatAppRequest, ChatDesktop};
use cm_proto::chat::{
    ChatAction, ChatItem, ChatItemsPage, ChatItemsQuery, ItemTextQuery, OpenChat, RequestError,
    Timestamp,
};
use tokio::sync::oneshot;

use super::Runner;
use super::config::SavedMessage;
use crate::chat::handle::{Answers, AskRefused, DeliveredImage, Opened, Question};

pub(crate) enum Message {
    Open {
        request: OpenChat,
        reply: oneshot::Sender<Opened>,
    },
    Command {
        command: Box<ViewerCommand>,
        images: Vec<DeliveredImage>,
        /// The daemon's own, for Claude Code's next step.
        is_next_step: bool,
        reply: oneshot::Sender<CommandOutcome>,
    },
    Desktop {
        command: Box<ViewerDesktopCommand>,
        reply: oneshot::Sender<CommandOutcome>,
    },
    Items {
        query: ChatItemsQuery,
        reply: oneshot::Sender<ChatItemsPage>,
    },
    ItemText {
        query: ItemTextQuery,
        reply: oneshot::Sender<Option<ItemText>>,
    },
    Item {
        item: String,
        reply: oneshot::Sender<Option<ChatItem>>,
    },
    Reference {
        item: String,
        reply: oneshot::Sender<Option<String>>,
    },
    DesktopView {
        reply: oneshot::Sender<ChatDesktop>,
    },
    HistoryBoundary {
        reply: oneshot::Sender<HistoryBoundary>,
    },
    ApproxBytes {
        reply: oneshot::Sender<usize>,
    },
    DropFullTexts {
        reply: oneshot::Sender<usize>,
    },
    AppRequests {
        reply: oneshot::Sender<Vec<ChatAppRequest>>,
    },
    Ask {
        question: Question,
        reply: oneshot::Sender<Result<Answers, AskRefused>>,
    },
    Seen {
        reply: oneshot::Sender<()>,
    },
    TakenFromPlugin {
        reply: oneshot::Sender<()>,
    },
    Waiting {
        reply: oneshot::Sender<Vec<cm_chat::conversation::WaitingMessage>>,
    },
    Close {
        reply: oneshot::Sender<()>,
    },
    /// What a test of the `fake` build makes go wrong.
    #[cfg(all(feature = "fake", unix))]
    Fault(crate::chat::probe::ChatFault),
}

impl Runner {
    pub(super) async fn on_message(&mut self, message: Message) {
        match message {
            Message::Open { request, reply } => {
                let (opened, effects) = self.conversation.open(Timestamp::now(), &request);
                // Text numbered just now went to those already watching; this one has it.
                self.apply(effects).await;
                let events = self.events.subscribe();
                let _ = reply.send(Opened { opened, events });
            }
            Message::Command {
                command,
                images,
                is_next_step,
                reply,
            } => {
                let outcome = self.command(*command, images, is_next_step).await;
                let _ = reply.send(outcome);
            }
            Message::Desktop { command, reply } => {
                let _ = reply.send(self.desktop_command(*command).await);
            }
            Message::Items { query, reply } => {
                let _ = reply.send(self.conversation.items_before(&query));
            }
            Message::ItemText { query, reply } => {
                let _ = reply.send(self.conversation.find_item_text(&query));
            }
            Message::Item { item, reply } => {
                let _ = reply.send(self.conversation.item(&item).cloned());
            }
            Message::Reference { item, reply } => {
                let _ = reply.send(self.conversation.reference_of(&item).map(str::to_owned));
            }
            Message::DesktopView { reply } => {
                let mut view = self.conversation.chat_desktop();
                view.engine = self.engine_view();
                view.account_dialog = self
                    .account_switch
                    .as_ref()
                    .and_then(|switch| switch.shown().cloned());
                let _ = reply.send(view);
            }
            Message::HistoryBoundary { reply } => {
                let _ = reply.send(self.conversation.history_boundary());
            }
            Message::ApproxBytes { reply } => {
                let _ = reply.send(self.conversation.approx_bytes());
            }
            Message::DropFullTexts { reply } => {
                let _ = reply.send(self.conversation.drop_full_texts());
            }
            Message::AppRequests { reply } => {
                let _ = reply.send(self.app_requests.values().cloned().collect());
            }
            Message::Ask { question, reply } => {
                let _ = reply.send(self.ask(question));
            }
            Message::TakenFromPlugin { reply } => {
                self.take_from_plugin();
                let _ = reply.send(());
            }
            Message::Seen { reply } => {
                let effects = self.conversation.seen(Timestamp::now());
                self.apply(effects).await;
                self.drain().await;
                let _ = reply.send(());
            }
            Message::Waiting { reply } => {
                let _ = reply.send(self.conversation.untaken());
            }
            Message::Close { reply } => {
                self.done();
                let _ = reply.send(());
            }
            #[cfg(all(feature = "fake", unix))]
            Message::Fault(fault) => match fault {
                crate::chat::probe::ChatFault::Panic => {
                    panic!("a test made a conversation's runner panic")
                }
                crate::chat::probe::ChatFault::Stop => self.is_done = true,
            },
        }
    }

    async fn command(
        &mut self,
        command: ViewerCommand,
        delivered: Vec<DeliveredImage>,
        is_next_step: bool,
    ) -> CommandOutcome {
        let host = std::sync::Arc::clone(&self.host);
        let saved = self
            .images
            .keep(&host, delivered)
            .await
            .map_err(|_| CommandRefused::Invalid(RequestError::Invalid("images")))?;
        let ids: Vec<String> = saved.iter().map(|image| image.image.id.clone()).collect();
        if let ChatAction::Send { text, .. } = &command.command.action {
            self.keep_text(SavedMessage {
                key: command.command.key.clone(),
                text: text.trim().to_owned(),
                images: saved,
            });
        }
        let input = if is_next_step {
            Input::NextStep(command)
        } else {
            Input::Command(command)
        };
        let outcome = self.feed(input).await.unwrap_or(Err(CommandRefused::Ended));
        if outcome.is_err() {
            self.images.discard(&host, &ids);
        }
        outcome
    }

    fn ask(&mut self, question: Question) -> Result<Answers, AskRefused> {
        if self.bridge.is_none() || !self.is_greeted || self.is_bridge_told {
            return Err(AskRefused::NotRunning);
        }
        if self.questions.is_full() {
            return Err(AskRefused::Busy);
        }
        let request_id = self.request_id('q');
        let command = question(request_id.clone());
        let answers = self.questions.listen(request_id, &command);
        self.write_bridge(&command);
        Ok(answers)
    }
}
