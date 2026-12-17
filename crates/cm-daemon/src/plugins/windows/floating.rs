//! Floating windows: one of a plugin's pages in a small window above all others. The app's
//! shell shows what is listed here, also when it has to be opened for it first.

use std::collections::BTreeMap;
use std::sync::Arc;

use cm_plugin_channel::ApiError;
use cm_plugin_channel::official::windows::{FLOATING_CLOSED, FloatingClosed, WindowEnd};
use cm_proto::{ClosedFloatingWindow, FloatingCorner, FloatingWindow, FloatingWindowEnd};
use tokio_util::sync::CancellationToken;

use super::{APP_LIMIT, Around, Run, Windows, no_app, stopping};
use crate::plugins::news::Keep;

/// A page the manifest lets float.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FloatingPage {
    pub(crate) id: String,
    /// By language.
    pub(crate) titles: BTreeMap<String, String>,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) corner: FloatingCorner,
}

pub(super) struct Floating {
    pub(super) window: FloatingWindow,
    /// Cancelled once the window is gone.
    pub(super) gone: CancellationToken,
}

impl Windows {
    /// `ui.open` of a floating page; nothing changes while it is open.
    pub(crate) async fn open_floating(
        self: &Arc<Self>,
        run: &Run<'_>,
        page: &FloatingPage,
        title: String,
    ) -> Result<(), ApiError> {
        let around = self.around()?;
        let id = super::new_id();
        let gone = CancellationToken::new();
        {
            let mut state = self.state();
            if run.ended.is_cancelled() {
                return Err(stopping());
            }
            if state.floating.iter().any(|floating| {
                floating.window.plugin == run.plugin && floating.window.page == page.id
            }) {
                return Ok(());
            }
            state.floating.push(Floating {
                window: FloatingWindow {
                    id: id.clone(),
                    plugin: run.plugin.to_owned(),
                    slug: run.slug.to_owned(),
                    name: run.name.to_owned(),
                    page: page.id.clone(),
                    title,
                    width: page.width,
                    height: page.height,
                    corner: page.corner,
                },
                gone: gone.clone(),
            });
            self.news
                .forget(run.plugin, FLOATING_CLOSED, Some(&page.id));
            self.show(&state);
        }
        if !self.has_app(around.as_ref()).await {
            self.remove_floating(|window| window.id == id, None);
            return Err(no_app());
        }
        tokio::spawn(Arc::clone(self).watch_over(around, id, gone));
        Ok(())
    }

    /// Gives the window up once no app has been there to show it for [`APP_LIMIT`]; one that
    /// comes back in time shows it again.
    async fn watch_over(
        self: Arc<Self>,
        around: Arc<dyn Around>,
        id: String,
        gone: CancellationToken,
    ) {
        let mut listening = around.listening();
        let given_up = async {
            loop {
                let is_back = listening.wait_for(|count| *count > 0);
                if !matches!(tokio::time::timeout(APP_LIMIT, is_back).await, Ok(Ok(_))) {
                    return;
                }
                if listening.wait_for(|count| *count == 0).await.is_err() {
                    return;
                }
            }
        };
        tokio::select! {
            () = gone.cancelled() => {}
            () = given_up => {
                tracing::info!("no app showed a plugin's floating window in time");
                self.remove_floating(|window| window.id == id, Some(WindowEnd::Lost));
            }
        }
    }

    /// Takes the window `is_it` finds off the list, if it is there. With a `reason`, the plugin
    /// hears why.
    fn remove_floating(&self, is_it: impl Fn(&FloatingWindow) -> bool, reason: Option<WindowEnd>) {
        let mut state = self.state();
        let Some(at) = state
            .floating
            .iter()
            .position(|floating| is_it(&floating.window))
        else {
            return;
        };
        let Floating { window, gone } = state.floating.remove(at);
        gone.cancel();
        self.show(&state);
        if let Some(reason) = reason {
            // One for each page, of which a manifest has a few.
            let keep = Keep {
                about: &window.page,
                most: usize::MAX,
            };
            let closed = FloatingClosed {
                page: window.page.clone(),
                reason,
            };
            self.news
                .tell(&window.plugin, FLOATING_CLOSED, keep, &closed);
        }
    }

    /// `official.ui.close`.
    pub(crate) fn close_floating(&self, run: &Run<'_>, page: &str) {
        self.remove_floating(
            |window| window.plugin == run.plugin && window.page == page,
            Some(WindowEnd::ByPlugin),
        );
    }

    /// `plugin.windowClosed`. Nothing is left to do for one the plugin closed meanwhile, even
    /// if it opened the page again: that is another window.
    pub(super) fn floating_gone(&self, closed: &ClosedFloatingWindow) {
        let reason = match closed.reason {
            FloatingWindowEnd::ByPerson => WindowEnd::ByPerson,
            FloatingWindowEnd::Lost => WindowEnd::Lost,
        };
        self.remove_floating(|window| window.id == closed.id, Some(reason));
    }
}
