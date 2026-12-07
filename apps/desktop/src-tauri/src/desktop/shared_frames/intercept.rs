//! The channel interceptor and the page's offer of shared buffers.

use tauri::ipc::{CallbackFn, InvokeResponseBody};
use tauri::{Manager, Runtime, Url, Webview};

use super::decision::{Verdict, is_worth_fetching, judge};
use super::inline;
use super::registry::SharedFrames;
use super::webview2;
use crate::navigation;

/// A message the interceptor took, with everything the main thread needs to post it.
struct Job {
    channel: u32,
    index: usize,
    bytes: Vec<u8>,
}

/// Tauri's channel interceptor: takes a large frame of a desktop window whose page opted in
/// and posts it in shared memory. True when the message is taken; Tauri sends the others.
pub(crate) fn intercept<R: Runtime>(
    webview: &Webview<R>,
    callback: CallbackFn,
    index: usize,
    body: &InvokeResponseBody,
) -> bool {
    let Some(frames) = webview.try_state::<SharedFrames>() else {
        return false;
    };
    let gate = frames.gate(webview.label(), callback.0);
    let InvokeResponseBody::Raw(bytes) = body else {
        return false;
    };
    if judge(webview.label(), body, gate) != Verdict::Share {
        return false;
    }
    let job = Job {
        channel: callback.0,
        index,
        bytes: bytes.clone(),
    };
    let dev_url = navigation::dev_url(webview);
    let target = webview.clone();
    // The buffer has to be made on the webview's own thread. When that cannot be reached,
    // nothing was taken and Tauri's transfer sends the message.
    webview
        .with_webview(move |platform| deliver(&target, &platform, job, dev_url.as_ref()))
        .is_ok()
}

fn deliver<R: Runtime>(
    webview: &Webview<R>,
    platform: &tauri::webview::PlatformWebview,
    job: Job,
    dev_url: Option<&Url>,
) {
    let Some(frames) = webview.try_state::<SharedFrames>() else {
        return;
    };
    let label = webview.label();
    let posted = webview2::post(
        platform,
        &job.bytes,
        job.channel,
        job.index,
        |url| navigation::is_app_page(url, dev_url),
        frames.fault(),
    );
    let error = match posted {
        Ok(()) => {
            if frames.shared(label, job.channel) {
                tracing::info!(
                    window = label,
                    path = "shared",
                    "desktop frames go through shared memory"
                );
            }
            return;
        }
        Err(error) => error,
    };
    // A frame is only worth sending to a page that is still ours and still waiting for it.
    let wrong_page = matches!(error, webview2::PostError::WrongPage);
    if !is_worth_fetching(wrong_page, frames.gate(label, job.channel).ready) {
        tracing::warn!(
            window = label,
            %error,
            index = job.index,
            "dropped a frame: its page is gone or not the app's"
        );
        return;
    }
    let failure = frames.failed(label, job.channel);
    if failure.fallbacks == 1 || failure.fallbacks.is_multiple_of(64) {
        tracing::warn!(
            window = label,
            %error,
            fallbacks = failure.fallbacks,
            "a frame could not be shared; the page fetches it instead"
        );
    }
    if failure.tripped {
        tracing::warn!(
            window = label,
            path = "channel",
            "shared memory failed repeatedly; frames go the usual way from now on"
        );
    }
    hand_over_later(webview, &frames, job);
}

/// How often the shell tries to start the page's fetch of a kept frame.
const EVAL_ATTEMPTS: usize = 2;

/// Keeps the frame for the page to fetch under its own index and starts that fetch. When the
/// frame cannot be kept or the fetch cannot be started, the page is left on Tauri's own
/// transfer and loads again: the picture stops for a moment, and then goes on.
fn hand_over_later<R: Runtime>(webview: &Webview<R>, frames: &SharedFrames, job: Job) {
    let label = webview.label();
    let script = inline::script(job.channel, job.index);
    let (channel, index) = (job.channel, job.index);
    if !frames.stash(label, channel, index, job.bytes) {
        give_up(webview, frames, "too many frames waiting to be fetched");
        return;
    }
    for _ in 0..EVAL_ATTEMPTS {
        if webview.eval(script.as_str()).is_ok() {
            return;
        }
    }
    frames.take_stashed(label, channel, index);
    give_up(
        webview,
        frames,
        "could not start the page's fetch of a frame",
    );
}

fn give_up<R: Runtime>(webview: &Webview<R>, frames: &SharedFrames, reason: &str) {
    frames.degrade(webview.label());
    tracing::warn!(
        window = webview.label(),
        path = "channel",
        reason,
        "frames go the usual way from now on; loading the page again"
    );
    if let Err(error) = webview.reload() {
        tracing::warn!(window = webview.label(), %error, "could not load the page again");
    }
}

/// The page of `webview` attached with `channel`. With `requested`, and the switch on, checks
/// on the webview's thread that the runtime has what shared buffers need, and from then on
/// frames of that channel may go that way.
pub(crate) fn offer(webview: &Webview, channel: u32, requested: bool) {
    let Some(frames) = webview.try_state::<SharedFrames>() else {
        return;
    };
    let label = webview.label().to_owned();
    // A page that attaches again has a new channel; the old one's entry is stale.
    frames.forget(&label);
    if frames.is_plain(&label) {
        tracing::info!(window = %label, path = "channel", reason = "frames could not be fetched before", "desktop frames");
        return;
    }
    if !frames.enabled() {
        tracing::info!(window = %label, path = "channel", reason = "switched off", "desktop frames");
        return;
    }
    if !requested {
        tracing::info!(window = %label, path = "channel", reason = "page cannot receive shared buffers", "desktop frames");
        return;
    }
    let target = webview.clone();
    let scheduled = webview.with_webview(move |platform| {
        let Some(frames) = target.try_state::<SharedFrames>() else {
            return;
        };
        match webview2::probe(&platform) {
            Ok(()) => {
                frames.ready(&label, channel);
                tracing::info!(window = %label, path = "shared", "desktop frames may go through shared memory");
            }
            Err(error) => {
                tracing::warn!(window = %label, path = "channel", %error, "this WebView2 runtime cannot share buffers");
            }
        }
    });
    if let Err(error) = scheduled {
        tracing::warn!(%error, "could not reach the webview to check shared buffers");
    }
}
