//! An account's desktop app already open in another Claude Manager app, on another computer or
//! in another window here: the daemon lets one app at a time show it, and refuses the others
//! (`desktop.open`, `busy`). Opening it here then asks the person whether to close it there
//! (`reason: open_elsewhere`); the refusal stays in the app's status until they answer, for a
//! main window that was not listening yet. If they confirm, the app quits in the account's Linux
//! as quitting it from its own menu does, so the app that showed it closes its windows as for
//! any quit app, and it opens here once the daemon lets it (`commands`). Only what every daemon
//! offers is used: a daemon from before needs no change.

pub(crate) mod commands;
mod pages;
mod quit;

use std::time::Duration;

use cm_model::DesktopApp;
use cm_proto::{ApiError, ErrorCode};
use tokio::time::Instant;

pub(super) use self::commands::open_where_admitted;
pub(crate) use self::pages::PendingPages;
use self::quit::Quit;
use super::session::Command;
use super::status::{self, AppKey, DesktopStatus, Phase};

/// `reason` of the refusal, for the main window to ask the person.
pub(crate) const OPEN_ELSEWHERE: &str = "open_elsewhere";
/// `reason` when the app is still open elsewhere after it was asked to quit there.
const NOT_CLOSED: &str = "not_closed";
/// How long taking an app over may take: a quit app's session in Linux ends only after a grace
/// for apps that restart themselves, 20 s for Claude Desktop.
const TAKE_OVER_LIMIT: Duration = Duration::from_secs(90);
/// How often opening is tried again while the app is still open elsewhere.
const RETRY_EVERY: Duration = Duration::from_secs(1);
/// How long before the app is asked to quit there again: it may have started there meanwhile.
const ASK_AGAIN_AFTER: Duration = Duration::from_secs(10);

/// The daemon's refusal of `desktop.open`, as it came or as a helper told it: the app is open
/// in another app already. The shell's own `busy` (a session still closing here) names no
/// account.
pub(super) fn is_refusal(error: &ApiError) -> bool {
    error.code == ErrorCode::Busy
        && error.param("account").is_some()
        && error
            .param("reason")
            .is_none_or(|reason| reason == OPEN_ELSEWHERE)
}

/// The refusal, as the main window hears it.
fn mark(error: ApiError) -> ApiError {
    error.with_param("reason", OPEN_ELSEWHERE)
}

pub(super) fn is_marked(error: &ApiError) -> bool {
    error.code == ErrorCode::Busy && error.param("reason") == Some(OPEN_ELSEWHERE)
}

fn not_closed(app: DesktopApp) -> ApiError {
    let error = ApiError::new(ErrorCode::Busy, "Claude Desktop is still open elsewhere")
        .with_param("reason", NOT_CLOSED);
    status::about(app, error)
}

/// How a session that did not open ends, and what the one who asked hears. Another app showing
/// the app is the person's to answer when they opened it; when the daemon wanted it seen, the
/// other app shows it, and nothing failed.
pub(super) fn not_opened(
    key: AppKey,
    asked: &Command,
    error: ApiError,
) -> (DesktopStatus, ApiError) {
    let error = status::about(key.app, error);
    if !is_refusal(&error) {
        return (DesktopStatus::failed(key, error.clone()), error);
    }
    let error = mark(error);
    let status = match asked {
        Command::Raise => DesktopStatus::new(key, Phase::Closed),
        _ => DesktopStatus::failed(key, error.clone()),
    };
    (status, error)
}

/// Opens with `open` once the app is no longer open elsewhere: `quit` asks it to quit there,
/// and again while it stays. It may have quit there since the person was asked, so opening is
/// tried first.
async fn when_free<T, Q, O>(
    app: DesktopApp,
    mut quit: impl FnMut() -> Q,
    mut open: impl FnMut() -> O,
) -> Result<T, ApiError>
where
    Q: Future<Output = Result<Quit, ApiError>>,
    O: Future<Output = Result<T, ApiError>>,
{
    let deadline = Instant::now() + TAKE_OVER_LIMIT;
    match open().await {
        Err(error) if is_refusal(&error) => {}
        opened => return opened,
    }
    loop {
        let quit = tokio::time::timeout_at(deadline, quit())
            .await
            .map_err(|_| not_closed(app))??;
        tracing::info!(%app, ?quit, "asked the desktop app to quit where it is open");
        let asked = Instant::now();
        loop {
            // Even once its session ended, the daemon lets go of it a moment later.
            tokio::time::sleep(RETRY_EVERY).await;
            match open().await {
                Err(error) if is_refusal(&error) => {}
                opened => return opened,
            }
            if Instant::now() >= deadline {
                return Err(not_closed(app));
            }
            if asked.elapsed() >= ASK_AGAIN_AFTER {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn refusal() -> ApiError {
        ApiError::new(
            ErrorCode::Busy,
            "Google Chrome is already open for this account",
        )
        .with_param("account", "w1")
        .with_param("app", "chrome")
    }

    #[test]
    fn tells_the_daemons_refusal_from_a_session_still_closing_here() {
        assert!(is_refusal(&refusal()));
        assert!(!is_refusal(&super::super::sessions::still_closing()));
        assert!(!is_refusal(&ApiError::disconnected()));
        let marked = mark(refusal());
        assert!(is_marked(&marked));
        assert_eq!(marked.param("account"), Some("w1"));
        assert!(is_refusal(&marked), "as a helper tells it");
        assert!(!is_marked(&refusal()));
        assert!(!is_refusal(&not_closed(DesktopApp::Chrome)));
        assert!(!is_marked(&not_closed(DesktopApp::Chrome)));
    }

    #[test]
    fn asks_the_person_about_an_app_another_app_shows() {
        let key = AppKey::new(cm_model::InstanceId::generate(), DesktopApp::Chrome);
        let (status, error) = not_opened(key, &Command::Open, refusal());
        assert_eq!(error.param("reason"), Some(OPEN_ELSEWHERE));
        assert_eq!(error.param("account"), Some("w1"));
        assert_eq!(status, DesktopStatus::failed(key, error.clone()));

        // Wanted by the daemon, it shows in the app that has it.
        let (status, error) = not_opened(key, &Command::Raise, refusal());
        assert_eq!(status, DesktopStatus::new(key, Phase::Closed));
        assert_eq!(error.param("reason"), Some(OPEN_ELSEWHERE));

        // Any other failure is one, said as ever.
        let (status, error) = not_opened(key, &Command::Open, ApiError::disconnected());
        assert_eq!(error.param("reason"), None);
        assert_eq!(status, DesktopStatus::failed(key, error));
    }

    /// Counts the calls of `answer`.
    fn counted<T>(
        calls: &Cell<u32>,
        answer: impl Fn(u32) -> Result<T, ApiError>,
    ) -> impl FnMut() -> std::future::Ready<Result<T, ApiError>> {
        move || {
            calls.set(calls.get() + 1);
            std::future::ready(answer(calls.get()))
        }
    }

    #[tokio::test(start_paused = true)]
    async fn opens_once_the_app_quit_there() {
        let (quits, opens) = (Cell::new(0), Cell::new(0));
        let opened = when_free(
            DesktopApp::Chrome,
            counted(&quits, |_| Ok(Quit::Ended)),
            // Refused first; the daemon lets go of the other app's session a moment after it
            // ended.
            counted(
                &opens,
                |n| if n < 3 { Err(refusal()) } else { Ok("opened") },
            ),
        )
        .await;
        assert_eq!(opened.unwrap(), "opened");
        assert_eq!((quits.get(), opens.get()), (1, 3));
    }

    #[tokio::test(start_paused = true)]
    async fn opens_at_once_when_it_quit_there_meanwhile() {
        let (quits, opens) = (Cell::new(0), Cell::new(0));
        let opened = when_free(
            DesktopApp::Chrome,
            counted(&quits, |_| Ok(Quit::Ended)),
            counted(&opens, |_| Ok(())),
        )
        .await;
        assert!(opened.is_ok());
        assert_eq!((quits.get(), opens.get()), (0, 1), "nothing to quit");
    }

    #[tokio::test(start_paused = true)]
    async fn opens_when_nothing_holds_it_any_more() {
        let (quits, opens) = (Cell::new(0), Cell::new(0));
        let opened = when_free(
            DesktopApp::Claude,
            counted(&quits, |_| Ok(Quit::NoneFound)),
            counted(&opens, |n| if n < 2 { Err(refusal()) } else { Ok(()) }),
        )
        .await;
        assert!(opened.is_ok());
        assert_eq!((quits.get(), opens.get()), (1, 2));
    }

    #[tokio::test(start_paused = true)]
    async fn a_failure_to_quit_it_there_is_the_answer() {
        let (quits, opens) = (Cell::new(0), Cell::new(0));
        let failed = when_free(
            DesktopApp::Claude,
            counted(&quits, |_| {
                Err(ApiError::new(ErrorCode::FolderNotShared, "not shared"))
            }),
            counted(&opens, |_| Err::<(), _>(refusal())),
        )
        .await;
        assert_eq!(failed.unwrap_err().code, ErrorCode::FolderNotShared);
        assert_eq!((quits.get(), opens.get()), (1, 1));
    }

    #[tokio::test(start_paused = true)]
    async fn other_failures_to_open_are_the_answer() {
        let (quits, opens) = (Cell::new(0), Cell::new(0));
        let failed = when_free(
            DesktopApp::Claude,
            counted(&quits, |_| Ok(Quit::Ended)),
            counted(&opens, |n| {
                if n < 2 {
                    Err::<(), _>(refusal())
                } else {
                    Err(ApiError::disconnected())
                }
            }),
        )
        .await;
        assert_eq!(failed.unwrap_err().code, ErrorCode::Disconnected);
        assert_eq!((quits.get(), opens.get()), (1, 2));
    }

    #[tokio::test(start_paused = true)]
    async fn gives_up_on_an_app_that_stays_open_there() {
        let (quits, opens) = (Cell::new(0), Cell::new(0));
        let started = Instant::now();
        let failed = when_free(
            DesktopApp::Chrome,
            counted(&quits, |_| Ok(Quit::NoneFound)),
            counted(&opens, |_| Err::<(), _>(refusal())),
        )
        .await
        .unwrap_err();
        assert_eq!(failed.code, ErrorCode::Busy);
        assert_eq!(failed.param("reason"), Some(NOT_CLOSED));
        assert!(
            failed.message.contains("Google Chrome"),
            "{}",
            failed.message
        );
        assert!(started.elapsed() >= TAKE_OVER_LIMIT);
        // Asked again now and then, not at every try.
        let asked = quits.get();
        assert!((8..=10).contains(&asked), "{asked}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_quit_that_never_answers_ends_at_the_limit() {
        let opens = Cell::new(0);
        let failed = when_free(
            DesktopApp::Claude,
            std::future::pending::<Result<Quit, ApiError>>,
            counted(&opens, |_| Err::<(), _>(refusal())),
        )
        .await
        .unwrap_err();
        assert_eq!(failed.param("reason"), Some(NOT_CLOSED));
        assert_eq!(opens.get(), 1, "tried once before asking");
    }
}
