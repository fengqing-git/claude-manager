//! Linked and floating windows against a pretend app: one that listens or not, can be opened or
//! not, and takes windows over as its program would.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

use cm_platform::ipc::Listener;
use cm_plugin_channel::ErrorCode;
use cm_plugin_channel::official::windows::{OpenLinked, WindowEnd};
use cm_proto::{FloatingCorner, FloatingWindowEnd};
use pretty_assertions::assert_eq;
use serde_json::Value;

use super::linked::Taken;
use super::testing::FakeApp;
use super::*;
use crate::plugins::news::Following;

const PLUGIN: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
const OTHER: &str = "5f0c8a52-7c1e-4b0e-9a56-2d4c1f7b9e10";

/// What a plugin hears of a window: the event, the window and the reason.
type Told = (&'static str, String, String);

fn told(event: &'static str, about: &str, reason: &str) -> Told {
    (event, about.to_owned(), reason.to_owned())
}

/// Everything there is to hear now.
async fn heard(following: &mut Following) -> Vec<Told> {
    let mut heard = Vec::new();
    while let Ok(item) = tokio::time::timeout(Duration::from_millis(1), following.next()).await {
        let item = item.expect("in time");
        let closed: Value = serde_json::from_str(&item.json).unwrap();
        let about = closed.get("id").or_else(|| closed.get("page"));
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        heard.push((item.name, text(about.unwrap()), text(&closed["reason"])));
    }
    heard
}

struct Fixture {
    app: Arc<FakeApp>,
    news: Arc<News>,
    windows: Arc<Windows>,
    me: ProcessIdentity,
    ended: CancellationToken,
}

impl Fixture {
    /// With the app open (`listening` 1) or closed (0).
    fn new(listening: usize) -> Self {
        let app = FakeApp::new(listening);
        let news = Arc::new(News::default());
        let windows = Arc::new(Windows::new(Arc::clone(&news)));
        windows.attach(Arc::clone(&app) as Arc<dyn Around>);
        Self {
            app,
            news,
            windows,
            me: ProcessIdentity::of(std::process::id()).unwrap().unwrap(),
            ended: CancellationToken::new(),
        }
    }

    fn run_of<'a>(&'a self, plugin: &'a str) -> Run<'a> {
        Run {
            plugin,
            slug: "weather",
            name: "Weather",
            process: Some(&self.me),
            ended: &self.ended,
        }
    }

    fn run(&self) -> Run<'_> {
        self.run_of(PLUGIN)
    }

    /// Subscribes as the plugin does.
    fn follow(&self) -> Following {
        self.news
            .follow(PLUGIN, vec![LINKED_CLOSED, FLOATING_CLOSED])
    }

    /// An endpoint of `plugin`'s, with something listening there.
    fn endpoint(&self, plugin: &str) -> (String, Listener) {
        let endpoint = self.windows.new_endpoint(&self.run_of(plugin)).unwrap();
        let listener = Listener::bind(endpoint.endpoint.as_ref()).unwrap();
        (endpoint.endpoint, listener)
    }

    /// Opens a window of `plugin`'s, as the app's program `pid` takes it over.
    async fn open(&self, plugin: &str, pid: u32) -> (String, Taken) {
        let (endpoint, _listener) = self.endpoint(plugin);
        let run = self.run_of(plugin);
        let opening = self.windows.open_linked(&run, ask(&endpoint));
        let taking = async {
            loop {
                if let Some(waiting) = self.windows.list().linked.first() {
                    let taken = self.windows.take(&waiting.id, pid).expect("waiting");
                    return (waiting.id.clone(), taken);
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        let (opened, (id, taken)) = tokio::join!(opening, taking);
        let opened = opened.unwrap();
        assert_eq!((opened.id.as_str(), opened.pid), (id.as_str(), pid));
        (id, taken)
    }

    /// Opens the floating page of the plugin's.
    async fn float(&self) -> Result<(), ApiError> {
        let title = "Storm".to_owned();
        self.windows
            .open_floating(&self.run(), &page(), title)
            .await
    }

    /// The ids of the floating windows that should be open.
    fn floating(&self) -> Vec<String> {
        let floating = self.windows.list().floating;
        floating.into_iter().map(|window| window.id).collect()
    }

    /// The app says that the floating window `id` is gone.
    fn gone(&self, id: &str, reason: FloatingWindowEnd) {
        self.windows.floating_gone(&ClosedFloatingWindow {
            id: id.to_owned(),
            reason,
        });
    }
}

fn ask(endpoint: &str) -> OpenLinked {
    OpenLinked {
        endpoint: endpoint.to_owned(),
        title: "Ada's MacBook".to_owned(),
        banner_label: "“Ada”\n\u{202e}Lovelace".to_owned(),
    }
}

fn page() -> FloatingPage {
    FloatingPage {
        id: "storm".to_owned(),
        titles: BTreeMap::new(),
        width: 380,
        height: 196,
        corner: FloatingCorner::Auto,
    }
}

fn app_code(error: &ApiError) -> Option<&str> {
    error.app_code.as_deref()
}

#[tokio::test(start_paused = true)]
async fn a_linked_window_is_open_from_its_taking_over_to_its_end() {
    let fixture = Fixture::new(1);
    let mut plugin = fixture.follow();
    let mut other = fixture.news.follow(OTHER, vec![LINKED_CLOSED]);
    let (id, taken) = fixture.open(PLUGIN, 4242).await;
    assert_eq!(id.len(), 32);
    let window = taken.window;
    assert_eq!(window.server_pid, std::process::id());
    assert_eq!(window.plugin, PLUGIN);
    assert_eq!(window.title, "Ada's MacBook");
    assert_eq!(window.banner_label, "“Ada” Lovelace", "one plain line");
    assert_eq!(window.appearance, Appearance::Dark);
    assert!(fixture.windows.list().linked.is_empty());
    assert!(fixture.windows.take(&id, 4243).is_none(), "taken once");
    assert_eq!(fixture.app.opens(), 0);

    let socket = PathBuf::from(&window.endpoint);
    assert!(socket.exists());
    fixture.windows.linked_gone(&id, WindowEnd::ByPerson);
    fixture.windows.linked_gone(&id, WindowEnd::Lost);
    let closed = [told(LINKED_CLOSED, &id, "byPerson")];
    assert_eq!(heard(&mut plugin).await, closed, "once");
    assert_eq!(heard(&mut fixture.follow()).await, closed, "also later");
    assert!(heard(&mut other).await.is_empty());
    assert!(!socket.exists(), "its socket goes with it");
}

#[tokio::test(start_paused = true)]
async fn only_an_endpoint_the_plugin_was_given_opens_a_window() {
    let fixture = Fixture::new(1);
    let (endpoint, _listener) = fixture.endpoint(OTHER);
    let elsewhere = fixture.app.folder.path().join("elsewhere");
    let _own = Listener::bind(&elsewhere).unwrap();
    for address in [endpoint.as_str(), elsewhere.to_str().unwrap(), "", "/"] {
        let refused = fixture
            .windows
            .open_linked(&fixture.run(), ask(address))
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::Invalid, "{address}");
        assert_eq!(app_code(&refused), Some("endpoint_unknown"), "{address}");
    }
    assert!(fixture.windows.list().linked.is_empty());
}

#[tokio::test(start_paused = true)]
async fn refuses_what_does_not_fit_and_lets_the_endpoint_be_used_again() {
    let fixture = Fixture::new(1);
    let endpoint = fixture
        .windows
        .new_endpoint(&fixture.run())
        .unwrap()
        .endpoint;
    let long = "x".repeat(MAX_TEXT_CHARS + 1);
    for (field, text) in [
        ("title", ""),
        ("title", " \n"),
        ("title", "「」"),
        ("bannerLabel", &long),
        ("bannerLabel", "\u{200b}\u{3164}"),
        ("bannerLabel", "“\u{200b}」 \""),
    ] {
        let mut odd = ask(&endpoint);
        match field {
            "title" => odd.title = text.to_owned(),
            _ => odd.banner_label = text.to_owned(),
        }
        let refused = fixture
            .windows
            .open_linked(&fixture.run(), odd)
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::Invalid, "{text:?}");
        assert_eq!(refused.params["field"], field);
    }
    let missing = fixture
        .windows
        .open_linked(&fixture.run(), ask(&endpoint))
        .await
        .unwrap_err();
    assert_eq!(app_code(&missing), Some("endpoint_missing"));

    let _listener = Listener::bind(endpoint.as_ref()).unwrap();
    let mut other = fixture.me.clone();
    other.pid += 1;
    let run = Run {
        process: Some(&other),
        ..fixture.run()
    };
    let foreign = fixture
        .windows
        .open_linked(&run, ask(&endpoint))
        .await
        .unwrap_err();
    assert_eq!(foreign.code, ErrorCode::Denied);
    assert_eq!(app_code(&foreign), Some("endpoint_refused"));

    // Nobody of the app takes it over in time, and nobody can later.
    let unreachable = fixture
        .windows
        .open_linked(&fixture.run(), ask(&endpoint))
        .await
        .unwrap_err();
    assert_eq!(unreachable.code, ErrorCode::Unavailable);
    assert_eq!(app_code(&unreachable), Some("app_unreachable"));
    assert!(fixture.windows.list().linked.is_empty());
    let mut plugin = fixture.follow();
    assert!(heard(&mut plugin).await.is_empty(), "it never was open");
    assert!(fixture.windows.state().endpoints.has(endpoint.as_ref()));
}

#[tokio::test(start_paused = true)]
async fn opens_the_app_out_of_the_way_for_a_linked_window() {
    let fixture = Fixture::new(0);
    fixture.open(PLUGIN, 4242).await;
    assert_eq!(fixture.app.opens(), 1);

    let (endpoint, _listener) = fixture.endpoint(PLUGIN);
    for can_open in [true, false] {
        fixture.app.can_open.store(can_open, Ordering::SeqCst);
        let started = tokio::time::Instant::now();
        let refused = fixture
            .windows
            .open_linked(&fixture.run(), ask(&endpoint))
            .await
            .unwrap_err();
        assert_eq!(app_code(&refused), Some("app_unreachable"));
        // One that can't be opened is known of at once.
        let limit = if can_open { APP_LIMIT } else { APP_PATIENCE };
        assert!(started.elapsed() <= limit + Duration::from_millis(10));
    }
}

#[tokio::test(start_paused = true)]
async fn at_most_four_are_open_at_once() {
    let fixture = Fixture::new(1);
    let (first, _) = fixture.open(PLUGIN, 1).await;
    for pid in 2..=4 {
        fixture.open(OTHER, pid).await;
    }
    let (endpoint, _listener) = fixture.endpoint(PLUGIN);
    let refused = fixture
        .windows
        .open_linked(&fixture.run(), ask(&endpoint))
        .await
        .unwrap_err();
    assert_eq!(app_code(&refused), Some("too_many"));
    fixture.windows.linked_gone(&first, WindowEnd::ByPerson);
    fixture.open(PLUGIN, 5).await;
}

#[tokio::test(start_paused = true)]
async fn a_late_subscription_hears_of_the_last_eight_that_closed() {
    let fixture = Fixture::new(1);
    let mut closed = Vec::new();
    for pid in 1..=10 {
        let (id, _) = fixture.open(PLUGIN, pid).await;
        fixture.windows.linked_gone(&id, WindowEnd::Lost);
        closed.push(told(LINKED_CLOSED, &id, "lost"));
    }
    assert_eq!(heard(&mut fixture.follow()).await, closed[2..]);
}

#[tokio::test(start_paused = true)]
async fn a_plugin_closes_its_own_windows_alone() {
    let fixture = Fixture::new(1);
    let mut plugin = fixture.follow();
    let (mine, taken) = fixture.open(PLUGIN, 1).await;
    let (theirs, other) = fixture.open(OTHER, 2).await;
    let run = fixture.run();
    let refused = fixture.windows.close_linked(&run, &theirs).unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotFound);
    assert!(!other.ending.is_cancelled());

    fixture.windows.close_linked(&run, &mine).unwrap();
    assert!(taken.ending.is_cancelled());
    fixture.windows.close_linked(&run, &mine).unwrap();
    fixture.windows.close_linked(&run, "never was").unwrap();
    assert_eq!(
        heard(&mut plugin).await,
        [told(LINKED_CLOSED, &mine, "byPlugin")]
    );
}

#[tokio::test(start_paused = true)]
async fn everything_goes_with_the_plugins_program_and_nobody_is_told() {
    let fixture = Fixture::new(1);
    let (closed, _) = fixture.open(PLUGIN, 3).await;
    fixture.windows.linked_gone(&closed, WindowEnd::ByPerson);
    let (_, taken) = fixture.open(PLUGIN, 1).await;
    let (_, other) = fixture.open(OTHER, 2).await;
    let mut plugin = fixture.follow();
    heard(&mut plugin).await;
    let run = fixture.run();
    fixture.float().await.unwrap();
    let (endpoint, _listener) = fixture.endpoint(PLUGIN);
    let unused = fixture.windows.new_endpoint(&run).unwrap().endpoint;

    let opening = fixture.windows.open_linked(&run, ask(&endpoint));
    let ending = async {
        while fixture.windows.list().linked.is_empty() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        // As the plugin's supervisor does: the run's token first, then this.
        fixture.ended.cancel();
        fixture.windows.run_ended(PLUGIN);
    };
    let (opened, ()) = tokio::join!(opening, ending);
    assert_eq!(opened.unwrap_err().code, ErrorCode::Unavailable);

    assert!(taken.ending.is_cancelled());
    assert!(!other.ending.is_cancelled(), "another plugin's stays");
    assert_eq!(fixture.windows.list(), PluginWindows::default());
    assert_eq!(fixture.app.shown(), PluginWindows::default());
    assert!(heard(&mut plugin).await.is_empty());
    // Its next program hears nothing of this one's.
    assert!(heard(&mut fixture.follow()).await.is_empty());
    assert!(!PathBuf::from(&endpoint).exists());
    assert!(!fixture.windows.state().endpoints.has(unused.as_ref()));
    assert!(fixture.windows.new_endpoint(&run).is_err());
    assert!(fixture.float().await.is_err());
}

#[tokio::test(start_paused = true)]
async fn a_floating_window_shows_once_however_often_it_is_asked_for() {
    let fixture = Fixture::new(1);
    let mut plugin = fixture.follow();
    let run = fixture.run();
    for _ in 0..2 {
        fixture.float().await.unwrap();
    }
    let floating = fixture.windows.list().floating;
    assert_eq!(fixture.app.shown().floating, floating);
    assert_eq!(floating.len(), 1);
    assert_eq!(
        (floating[0].width, floating[0].height, &*floating[0].title),
        (380, 196, "Storm")
    );
    assert_eq!(fixture.app.opens(), 0);

    for _ in 0..2 {
        fixture.gone(&floating[0].id, FloatingWindowEnd::ByPerson);
    }
    let closed = [told(FLOATING_CLOSED, "storm", "byPerson")];
    assert_eq!(heard(&mut plugin).await, closed);
    assert_eq!(heard(&mut fixture.follow()).await, closed, "also later");

    // Open again: not among the closed any more, until the plugin closes it.
    fixture.float().await.unwrap();
    assert!(heard(&mut fixture.follow()).await.is_empty());
    fixture.windows.close_floating(&run, "storm");
    let closed = [told(FLOATING_CLOSED, "storm", "byPlugin")];
    assert_eq!(heard(&mut plugin).await, closed);
    assert!(fixture.windows.list().floating.is_empty());
    assert!(fixture.app.shown().floating.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_page_opened_again_is_another_window_which_the_first_ones_end_leaves_alone() {
    let fixture = Fixture::new(1);
    let mut plugin = fixture.follow();
    fixture.float().await.unwrap();
    let first = fixture.floating().remove(0);
    fixture.windows.close_floating(&fixture.run(), "storm");
    fixture.float().await.unwrap();
    let second = fixture.floating();
    assert!(second.len() == 1 && !second.contains(&first), "{second:?}");
    let closed = [told(FLOATING_CLOSED, "storm", "byPlugin")];
    assert_eq!(heard(&mut plugin).await, closed);

    // The app only now says what became of the first one.
    for reason in [FloatingWindowEnd::ByPerson, FloatingWindowEnd::Lost] {
        fixture.gone(&first, reason);
    }
    assert_eq!(fixture.floating(), second);
    assert!(heard(&mut plugin).await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn one_the_app_could_not_open_is_lost() {
    let fixture = Fixture::new(1);
    let mut plugin = fixture.follow();
    fixture.float().await.unwrap();
    fixture.gone(&fixture.floating()[0], FloatingWindowEnd::Lost);
    let closed = [told(FLOATING_CLOSED, "storm", "lost")];
    assert_eq!(heard(&mut plugin).await, closed);
    assert!(fixture.app.shown().floating.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_floating_window_brings_up_a_closed_app_and_waits_for_it() {
    let fixture = Fixture::new(0);
    fixture.float().await.unwrap();
    assert_eq!(fixture.app.opens(), 1);
    assert_eq!(fixture.windows.list().floating.len(), 1);

    // It comes in time, and later goes away for a while: the window is still wanted.
    tokio::time::sleep(APP_LIMIT - Duration::from_secs(1)).await;
    fixture.app.listening.send_replace(1);
    tokio::time::sleep(Duration::from_secs(60)).await;
    fixture.app.listening.send_replace(0);
    tokio::time::sleep(APP_LIMIT - Duration::from_secs(1)).await;
    fixture.app.listening.send_replace(1);
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert_eq!(fixture.windows.list().floating.len(), 1);

    // Gone for too long.
    fixture.app.listening.send_replace(0);
    tokio::time::sleep(APP_LIMIT + Duration::from_secs(1)).await;
    assert!(fixture.windows.list().floating.is_empty());
    assert_eq!(
        heard(&mut fixture.follow()).await,
        [told(FLOATING_CLOSED, "storm", "lost")]
    );
    assert_eq!(fixture.app.opens(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_app_that_only_connects_again_is_not_opened() {
    let fixture = Fixture::new(0);
    let connecting = async {
        tokio::time::sleep(APP_PATIENCE / 2).await;
        fixture.app.listening.send_replace(1);
    };
    let (opened, ()) = tokio::join!(fixture.float(), connecting);
    opened.unwrap();
    assert_eq!(fixture.app.opens(), 0);
}

#[tokio::test(start_paused = true)]
async fn without_an_app_to_open_nothing_floats() {
    let fixture = Fixture::new(0);
    fixture.app.can_open.store(false, Ordering::SeqCst);
    let refused = fixture.float().await.unwrap_err();
    assert_eq!(app_code(&refused), Some("app_unreachable"));
    assert!(fixture.windows.list().floating.is_empty());
    let mut plugin = fixture.follow();
    assert!(heard(&mut plugin).await.is_empty(), "it never was open");
}
