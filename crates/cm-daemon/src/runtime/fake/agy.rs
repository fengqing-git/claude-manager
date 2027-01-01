//! The agy of a simulated account. As a real one's, it is installed in the background, step by
//! step, once the account is to have it, and there for good from then on. It answers in the very
//! words of Google's 1.6.6 (`scripts/agy`), and nothing really runs: what goes wrong, and who
//! signs in, is what a test says.

mod talks;

use std::sync::Arc;
use std::time::Duration;

use cm_instance::{AgyError, AgyInstall, AgyKept, AgyOutput, AgyPlugin, AgyProject, InstanceError};
use cm_model::InstanceId;
use cm_proto::{ApiError, ProviderKey};
use secrecy::ExposeSecret;
use tokio::sync::{oneshot, watch};
use tokio_util::sync::CancellationToken;
use url::Url;

pub use self::talks::AgyTalk;
use self::talks::Talks;
use super::{FakeAccount, FakeRuntime, lock};
use crate::runtime::agy_login::{AgyLogin, AgyLoginEnds, AgyLoginWay, AgySaid};

pub(crate) const VERSION: &str = "1.6.6";
/// The code that Google's page shows whoever is to bring one back.
const CODE: &str = "4/made-up-code";
const SIGNED_OUT: &str = "Error: not signed in; run 'agy login' to sign in";
/// As people whom Google switched off posted it. It says nowhere where to appeal.
const SWITCHED_OFF: &str = "Error: Eligibility check failed: PERMISSION_DENIED (code 403): This \
                            service has been disabled in this account for violation of Terms of \
                            Service. Please submit an appeal to continue using this product.";

/// Whose Google account its Linux has.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum AgyPerson {
    #[default]
    Nobody,
    Account(String),
    /// The sign-in is there still, and Google takes it no more.
    Ended,
    /// Google switched agy off for whoever is signed in.
    SwitchedOff,
}

/// What an account's Linux holds of it, running or not.
#[derive(Default)]
pub(super) struct Held {
    /// The account had it when it last started, or got it since.
    is_there: bool,
    is_installed: bool,
    /// What keeps it from being used, where a test says.
    trouble: Option<AgyError>,
    /// The key, and where it goes if that is not Google.
    key: Option<(ProviderKey, Option<String>)>,
    /// Its settings say that it goes by a key, whether there is one or not.
    wants_key: bool,
    person: AgyPerson,
    /// The Google project it keeps, whoever signs in.
    project: Option<AgyProject>,
    /// What it says of the quota, as JSON.
    usage: String,
    has_records: bool,
    talks: Talks,
    /// Where it put what nobody knew when it was removed.
    set_aside: Option<String>,
    /// The words of each run, but for the program that signs in.
    runs: Vec<String>,
    /// How long each run takes, a code to be looked at, and a sign-in to have its page and to end
    /// once it is given up.
    run_time: Duration,
    /// It is not ready for whoever needs it, however long they wait.
    is_held_back: bool,
    /// It finds no screen, and so has whoever signs in bring a code.
    is_screenless: bool,
    login: Option<Login>,
    /// How many of those programs run, and the most that ever did at once.
    logins: usize,
    most_logins: usize,
}

/// A sign-in that waits for the person.
struct Login {
    way: AgyLoginWay,
    end: oneshot::Sender<Result<String, String>>,
}

/// How it fares in the Linux that runs now.
pub(super) struct Now {
    install: watch::Sender<AgyInstall>,
    /// The account is to have it, by what this runtime was told.
    is_wanted: watch::Sender<bool>,
    /// Goes up when somebody wants an installation that failed tried again.
    asked: watch::Sender<u64>,
}

impl Now {
    /// Of an account that is to have it, or not.
    pub(super) fn new(is_wanted: bool) -> Self {
        Self {
            install: watch::Sender::new(AgyInstall::Waiting),
            is_wanted: watch::Sender::new(is_wanted),
            asked: watch::Sender::new(0),
        }
    }
}

impl FakeAccount {
    /// Linux comes up with agy, or without it; it ends with `stopped`.
    pub(super) fn take_agy(&self, stopped: &CancellationToken) {
        self.with_agy(|held| held.is_there = *self.agy.is_wanted.borrow());
        let installation = Installation {
            runtime: Arc::clone(&self.runtime),
            id: self.id,
            install: self.agy.install.clone(),
            wanted: self.agy.is_wanted.subscribe(),
            asked: self.agy.asked.subscribe(),
        };
        let (install, stopped) = (self.agy.install.clone(), stopped.clone());
        tokio::spawn(async move {
            stopped.run_until_cancelled(installation.run()).await;
            install.send_replace(AgyInstall::Waiting);
        });
    }

    pub(crate) fn agy_install(&self) -> watch::Receiver<AgyInstall> {
        self.agy.install.subscribe()
    }

    pub(crate) fn want_agy(&self) {
        self.agy.asked.send_modify(|asked| *asked += 1);
        self.agy.is_wanted.send_replace(true);
        if !self.is_codex_stopped() {
            self.with_agy(|held| held.is_there = true);
        }
    }

    /// Refused in the very words of a real account.
    pub(crate) async fn agy_ready(&self) -> Result<(), ApiError> {
        let ready = async {
            self.agy_is_installed().await?;
            while self.with_agy(|held| held.is_held_back) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            Ok(())
        };
        self.while_up(ready).await
    }

    /// Nobody turned it off.
    pub(crate) async fn agy_plugin(&self, _folder: &str) -> Result<AgyPlugin, ApiError> {
        self.in_agy(|_| Ok(AgyPlugin::On)).await
    }

    async fn agy_is_installed(&self) -> Result<(), InstanceError> {
        let mut wanted = self.agy.is_wanted.subscribe();
        let mut install = self.agy.install.subscribe();
        let mut has_asked = false;
        loop {
            if !*wanted.borrow_and_update() {
                return Err(AgyError::NotInstalled("the account has no agy".into()).into());
            }
            let now = install.borrow_and_update().clone();
            match now {
                AgyInstall::Ready { .. } => return Ok(()),
                AgyInstall::Failed { detail } if has_asked => {
                    return Err(AgyError::NotInstalled(detail).into());
                }
                AgyInstall::Failed { .. } => {
                    has_asked = true;
                    self.agy.asked.send_modify(|asked| *asked += 1);
                }
                AgyInstall::Waiting | AgyInstall::Installing { .. } => {}
            }
            // The account itself keeps both senders.
            tokio::select! {
                _ = install.changed() => {}
                _ = wanted.changed() => {}
            }
        }
    }

    pub(crate) async fn remove_agy(
        &self,
        deletes_records: bool,
    ) -> Result<Option<String>, ApiError> {
        self.in_agy(|held| {
            if let Some(trouble @ AgyError::NotRemoved { .. }) = &held.trouble {
                return Err(trouble.clone().into());
            }
            (held.is_there, held.is_installed) = (false, false);
            (held.key, held.wants_key) = (None, false);
            (held.person, held.project) = (AgyPerson::Nobody, None);
            held.has_records &= !deletes_records;
            if deletes_records {
                held.talks = Talks::default();
            }
            self.agy.is_wanted.send_replace(false);
            Ok(held.set_aside.take())
        })
        .await
    }

    pub(crate) async fn save_agy_key(
        &self,
        key: &ProviderKey,
        base_url: Option<&str>,
    ) -> Result<(), ApiError> {
        let host = base_url.and_then(host_of);
        self.in_agy(|held| {
            held.settings()?;
            held.key = Some((key.clone(), host));
            held.wants_key = true;
            Ok(())
        })
        .await
    }

    pub(crate) async fn forget_agy_key(&self) -> Result<(), ApiError> {
        self.in_agy(|held| {
            held.key = None;
            held.settings()?;
            held.wants_key = false;
            Ok(())
        })
        .await
    }

    pub(crate) async fn forget_agy_account(&self) -> Result<(), ApiError> {
        self.in_agy(|held| {
            (held.person, held.project) = (AgyPerson::Nobody, None);
            Ok(())
        })
        .await
    }

    pub(crate) async fn agy_kept(&self) -> Result<AgyKept, ApiError> {
        self.in_agy(|held| {
            Ok(match (&held.key, &held.person) {
                (Some((_, host)), _) => AgyKept::ApiKey { host: host.clone() },
                (None, AgyPerson::Nobody) => AgyKept::Nothing,
                (None, _) if held.wants_key => AgyKept::Nothing,
                (None, _) => AgyKept::Google,
            })
        })
        .await
    }

    pub(crate) async fn agy_project(&self) -> Result<Option<AgyProject>, ApiError> {
        self.in_agy(|held| Ok(held.project.clone())).await
    }

    pub(crate) async fn forget_agy_project(&self, was: &AgyProject) -> Result<(), ApiError> {
        self.in_agy(|held| {
            held.project.take_if(|project| *project == *was);
            Ok(())
        })
        .await
    }

    pub(crate) async fn check_agy_settings(&self) -> Result<(), ApiError> {
        self.in_agy(|held| held.settings()).await
    }

    pub(crate) async fn run_agy(
        &self,
        args: &[&str],
        limit: Duration,
    ) -> Result<AgyOutput, ApiError> {
        let takes = self.with_agy(|held| {
            held.runs.push(args.join(" "));
            held.run_time
        });
        self.while_up(async {
            tokio::time::sleep(takes.min(limit)).await;
            Ok(self.with_agy(|held| held.answer(args)))
        })
        .await
    }

    pub(crate) async fn agy_login(&self, way: AgyLoginWay) -> Result<AgyLogin, ApiError> {
        self.while_up(async {
            tokio::time::sleep(self.runtime.step).await;
            Ok(())
        })
        .await?;
        let (login, ends) = AgyLogin::new();
        let program = Program {
            runtime: Arc::clone(&self.runtime),
            id: self.id,
            way,
        };
        self.with_agy(|held| {
            held.logins += 1;
            held.most_logins = held.most_logins.max(held.logins);
        });
        let stopped = self.linux_stopped();
        tokio::spawn(async move {
            let given_up = ends.given_up.clone();
            // Dropped once it is not among those that run any more.
            let _runs = stopped.run_until_cancelled(program.run(ends)).await;
            if given_up.is_cancelled() {
                let takes = program.with(|held| held.run_time);
                stopped.run_until_cancelled(tokio::time::sleep(takes)).await;
            }
            program.with(|held| {
                held.logins -= 1;
                held.login = None;
            });
        });
        Ok(login)
    }

    /// One thing after the other, each a step of its own, while Linux runs.
    async fn in_agy<T>(
        &self,
        work: impl FnOnce(&mut Held) -> Result<T, InstanceError>,
    ) -> Result<T, ApiError> {
        self.while_up(async {
            tokio::time::sleep(self.runtime.step).await;
            self.with_agy(work)
        })
        .await
    }

    fn with_agy<T>(&self, use_it: impl FnOnce(&mut Held) -> T) -> T {
        use_it(lock(&self.runtime.agy).entry(self.id).or_default())
    }
}

/// What a test brings about, or wants to know.
impl FakeAccount {
    /// Whether the account had agy when it last started, or got it since.
    pub(crate) fn has_agy(&self) -> bool {
        self.with_agy(|held| held.is_there)
    }

    /// agy cannot be used in this account for `trouble` from now on, or can again: one that is
    /// installed already stays so.
    pub(crate) fn break_agy(&self, trouble: Option<AgyError>) {
        self.with_agy(|held| held.trouble = trouble);
    }

    /// Its disk is that of `before`, the same account of a daemon that has ended.
    pub(crate) fn take_agy_disk(&self, before: &Self) {
        before.with_agy(|left| {
            self.with_agy(|held| {
                (held.is_there, held.is_installed) = (left.is_there, left.is_installed);
                (held.key, held.wants_key) = (left.key.take(), left.wants_key);
                held.person = std::mem::take(&mut left.person);
                held.project = left.project.take();
                held.usage = std::mem::take(&mut left.usage);
                held.has_records = left.has_records;
                held.talks = std::mem::take(&mut left.talks);
            });
        });
    }

    /// The key that agy goes by.
    pub(crate) fn agy_key(&self) -> Option<String> {
        self.with_agy(|held| Some(held.key.as_ref()?.0.expose().to_owned()))
    }

    /// Its settings name a key from now on, as in an account that came from a copy.
    pub(crate) fn want_agy_key(&self) {
        self.with_agy(|held| held.wants_key = true);
    }

    pub(crate) fn agy_wants_key(&self) -> bool {
        self.with_agy(|held| held.wants_key)
    }

    /// Somebody else is signed in from now on, which nothing tells.
    pub(crate) fn set_agy_person(&self, person: AgyPerson) {
        self.with_agy(|held| held.person = person);
    }

    pub(crate) fn agy_person(&self) -> AgyPerson {
        self.with_agy(|held| held.person.clone())
    }

    /// agy keeps this Google project from now on.
    pub(crate) fn set_agy_project(&self, project: &str) {
        self.with_agy(|held| held.project = Some(AgyProject(project.to_owned())));
    }

    pub(crate) fn kept_agy_project(&self) -> Option<String> {
        self.with_agy(|held| Some(held.project.as_ref()?.0.clone()))
    }

    pub(crate) fn set_agy_usage(&self, json: &str) {
        self.with_agy(|held| json.clone_into(&mut held.usage));
    }

    /// Conversations are there from now on; whether they are still.
    pub(crate) fn put_agy_records(&self) {
        self.with_agy(|held| held.has_records = true);
    }

    pub(crate) fn has_agy_records(&self) -> bool {
        self.with_agy(|held| held.has_records)
    }

    /// Its removal finds something nobody knows, and puts it here.
    pub(crate) fn put_agy_aside(&self, place: &str) {
        self.with_agy(|held| held.set_aside = Some(place.to_owned()));
    }

    pub(crate) fn slow_agy(&self, run_time: Duration) {
        self.with_agy(|held| held.run_time = run_time);
    }

    pub(crate) fn hold_agy_back(&self, is_held_back: bool) {
        self.with_agy(|held| held.is_held_back = is_held_back);
    }

    pub(crate) fn take_agy_screen(&self) {
        self.with_agy(|held| held.is_screenless = true);
    }

    /// What it was run for since this was last called.
    pub(crate) fn take_agy_runs(&self) -> Vec<String> {
        self.with_agy(|held| std::mem::take(&mut held.runs))
    }

    /// How many of its programs run that sign somebody in.
    pub(crate) fn agy_logins(&self) -> usize {
        self.with_agy(|held| held.logins)
    }

    /// The most of them that ever ran at once.
    pub(crate) fn most_agy_logins(&self) -> usize {
        self.with_agy(|held| held.most_logins)
    }

    /// The person signs in, with this email, on the page that goes back by itself; or it fails
    /// with these words. `false` where none waits.
    pub(crate) fn finish_agy_login(&self, end: Result<String, String>) -> bool {
        let login = self.with_agy(|held| {
            held.login
                .take_if(|login| login.way == AgyLoginWay::Browser)
        });
        login.is_some_and(|login| login.end.send(end).is_ok())
    }
}

impl Held {
    fn settings(&self) -> Result<(), InstanceError> {
        match &self.trouble {
            Some(trouble @ AgyError::Settings { .. }) => Err(trouble.clone().into()),
            _ => Ok(()),
        }
    }

    fn answer(&self, args: &[&str]) -> AgyOutput {
        if !self.is_installed {
            return said(127, "", "agy is not installed yet");
        }
        let is_key = self.key.is_some();
        let person = match &self.person {
            AgyPerson::Account(email) if !self.wants_key => Some(email),
            _ => None,
        };
        let is_nobody = !is_key && person.is_none();
        if is_nobody && !self.wants_key && self.person == AgyPerson::SwitchedOff {
            return said(1, "", SWITCHED_OFF);
        }
        let (code, stdout, stderr) = match args {
            ["login", "--status"] => match person {
                _ if is_key => (
                    0,
                    "Signed in via Gemini API key (GEMINI_API_KEY).".into(),
                    "",
                ),
                Some(email) => (0, format!("Signed in as {email} (Google OAuth)."), ""),
                None => (1, String::new(), SIGNED_OUT),
            },
            ["usage", "--json"] if is_key => {
                let words = "error: usage is not available with a Gemini API key";
                (2, String::new(), words)
            }
            ["usage", "--json"] if is_nobody => {
                let words = "Error: Please sign in to view account usage.";
                (1, String::new(), words)
            }
            ["usage", "--json"] if self.usage.is_empty() => (0, USAGE.into(), ""),
            ["usage", "--json"] => (0, self.usage.clone(), ""),
            ["models"] if is_nobody => {
                let words = "Error: Please sign in to view available models.";
                (1, String::new(), words)
            }
            ["models"] => (0, MODELS.into(), "Fetching available models..."),
            _ => (2, String::new(), "error: unknown command"),
        };
        said(code, &stdout, stderr)
    }
}

fn said(code: u32, stdout: &str, stderr: &str) -> AgyOutput {
    AgyOutput {
        code: Some(code),
        stdout: format!("{stdout}\n"),
        stderr: format!("{stderr}\n"),
    }
}

const USAGE: &str = r#"{"groups":[{"name":"Gemini","buckets":[
    {"id":"gemini-5h","name":"5-hour limit","window":"5h","remaining_fraction":0.75},
    {"id":"gemini-weekly","name":"Weekly limit","window":"weekly","remaining_fraction":0.5}]}]}"#;

const MODELS: &str = "gemini-4-neon-high\tGemini 4 Neon (High)
gemini-4-neon-low\tGemini 4 Neon (Low)
claude-opus-5-6-high\tClaude Opus 5.6 (High)";

/// With its port, where the address names one.
fn host_of(address: &str) -> Option<String> {
    let url = Url::parse(address).ok()?;
    let host = url.host_str()?;
    Some(match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    })
}

/// `agy login`.
struct Program {
    runtime: Arc<FakeRuntime>,
    id: InstanceId,
    way: AgyLoginWay,
}

impl Program {
    async fn run(&self, mut ends: AgyLoginEnds) -> AgyLoginEnds {
        let given_up = ends.given_up.clone();
        let signed_in = given_up.run_until_cancelled(self.sign_in(&mut ends)).await;
        let is_signed_in = match signed_in {
            Some(Ok(email)) => {
                let words = format!("Signed in as {email} (Antigravity Starter Quota).\n");
                let _ = ends.said.send(AgySaid::Stdout(words.into())).await;
                self.with(|held| held.person = AgyPerson::Account(email));
                true
            }
            Some(Err(words)) => {
                let words =
                    format!("E0102 03:04:05.1 1 unified_oauth.go:278] ...\nError: {words}\n");
                let _ = ends.said.send(AgySaid::Stderr(words.into())).await;
                false
            }
            None => return ends,
        };
        let _ = ends.said.send(AgySaid::Ended { is_signed_in }).await;
        ends
    }

    async fn sign_in(&self, ends: &mut AgyLoginEnds) -> Result<String, String> {
        tokio::time::sleep(self.runtime.step).await;
        let (end, ended) = oneshot::channel();
        let is_screenless = self.with(|held| held.is_screenless);
        let way = if is_screenless {
            AgyLoginWay::Code
        } else {
            self.way
        };
        self.with(|held| held.login = Some(Login { way, end }));
        let page = "https://accounts.example.com/o/oauth2/auth?client_id=made-up&state=let-me-in";
        let said = match way {
            AgyLoginWay::Browser => format!(
                "Opening your browser to sign in with Google...\nIf the browser doesn't open \
                 automatically, visit:\n\n  {page}&redirect_uri=http%3A%2F%2Flocalhost%3A45727\
                 %2Fauth%2Fcallback\n\nWaiting for sign-in to complete...\n"
            ),
            AgyLoginWay::Code => format!(
                "Open this URL in a browser to sign in with Google:\n\n  {page}&redirect_uri=\
                 https%3A%2F%2Fantigravity.example.com%2Foauth-callback\n\nPaste the \
                 authorization code (or full callback URL) and press Enter:\n"
            ),
        };
        let said = if way == self.way {
            said
        } else {
            let why = "Browser sign-in isn't available here (no graphical display available); \
                       switching to manual code entry.";
            format!("{why}\n\n{said}")
        };
        tokio::time::sleep(self.with(|held| held.run_time)).await;
        // As a program's output comes: cut anywhere.
        let (first, rest) = said.split_at(said.len() / 2);
        for part in [first, rest] {
            let part = AgySaid::Stdout(part.to_owned().into());
            let _ = ends.said.send(part).await;
        }
        match way {
            AgyLoginWay::Browser => ended
                .await
                .unwrap_or_else(|_| Err("login cancelled".into())),
            AgyLoginWay::Code => loop {
                let Some(line) = ends.lines.recv().await else {
                    return Err("login cancelled: no authorization code was entered".into());
                };
                tokio::time::sleep(self.with(|held| held.run_time)).await;
                let wrong = match line.expose_secret() {
                    "" => continue,
                    CODE => return Ok("zoe@example.com".into()),
                    // The whole address, of the page of another sign-in.
                    address if address.contains("://") => "oauth callback state mismatch",
                    _ => {
                        "token exchange failed: oauth2: \"invalid_grant\" \"Invalid code verifier.\""
                    }
                };
                return Err(wrong.into());
            },
        }
    }

    fn with<T>(&self, use_it: impl FnOnce(&mut Held) -> T) -> T {
        use_it(lock(&self.runtime.agy).entry(self.id).or_default())
    }
}

struct Installation {
    runtime: Arc<FakeRuntime>,
    id: InstanceId,
    install: watch::Sender<AgyInstall>,
    wanted: watch::Receiver<bool>,
    asked: watch::Receiver<u64>,
}

impl Installation {
    /// Never ends: Linux stops, and this with it.
    async fn run(mut self) {
        let mut wanted = self.wanted.clone();
        loop {
            became(&mut self.wanted, true).await;
            tokio::select! {
                () = self.have_it() => {}
                () = became(&mut wanted, false) => {}
            }
            self.install.send_replace(AgyInstall::Waiting);
        }
    }

    async fn have_it(&mut self) {
        let step = self.runtime.step;
        tokio::time::sleep(step).await;
        while !self.is_done() {
            for percent in [None, Some(0), Some(50), Some(100)] {
                self.install
                    .send_replace(AgyInstall::Installing { percent });
                tokio::time::sleep(step).await;
            }
            if let Some(detail) = self.finish() {
                self.asked.borrow_and_update();
                self.install.send_replace(AgyInstall::Failed { detail });
                let _ = self.asked.changed().await;
            }
        }
        let version = VERSION.to_owned();
        self.install.send_replace(AgyInstall::Ready { version });
        std::future::pending().await
    }

    fn is_done(&self) -> bool {
        let agy = lock(&self.runtime.agy);
        agy.get(&self.id).is_some_and(|held| held.is_installed)
    }

    /// It is there now, or why it is not.
    fn finish(&self) -> Option<String> {
        let mut agy = lock(&self.runtime.agy);
        let held = agy.entry(self.id).or_default();
        if let Some(AgyError::NotInstalled(why)) = &held.trouble {
            return Some(why.clone());
        }
        held.is_installed = true;
        None
    }
}

async fn became(is_wanted: &mut watch::Receiver<bool>, expected: bool) {
    // An account that is gone wants nothing any more.
    if is_wanted.wait_for(|now| *now == expected).await.is_err() {
        std::future::pending().await
    }
}
