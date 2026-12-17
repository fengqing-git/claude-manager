use std::io::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use cm_proto::{PluginBlockAction, PublisherTier};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::{Notify, watch as channel};
use zip::write::SimpleFileOptions;

use super::*;
use crate::plugins::dev::report::Report;
use crate::plugins::install::folder_plugin_id;
use crate::plugins::install::ports::RunState;
use crate::plugins::install::testing::{Harness, ID, Package, SLUG, eventually};

const PERSON: &str = "person-1";

struct FakeDevelopers {
    person: Mutex<Option<Option<String>>>,
    answer: Mutex<Lookup>,
    /// How long the store takes to answer.
    takes: Mutex<Duration>,
    changes: channel::Sender<u64>,
    asked: AtomicUsize,
}

impl FakeDevelopers {
    fn new(answer: Lookup) -> Arc<Self> {
        Arc::new(Self {
            person: Mutex::new(Some(Some(PERSON.into()))),
            answer: Mutex::new(answer),
            takes: Mutex::new(Duration::ZERO),
            changes: channel::Sender::new(0),
            asked: AtomicUsize::new(0),
        })
    }

    fn answer(&self, answer: Lookup) {
        *guard(&self.answer) = answer;
    }

    fn sign_in(&self, person: Option<&str>) {
        *guard(&self.person) = person.map(|person| Some(person.to_owned()));
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl Developers for FakeDevelopers {
    fn signed_in(&self) -> Option<Option<String>> {
        guard(&self.person).clone()
    }

    fn changes(&self) -> Option<channel::Receiver<u64>> {
        Some(self.changes.subscribe())
    }

    async fn me(&self) -> Lookup {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let takes = *guard(&self.takes);
        if !takes.is_zero() {
            tokio::time::sleep(takes).await;
        }
        guard(&self.answer).clone()
    }
}

struct FakeVerifier {
    refuses: Mutex<Option<ErrorCode>>,
    asked: AtomicUsize,
}

#[async_trait]
impl Verifier for FakeVerifier {
    async fn verify(&self) -> Result<(), ApiError> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        match *guard(&self.refuses) {
            Some(code) => Err(ApiError::new(code, "not verified")),
            None => Ok(()),
        }
    }
}

/// Builds the plugin in a folder: `cm-plugin.json` is its manifest, `src/lib.rs` becomes its
/// component, and a source with `broken` in it does not compile.
#[derive(Default)]
struct FakePacker {
    calls: AtomicUsize,
    sdks: Mutex<Vec<Option<PathBuf>>>,
    hold: Mutex<Option<Arc<Notify>>>,
}

#[async_trait]
impl Packer for FakePacker {
    async fn pack(
        &self,
        request: &PackRequest,
        events: &(dyn Fn(ToolEvent) + Send + Sync),
        cancel: &CancellationToken,
    ) -> PackEnd {
        self.calls.fetch_add(1, Ordering::SeqCst);
        guard(&self.sdks).push(request.sdk.clone());
        events(ToolEvent::Start(DevBuildStep::Check));
        let hold = guard(&self.hold).clone();
        if let Some(hold) = hold {
            tokio::select! {
                () = hold.notified() => {}
                () = cancel.cancelled() => return PackEnd::Cancelled,
            }
        }
        events(ToolEvent::End {
            step: DevBuildStep::Check,
            ok: true,
            millis: 4,
        });
        events(ToolEvent::Start(DevBuildStep::Build));
        events(ToolEvent::Line("Compiling weather_helper v1.2.0".into()));
        let manifest = std::fs::read_to_string(request.folder.join("cm-plugin.json")).unwrap();
        let parsed: Value = serde_json::from_str(&manifest).unwrap();
        let plugin = json!({"slug": parsed["slug"], "version": parsed["version"]});
        let source = std::fs::read_to_string(request.folder.join("src/lib.rs")).unwrap();
        if source.contains("broken") {
            events(ToolEvent::Diagnostic(DevProblem {
                code: "compiler".into(),
                severity: DevSeverity::Error,
                message: "expected `;`, found `}`".into(),
                file: Some(request.folder.join("src/lib.rs").to_string_lossy().into()),
                line: Some(1),
                column: Some(9),
            }));
            return report(json!({
                "format": 1, "outcome": "error", "plugin": plugin,
                "error": {"code": "build_failed", "message": "cargo build failed", "log": "error: could not compile"}
            }));
        }
        events(ToolEvent::End {
            step: DevBuildStep::Build,
            ok: true,
            millis: 40,
        });
        let mut files: Vec<(String, Vec<u8>)> = Package::new("1.2.0", 1)
            .files
            .into_iter()
            .filter(|(path, _)| path != "plugin.wasm")
            .collect();
        files.push(("plugin.wasm".into(), source.into_bytes()));
        files.push(("cm-plugin.json".into(), manifest.into_bytes()));
        files.sort();
        let zip = request.out.join("weather-helper.zip");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
        for (path, bytes) in &files {
            writer
                .start_file(path.as_str(), SimpleFileOptions::default())
                .unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
        let bytes = std::fs::read(&zip).unwrap();
        let listed: Vec<Value> = files
            .iter()
            .map(|(path, bytes)| json!({"path": path, "size": bytes.len(), "sha256": hex(bytes)}))
            .collect();
        report(json!({
            "format": 1, "outcome": "ok", "plugin": plugin, "problems": [],
            "artifacts": [{"kind": "package", "file": zip, "size": bytes.len(), "sha256": hex(&bytes), "files": listed}]
        }))
    }
}

fn report(value: Value) -> PackEnd {
    PackEnd::Report(Box::new(Report::parse(&value.to_string()).unwrap()))
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn developer() -> Developer {
    Developer {
        id: "b7d1e3c4-90ab-4c2d-8e6f-1a2b3c4d5e6f".into(),
        name: "Sky Studio".into(),
        tier: PublisherTier::Regular,
        suspended: false,
    }
}

struct Bench {
    harness: Harness,
    developers: Arc<FakeDevelopers>,
    verifier: Arc<FakeVerifier>,
    packer: Arc<FakePacker>,
    dev: Arc<DevMode>,
    /// The plugin's folder, outside the app's.
    source: tempfile::TempDir,
}

const FAST: Timing = Timing {
    look_every: Duration::from_millis(20),
    quiet: Duration::from_millis(120),
    check_every: Duration::ZERO,
    publish_every: Duration::ZERO,
};

impl Bench {
    async fn new() -> Self {
        Self::timed(FAST).await
    }

    async fn timed(timing: Timing) -> Self {
        let harness = Harness::new().await;
        let developers = FakeDevelopers::new(Lookup::Developer(developer()));
        let verifier = Arc::new(FakeVerifier {
            refuses: Mutex::new(None),
            asked: AtomicUsize::new(0),
        });
        let packer = Arc::new(FakePacker::default());
        let dev = dev_mode(&harness, &developers, &verifier, &packer, timing);
        let source = tempfile::tempdir().unwrap();
        write_plugin(source.path(), &[]);
        Self {
            harness,
            developers,
            verifier,
            packer,
            dev,
            source,
        }
    }

    fn folder(&self) -> String {
        std::fs::canonicalize(self.source.path())
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }

    /// Turns developer mode on, then loads the plugin's folder.
    async fn loaded(&self) -> String {
        self.dev.set_enabled(true).await.unwrap();
        self.load().await
    }

    /// Loaded, and built again only when asked.
    async fn loaded_by_hand(&self) -> String {
        let id = self.loaded().await;
        self.dev.set_auto_reload(&id, false).await.unwrap();
        id
    }

    /// Waits up to 20 seconds, the computer being busy, until build `build` of the first plugin
    /// runs and the build that made it has ended.
    async fn until_build(&self, build: u32) {
        for _ in 0..400 {
            let status = self.dev.status();
            let runs = status
                .plugins
                .first()
                .is_some_and(|plugin| plugin.build == build);
            let ended = status
                .build
                .is_some_and(|last| last.state != DevBuildState::Running);
            if runs && ended {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("no build {build}: {:?}", self.dev.status());
    }

    async fn load(&self) -> String {
        let result = self.dev.build_folder(&self.folder()).await.unwrap();
        assert_eq!(result.build.state, DevBuildState::Succeeded, "{result:?}");
        let preview = result.preview.expect("the install panel, the first time");
        self.dev
            .install(&preview.plugin.package, Vec::new())
            .await
            .unwrap();
        preview.plugin.id
    }

    fn state(&self, id: &str) -> Option<RunState> {
        self.harness.runner.state(id)
    }

    fn builds(&self) -> usize {
        self.packer.calls.load(Ordering::SeqCst)
    }
}

fn dev_mode(
    harness: &Harness,
    developers: &Arc<FakeDevelopers>,
    verifier: &Arc<FakeVerifier>,
    packer: &Arc<FakePacker>,
    timing: Timing,
) -> Arc<DevMode> {
    let clock = Arc::clone(&harness.clock);
    let language = Arc::clone(&harness.language);
    DevMode::new(Setup {
        data_dir: harness.folder.path().to_owned(),
        installer: Arc::clone(&harness.installer),
        developers: Arc::clone(developers) as Arc<dyn Developers>,
        verifier: Arc::clone(verifier) as Arc<dyn Verifier>,
        packer: Arc::clone(packer) as Arc<dyn Packer>,
        events: harness.events.clone(),
        language: Box::new(move || *guard(&language)),
        timing,
        clock: Box::new(move || *guard(&clock)),
    })
}

/// A plugin's folder with [`SLUG`]'s manifest, changed by `more` permissions.
fn write_plugin(folder: &Path, more: &[&str]) {
    let mut manifest = Package::new("1.2.0", 1).manifest;
    for scope in more {
        manifest["permissions"]
            .as_array_mut()
            .unwrap()
            .push(json!({"scope": scope}));
    }
    std::fs::write(folder.join("cm-plugin.json"), manifest.to_string()).unwrap();
    std::fs::create_dir_all(folder.join("src")).unwrap();
    if !folder.join("src/lib.rs").exists() {
        std::fs::write(folder.join("src/lib.rs"), "fn main() {}").unwrap();
    }
}

fn code(error: &ApiError) -> (ErrorCode, Option<&str>) {
    (error.code, error.param("reason"))
}

#[tokio::test]
async fn a_person_who_is_no_developer_cannot_turn_it_on() {
    let bench = Bench::new().await;
    bench.developers.answer(Lookup::NotDeveloper);
    let refused = bench.dev.set_enabled(true).await.unwrap_err();
    assert_eq!(
        code(&refused),
        (ErrorCode::NotDeveloper, Some("notDeveloper"))
    );
    bench
        .developers
        .answer(Lookup::Unreachable("offline".into()));
    let refused = bench.dev.set_enabled(true).await.unwrap_err();
    assert_eq!(
        code(&refused).1,
        Some("notDeveloper"),
        "the store's last word stands"
    );
    let mut suspended = developer();
    suspended.suspended = true;
    bench.developers.answer(Lookup::Developer(suspended));
    let refused = bench.dev.set_enabled(true).await.unwrap_err();
    assert_eq!(code(&refused), (ErrorCode::NotDeveloper, Some("suspended")));
    bench.developers.sign_in(None);
    let refused = bench.dev.set_enabled(true).await.unwrap_err();
    assert_eq!(code(&refused), (ErrorCode::NotDeveloper, Some("signedOut")));

    assert_eq!(
        bench.verifier.asked.load(Ordering::SeqCst),
        0,
        "never asked the system"
    );
    assert!(!bench.harness.installer.folders_allowed());
    bench.dev.check().await;
    let status = bench.dev.status();
    assert!(!status.enabled);
    assert_eq!(status.access, DevAccess::SignedOut);
    let refused = bench.dev.build_folder(&bench.folder()).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::DeveloperModeOff);
}

#[tokio::test]
async fn it_does_not_turn_on_without_the_systems_verification() {
    let bench = Bench::new().await;
    for answer in [ErrorCode::PresenceUnavailable, ErrorCode::Cancelled] {
        *guard(&bench.verifier.refuses) = Some(answer);
        let refused = bench.dev.set_enabled(true).await.unwrap_err();
        assert_eq!(refused.code, answer);
        assert!(!bench.dev.status().enabled);
        assert!(!bench.harness.installer.folders_allowed());
        let saved = Mode::load(&bench.harness.plugins().join("developer.json"));
        assert!(!saved.enabled);
    }
    assert_eq!(bench.verifier.asked.load(Ordering::SeqCst), 2);

    *guard(&bench.verifier.refuses) = None;
    let status = bench.dev.set_enabled(true).await.unwrap();
    assert!(status.enabled);
    assert_eq!(
        (status.access, status.tier),
        (DevAccess::Developer, Some(PublisherTier::Regular))
    );
    let saved = Mode::load(&bench.harness.plugins().join("developer.json"));
    assert_eq!(
        (saved.enabled, saved.person.as_deref()),
        (true, Some(PERSON))
    );
}

#[tokio::test]
async fn it_goes_off_by_itself_when_the_person_is_no_longer_a_developer() {
    let bench = Bench::new().await;
    let id = bench.loaded().await;
    assert_eq!(bench.state(&id), Some(RunState::Running));

    bench
        .developers
        .answer(Lookup::Unreachable("offline".into()));
    bench.dev.check().await;
    assert!(
        bench.dev.status().enabled,
        "the store's last word stands while it can't be asked"
    );

    bench.developers.answer(Lookup::NotDeveloper);
    bench.dev.check().await;
    let status = bench.dev.status();
    assert_eq!(
        (status.enabled, status.turned_off),
        (false, Some(DevTurnedOff::NotDeveloper))
    );
    assert_eq!(bench.state(&id), Some(RunState::Stopped));
    assert_eq!(status.plugins.len(), 1, "the plugin stays, stopped");
    assert!(bench.harness.plugins().join(&id).join("1.2.0+1").is_dir());
    let saved = Mode::load(&bench.harness.plugins().join("developer.json"));
    assert_eq!(saved.turned_off, Some(DevTurnedOff::NotDeveloper));
    let refused = bench
        .harness
        .installer
        .set_enabled(&id, true)
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::DeveloperModeOff);
}

#[tokio::test]
async fn it_goes_off_when_the_person_signs_out_or_someone_else_signs_in() {
    let bench = Bench::new().await;
    let id = bench.loaded().await;
    bench.developers.sign_in(Some("person-2"));
    bench.dev.check().await;
    assert_eq!(
        bench.dev.status().turned_off,
        Some(DevTurnedOff::OtherPerson)
    );
    assert_eq!(bench.state(&id), Some(RunState::Stopped));

    bench.developers.sign_in(Some(PERSON));
    bench.dev.set_enabled(true).await.unwrap();
    assert_eq!(bench.state(&id), Some(RunState::Running), "started again");
    bench.developers.sign_in(None);
    bench.dev.check().await;
    let status = bench.dev.status();
    assert_eq!(
        (status.enabled, status.turned_off, status.access),
        (false, Some(DevTurnedOff::SignedOut), DevAccess::SignedOut)
    );
    assert_eq!(bench.state(&id), Some(RunState::Stopped));
}

#[tokio::test(start_paused = true)]
async fn the_app_asking_has_the_store_asked_again_once_its_word_is_a_minute_old() {
    let bench = Bench::timed(Timing::APP).await;
    let store = &bench.developers;
    bench.dev.check().await;
    assert_eq!(store.asked(), 1);

    tokio::time::sleep(Duration::from_secs(59)).await;
    store.answer(Lookup::NotDeveloper);
    *guard(&store.takes) = Duration::from_secs(5);
    bench.dev.refresh_if_stale();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(store.asked(), 1, "its word is still fresh");

    for _ in 0..4 {
        bench.dev.refresh_if_stale();
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(store.asked(), 2, "asked once at a time");
        assert_eq!(bench.dev.status().access, DevAccess::Developer);
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(bench.dev.status().access, DevAccess::NotDeveloper);
    assert_eq!(store.asked(), 2, "one answer is enough for all who waited");

    store.answer(Lookup::Unreachable("offline".into()));
    tokio::time::sleep(Duration::from_secs(60)).await;
    for _ in 0..2 {
        bench.dev.refresh_if_stale();
        tokio::time::sleep(Duration::from_secs(10)).await;
        assert_eq!(store.asked(), 3, "no answer is not asked for at once again");
    }
}

#[tokio::test(start_paused = true)]
async fn by_itself_it_asks_the_store_every_ten_minutes_whatever_the_app_asked() {
    let bench = Bench::timed(Timing::APP).await;
    let store = &bench.developers;
    let minutes = |count: u64| tokio::time::sleep(Duration::from_secs(count * 60));
    let follower = tokio::spawn(Arc::clone(&bench.dev).follow());
    minutes(2).await;
    assert_eq!(store.asked(), 1, "when it starts");
    store.changes.send_modify(|count| *count += 1);
    minutes(1).await;
    assert_eq!(store.asked(), 1, "the same person is signed in");

    minutes(7).await;
    bench.dev.refresh_if_stale();
    minutes(1).await;
    assert_eq!(store.asked(), 2, "the app asked");
    minutes(2).await;
    assert_eq!(store.asked(), 3, "ten minutes after the last look");
    minutes(8).await;
    assert_eq!(store.asked(), 3);
    minutes(2).await;
    assert_eq!(store.asked(), 4, "and ten minutes later");
    follower.abort();
}

#[tokio::test]
async fn signed_out_its_plugins_stop_and_a_change_builds_nothing_until_it_is_on_again() {
    let bench = Bench::new().await;
    let id = bench.loaded().await;
    let installer = &bench.harness.installer;

    // The installer hears of the sign-out before developer mode does.
    installer.sign_out().await;
    assert_eq!(bench.state(&id), Some(RunState::Stopped));
    std::fs::write(bench.source.path().join("src/lib.rs"), "fn main() { 2; }").unwrap();
    bench.dev.folder_changed(&id);
    tokio::time::sleep(FAST.quiet * 5).await;
    assert_eq!(
        bench.builds(),
        1,
        "nothing is built while nobody is signed in"
    );

    // Someone else signs in before developer mode goes off: it does not run for them.
    bench.developers.sign_in(Some("person-2"));
    installer.sign_in().await;
    assert_eq!(bench.state(&id), Some(RunState::Stopped));
    bench.dev.check().await;
    assert_eq!(
        bench.dev.status().turned_off,
        Some(DevTurnedOff::OtherPerson)
    );
    tokio::time::sleep(FAST.quiet * 5).await;
    assert_eq!(bench.builds(), 1);

    // The developer again, who turns it on: it runs, and the change is built once.
    bench.developers.sign_in(Some(PERSON));
    bench.dev.set_enabled(true).await.unwrap();
    bench.until_build(2).await;
    assert_eq!(bench.state(&id), Some(RunState::Running));
    assert_eq!(bench.builds(), 2);
}

#[tokio::test]
async fn its_name_is_in_the_apps_language_as_a_store_plugins_is() {
    let bench = Bench::new().await;
    let file = bench.source.path().join("cm-plugin.json");
    let mut manifest: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    manifest["names"] = json!({"zh-CN": "天气小帮手", "zh-TW": "天氣小幫手"});
    std::fs::write(&file, manifest.to_string()).unwrap();
    *guard(&bench.harness.language) = Language::ZhCn;
    bench.dev.set_enabled(true).await.unwrap();
    let result = bench.dev.build_folder(&bench.folder()).await.unwrap();
    let preview = result.preview.expect("the install panel");
    assert_eq!(preview.plugin.name, "天气小帮手");
    bench
        .dev
        .install(&preview.plugin.package, Vec::new())
        .await
        .unwrap();
    assert_eq!(bench.dev.status().plugins[0].name, "天气小帮手");
    assert_eq!(bench.harness.installer.view().plugins[0].name, "天气小帮手");

    let (preferences, changes) = channel::channel(0_u32);
    let follower = tokio::spawn(Arc::clone(&bench.dev).follow_language(changes));
    tokio::task::yield_now().await;
    let mut events = bench.harness.events.subscribe();
    *guard(&bench.harness.language) = Language::Ja;
    preferences.send_replace(1);
    let told = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(Event::PluginDevChanged(status)) = events.recv().await {
                return status;
            }
        }
    })
    .await
    .expect("told again");
    assert_eq!(
        told.plugins[0].name, "Weather Helper",
        "the manifest's name where it has none in the language"
    );
    follower.abort();
}

#[tokio::test]
async fn after_a_restart_its_plugins_wait_for_the_store_to_say_who_is_signed_in() {
    let bench = Bench::new().await;
    let id = bench.loaded().await;
    let Bench {
        harness,
        developers,
        verifier,
        packer,
        source,
        ..
    } = bench;
    let harness = harness.restart().await;
    assert_eq!(harness.runner.state(&id), None, "nothing started by itself");
    let dev = dev_mode(&harness, &developers, &verifier, &packer, FAST);
    assert!(dev.status().enabled);
    dev.check().await;
    assert_eq!(harness.runner.state(&id), Some(RunState::Running));
    assert_eq!(
        verifier.asked.load(Ordering::SeqCst),
        1,
        "verified once, when turned on"
    );
    drop(source);
}

/// The release `id` runs as, changed on disk: its manifest and the document the app keeps
/// beside it, which nobody signed.
fn change_kept(harness: &Harness, id: &str, change: fn(&Path, &mut Value, &mut Value)) {
    let release = harness.plugins().join(id).join("1.2.0+1");
    let read = |name: &str| -> Value {
        serde_json::from_slice(&std::fs::read(release.join(name)).unwrap()).unwrap()
    };
    let (mut manifest, mut kept) = (read("cm-plugin.json"), read(".cm-package.json"));
    change(&release, &mut manifest, &mut kept["document"]);
    std::fs::write(release.join("cm-plugin.json"), manifest.to_string()).unwrap();
    std::fs::write(release.join(".cm-package.json"), kept.to_string()).unwrap();
}

#[tokio::test]
async fn one_changed_on_disk_to_be_an_official_one_does_not_start_again() {
    let changes: [fn(&Path, &mut Value, &mut Value); 3] = [
        |_, _, document| document["developer"]["tier"] = json!("official"),
        |_, _, document| document["permissions"] = json!(["backend.token"]),
        // All it takes to be an official plugin with a program of its own.
        |release, manifest, document| {
            let path = "bin/aarch64-apple-darwin/weather_helper";
            std::fs::create_dir_all(release.join(path).parent().unwrap()).unwrap();
            std::fs::write(release.join(path), b"#!another").unwrap();
            manifest["native"] = json!(true);
            document["native"] = json!(true);
            document["targets"] = json!(["aarch64-apple-darwin"]);
            document["developer"]["tier"] = json!("official");
            document["permissions"] = json!(["sessions.host"]);
            let program = json!({"path": path, "size": 9, "sha256": hex(b"#!another")});
            document["files"].as_array_mut().unwrap().push(program);
        },
    ];
    for (at, change) in changes.into_iter().enumerate() {
        let bench = Bench::new().await;
        let id = bench.loaded_by_hand().await;
        change_kept(&bench.harness, &id, change);
        let harness = bench.harness.restart().await;
        let (developers, verifier) = (&bench.developers, &bench.verifier);
        let dev = dev_mode(&harness, developers, verifier, &bench.packer, FAST);
        dev.check().await;
        assert!(dev.status().enabled, "{at}");
        assert_eq!(harness.runner.state(&id), None, "{at}: it did not start");
        assert!(harness.runner.last_start().is_none(), "{at}");
        let lines = harness.installer.logs(&id, None).unwrap();
        let says_why = lines.iter().any(|line| line.message.contains("damaged"));
        assert!(says_why, "{at}: {lines:?}");
    }
}

#[tokio::test]
async fn a_store_plugin_with_the_same_slug_is_left_alone() {
    let bench = Bench::new().await;
    bench.harness.store.publish(&Package::new("1.2.0", 1));
    bench.harness.install(Vec::new()).await.unwrap();
    let id = bench.loaded().await;
    assert_eq!(id, folder_plugin_id(SLUG));
    assert_ne!(id, ID);
    let launch = bench.harness.runner.last_start().unwrap();
    assert_eq!(
        (launch.id.as_str(), launch.slug.as_str()),
        (id.as_str(), "dev--weather-helper")
    );
    assert_eq!(bench.state(ID), Some(RunState::Running));
    assert_eq!(bench.state(&id), Some(RunState::Running));
    let status = bench.dev.status();
    assert_eq!(status.plugins[0].slug, SLUG, "shown by its own slug");

    bench.dev.set_enabled(false).await.unwrap();
    assert_eq!(bench.state(&id), Some(RunState::Stopped));
    assert_eq!(bench.state(ID), Some(RunState::Running));

    bench.dev.set_enabled(true).await.unwrap();
    bench.dev.remove(&id, true).await.unwrap();
    assert_eq!(bench.state(ID), Some(RunState::Running));
    assert!(bench.harness.release("1.2.0+1").is_dir());
    assert_eq!(
        *guard(&bench.harness.sandboxes.deleted),
        ["dev--weather-helper"]
    );
}

#[tokio::test]
async fn a_build_that_fails_keeps_the_one_before_running() {
    let bench = Bench::new().await;
    let id = bench.loaded_by_hand().await;
    std::fs::write(
        bench.source.path().join("src/lib.rs"),
        "fn main() { broken }",
    )
    .unwrap();
    let result = bench.dev.reload(&id).await.unwrap();
    let build = result.build;
    assert_eq!(build.state, DevBuildState::Failed);
    assert_eq!(build.error.as_ref().unwrap().code, "build_failed");
    let problem = &build.problems[0];
    assert!(problem.file.as_deref().unwrap().ends_with("lib.rs"));
    assert_eq!(problem.line, Some(1));
    assert_eq!(bench.state(&id), Some(RunState::Running));
    let status = bench.dev.status();
    assert_eq!(status.plugins[0].build, 1, "the build before still runs");
    assert_eq!(
        status.plugins[0].last_build.as_ref().unwrap().state,
        DevBuildState::Failed
    );

    std::fs::write(
        bench.source.path().join("src/lib.rs"),
        "fn main() { fixed(); }",
    )
    .unwrap();
    let result = bench.dev.reload(&id).await.unwrap();
    assert_eq!(result.build.state, DevBuildState::Succeeded);
    assert!(result.preview.is_none(), "installed without asking");
    let status = bench.dev.status();
    assert_eq!(status.plugins[0].build, 2, "a failed build takes no number");
    assert!(status.plugins[0].last_build.is_none());
    assert_eq!(bench.state(&id), Some(RunState::Running));
}

#[tokio::test]
async fn a_change_in_the_folder_builds_it_again_once() {
    let bench = Bench::new().await;
    let id = bench.loaded().await;
    for text in [
        "fn main() { a(); }",
        "fn main() { ab(); }",
        "fn main() { abc(); }",
    ] {
        std::fs::write(bench.source.path().join("src/lib.rs"), text).unwrap();
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    bench.until_build(2).await;
    let build = bench.dev.status().build.unwrap();
    assert!(build.automatic);
    assert_eq!(build.state, DevBuildState::Succeeded);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(bench.builds(), 2, "one build for the whole change");

    for ignored in ["target/debug", "node_modules/x", ".git"] {
        std::fs::create_dir_all(bench.source.path().join(ignored)).unwrap();
        std::fs::write(bench.source.path().join(ignored).join("file"), "x").unwrap();
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(bench.builds(), 2, "what builds leave is not a change");

    bench.dev.set_auto_reload(&id, false).await.unwrap();
    std::fs::write(bench.source.path().join("src/lib.rs"), "fn main() {}").unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(bench.builds(), 2, "not watched any more");
    assert_eq!(bench.state(&id), Some(RunState::Running));
}

#[tokio::test]
async fn a_change_made_while_it_was_built_is_built_again_once_it_runs() {
    let bench = Bench::new().await;
    bench.dev.set_enabled(true).await.unwrap();
    let hold = Arc::new(Notify::new());
    *guard(&bench.packer.hold) = Some(Arc::clone(&hold));
    let dev = Arc::clone(&bench.dev);
    let folder = bench.folder();
    let first = tokio::spawn(async move { dev.build_folder(&folder).await });
    eventually(|| bench.builds() == 1).await;
    std::fs::write(
        bench.source.path().join("src/lib.rs"),
        "fn main() { later(); }",
    )
    .unwrap();
    *guard(&bench.packer.hold) = None;
    hold.notify_one();
    let preview = first.await.unwrap().unwrap().preview.unwrap();
    bench
        .dev
        .install(&preview.plugin.package, Vec::new())
        .await
        .unwrap();
    bench.until_build(2).await;
    assert_eq!(bench.builds(), 2);
}

#[tokio::test]
async fn an_install_that_fails_can_be_tried_again_from_the_same_panel() {
    let bench = Bench::new().await;
    bench.dev.set_enabled(true).await.unwrap();
    let result = bench.dev.build_folder(&bench.folder()).await.unwrap();
    let package = result.preview.unwrap().plugin.package;
    *guard(&bench.harness.compiler.fails) = true;
    let failed = bench.dev.install(&package, Vec::new()).await.unwrap_err();
    assert_ne!(failed.code, ErrorCode::NotFound, "{failed:?}");
    let status = bench.dev.status();
    assert_eq!(status.build.unwrap().state, DevBuildState::Failed);
    assert!(status.plugins.is_empty());
    *guard(&bench.harness.compiler.fails) = false;
    bench.dev.install(&package, Vec::new()).await.unwrap();
    let id = bench.dev.status().plugins[0].id.clone();
    assert_eq!(bench.state(&id), Some(RunState::Running));

    bench.dev.set_auto_reload(&id, false).await.unwrap();
    write_plugin(bench.source.path(), &["accounts.read"]);
    let preview = bench
        .dev
        .reload(&id)
        .await
        .unwrap()
        .preview
        .expect("asks first");
    *guard(&bench.harness.compiler.fails) = true;
    bench
        .dev
        .install(&preview.plugin.package, Vec::new())
        .await
        .unwrap_err();
    let status = bench.dev.status();
    assert!(status.plugins[0].waiting.is_some(), "still asks the person");
    assert_eq!(status.plugins[0].build, 1, "the build before runs on");
    assert_eq!(bench.state(&id), Some(RunState::Running));
    *guard(&bench.harness.compiler.fails) = false;
    bench
        .dev
        .install(&preview.plugin.package, Vec::new())
        .await
        .unwrap();
    assert_eq!(bench.dev.status().plugins[0].build, 2);
    assert!(
        bench
            .dev
            .install(&preview.plugin.package, Vec::new())
            .await
            .is_err(),
        "a package is installed once"
    );
}

#[tokio::test]
async fn a_build_that_may_do_more_waits_for_the_person() {
    let bench = Bench::new().await;
    let id = bench.loaded_by_hand().await;
    write_plugin(bench.source.path(), &["accounts.read"]);
    let result = bench.dev.reload(&id).await.unwrap();
    let preview = result.preview.expect("asks first");
    assert_eq!(preview.added.sees[0].scope, "accounts.read");
    assert!(preview.added.does.is_empty() && preview.added.connects.is_empty());
    assert_eq!(preview.replaces, None);
    let status = bench.dev.status();
    assert_eq!(status.plugins[0].build, 1);
    assert!(status.plugins[0].waiting.is_some());

    bench
        .dev
        .install(&preview.plugin.package, Vec::new())
        .await
        .unwrap();
    let status = bench.dev.status();
    assert_eq!(status.plugins[0].build, 2);
    assert!(status.plugins[0].waiting.is_none());
    let launch = bench.harness.runner.last_start().unwrap();
    assert!(launch.permissions.contains(&"accounts.read".to_owned()));
    assert!(
        bench
            .dev
            .install(&preview.plugin.package, Vec::new())
            .await
            .is_err(),
        "a package is installed once"
    );
}

#[tokio::test]
async fn one_build_at_a_time_and_a_build_can_be_cancelled() {
    let bench = Bench::new().await;
    bench.dev.set_enabled(true).await.unwrap();
    let hold = Arc::new(Notify::new());
    *guard(&bench.packer.hold) = Some(Arc::clone(&hold));
    let dev = Arc::clone(&bench.dev);
    let folder = bench.folder();
    let first = tokio::spawn(async move { dev.build_folder(&folder).await });
    eventually(|| bench.builds() == 1).await;
    let busy = bench.dev.build_folder(&bench.folder()).await.unwrap_err();
    assert_eq!(busy.code, ErrorCode::Busy);
    assert_eq!(
        bench.dev.status().build.unwrap().state,
        DevBuildState::Running
    );
    bench.dev.cancel();
    let result = first.await.unwrap().unwrap();
    assert_eq!(result.build.state, DevBuildState::Cancelled);
    assert!(result.preview.is_none());
    assert!(bench.dev.status().plugins.is_empty());
    *guard(&bench.packer.hold) = None;
    bench.load().await;
}

#[tokio::test]
async fn removing_a_plugin_leaves_no_files() {
    let bench = Bench::new().await;
    let id = bench.loaded().await;
    std::fs::create_dir_all(bench.harness.plugins().join(&id).join("data")).unwrap();
    std::fs::write(bench.harness.plugins().join(&id).join("data/notes"), "kept").unwrap();
    bench.dev.remove(&id, false).await.unwrap();
    assert_eq!(
        Harness::tree(&bench.harness.plugins().join(&id)),
        ["data/", "data/notes"],
        "its data stays when the person keeps it"
    );
    assert!(bench.dev.status().plugins.is_empty());

    bench.load().await;
    bench.dev.remove(&id, true).await.unwrap();
    assert!(!bench.harness.plugins().join(&id).exists());
    assert_eq!(
        Harness::tree(&bench.harness.plugins().join(".dev-builds")),
        Vec::<String>::new()
    );
    assert_eq!(bench.state(&id), Some(RunState::Stopped));
    assert!(
        bench.source.path().join("src/lib.rs").is_file(),
        "the folder is the developer's"
    );
}

#[tokio::test]
async fn the_stores_blocklist_still_applies() {
    let bench = Bench::new().await;
    bench.dev.set_enabled(true).await.unwrap();
    bench
        .harness
        .store
        .block_slug(SLUG, None, PluginBlockAction::Disable);
    let result = bench.dev.build_folder(&bench.folder()).await.unwrap();
    assert_eq!(result.build.state, DevBuildState::Failed);
    assert_eq!(result.build.error.unwrap().code, "plugin_blocked");
}

#[tokio::test]
async fn what_only_official_plugins_may_have_is_refused() {
    let bench = Bench::new().await;
    bench.dev.set_enabled(true).await.unwrap();
    write_plugin(bench.source.path(), &["windows.linked"]);
    let result = bench.dev.build_folder(&bench.folder()).await.unwrap();
    assert_eq!(result.build.state, DevBuildState::Failed);
    let error = result.build.error.unwrap();
    assert_eq!(error.code, "official_only");
    assert!(error.file.unwrap().ends_with("cm-plugin.json"));
}

#[tokio::test]
async fn the_sdk_next_to_an_example_is_handed_to_cm_plugin() {
    let bench = Bench::new().await;
    bench.dev.set_enabled(true).await.unwrap();
    let sdk = tempfile::tempdir().unwrap();
    let crate_folder = sdk.path().join("rust/claude-manager-plugin");
    std::fs::create_dir_all(&crate_folder).unwrap();
    std::fs::write(
        crate_folder.join("Cargo.toml"),
        "[package]\nname = \"claude-manager-plugin\"\n",
    )
    .unwrap();
    let example = sdk.path().join("examples/weather");
    std::fs::create_dir_all(&example).unwrap();
    write_plugin(&example, &[]);
    std::fs::write(
        example.join("Cargo.toml"),
        "[dependencies]\nclaude-manager-plugin = { path = \"../../rust/claude-manager-plugin\" }\n",
    )
    .unwrap();
    let result = bench
        .dev
        .build_folder(&example.to_string_lossy())
        .await
        .unwrap();
    assert_eq!(result.build.state, DevBuildState::Succeeded);
    let root = std::fs::canonicalize(sdk.path()).unwrap();
    assert_eq!(*guard(&bench.packer.sdks), [Some(root)]);

    std::fs::write(
        example.join("Cargo.toml"),
        "[dependencies]\nclaude-manager-plugin = { path = \"../../gone/claude-manager-plugin\" }\n",
    )
    .unwrap();
    let result = bench
        .dev
        .build_folder(&example.to_string_lossy())
        .await
        .unwrap();
    assert_eq!(result.build.error.unwrap().code, "sdk_not_found");
}

#[tokio::test]
async fn store_updates_counts_and_restoring_are_not_for_plugins_from_folders() {
    let bench = Bench::new().await;
    bench.harness.store.publish(&Package::new("9.0.0", 1));
    let id = bench.loaded().await;
    assert!(
        bench.harness.installer.check_updates().await.is_empty(),
        "never updated from the store"
    );
    assert!(bench.harness.installer.update(&id).await.is_err());
    bench.harness.installer.uninstall(&id).await.unwrap();
    assert!(
        guard(&bench.harness.store.installed).is_empty(),
        "no install counted"
    );
    assert!(
        guard(&bench.harness.store.removed).is_empty(),
        "no removal counted"
    );
    assert!(
        bench.harness.installer.view().removed.is_empty(),
        "nothing to restore"
    );
    assert!(bench.dev.status().plugins.is_empty());
}

#[tokio::test]
async fn a_change_built_by_hand_is_not_built_again() {
    let bench = Bench::new().await;
    let id = bench.loaded().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    std::fs::write(
        bench.source.path().join("src/lib.rs"),
        "fn main() { by_hand(); }",
    )
    .unwrap();
    let result = bench.dev.reload(&id).await.unwrap();
    assert_eq!(result.build.state, DevBuildState::Succeeded);
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(bench.builds(), 2, "the watcher saw what that build had");
    assert_eq!(bench.dev.status().plugins[0].build, 2);
}
