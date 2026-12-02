//! Carrying out what the engine asks (stage2.md, 誰執行效果): a line to the bridge, keys or a
//! paste into the terminal (checked once more), a timer, an image to Linux, `claude` started or
//! started again, the bridge closed.

pub(crate) mod images;
pub(crate) mod typing;

use cm_chat::conversation::Request;

use super::runner::Runner;

impl Runner {
    pub(crate) async fn perform(&mut self, request: Request) {
        match request {
            Request::Bridge(command) => self.write_bridge(&command),
            Request::Type(text) => self.type_in(&text),
            Request::StartTimer { timer, after_ms } => self.timers.start(timer, after_ms),
            Request::SaveImage { image } => {
                let host = std::sync::Arc::clone(&self.host);
                let command = self.images.command(&host, &image).await;
                self.write_bridge(&command);
            }
            Request::StartClaude(ready) => self.start_claude(ready).await,
            Request::Relaunch { mode } => self.relaunch(mode).await,
            Request::CloseBridge => {
                if let Some(bridge) = &self.bridge
                    && !self.host.is_closed()
                {
                    bridge.stop();
                }
            }
        }
    }

    /// Types into the terminal's input, in order with whatever a viewer types there.
    fn type_in(&mut self, text: &str) {
        let terminal = self.terminal.as_ref().filter(|link| !link.is_over);
        if let Err(refused) = typing::type_into(terminal, text) {
            self.counters.refused_types += 1;
            tracing::error!(host = %self.host.id, %refused, "refused to type into a chat's terminal");
        }
    }
}
