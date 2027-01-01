//! Reading the agents' sources: every minute the member agents' routes are looked at and the
//! ones due ([`Cadence`]) are read in the background, at most a few at once. Agents that are no
//! member anywhere are never read, and their readings are forgotten.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_proto::{HostAgentKind, TeamQuotaSource};
use jiff::Timestamp;
use tokio::sync::Semaphore;
use tokio::time::Instant;

use super::super::Team;
use super::super::agents::Agent;
use super::cadence::{Outcome, Route};
use super::codex_records::{CodexRecords, codex_home};
use super::vendor::{Place, Vendor};
use super::window::{Failure, Snapshot};
use super::{agy, claude, codex_server};

/// How often the member agents' routes are looked at.
const TICK: Duration = Duration::from_secs(60);
/// Reads under way at once.
const AT_ONCE: usize = 3;
/// How long after the daemon starts vendors are first asked; local sources are read at once.
const VENDOR_DELAY: Duration = Duration::from_secs(60);
/// The longest a vendor read may take, a keychain prompt's answer included.
const VENDOR_LIMIT: Duration = Duration::from_secs(60);

/// What a route's read found.
enum Found {
    Snapshot(Snapshot),
    /// A host Claude Code's windows, under Claude Code's own kinds.
    Claude(Vec<crate::team::quota::readings::Reported>),
}

impl Team {
    /// Reads the member agents' sources until the daemon stops.
    pub(crate) fn start_agent_quota(self: &Arc<Self>) {
        self.ask_vendors_after(Instant::now() + VENDOR_DELAY);
        let team = Arc::clone(self);
        let permits = Arc::new(Semaphore::new(AT_ONCE));
        tokio::spawn(async move {
            while !team.is_closing() {
                team.poll_agents(&permits).await;
                tokio::time::sleep(TICK).await;
            }
        });
    }

    /// Starts every read that is due.
    async fn poll_agents(self: &Arc<Self>, permits: &Arc<Semaphore>) {
        let members = self.quota_members().await;
        self.note_scopes(&members);
        {
            let ids: BTreeSet<&str> = members.iter().map(|agent| agent.id.as_str()).collect();
            self.agent_book().retain(|agent| ids.contains(agent));
        }
        let routes = self.routes_of(&members).await;
        self.agent_cadence()
            .retain(|route| routes.contains_key(route));
        self.agent_quota
            .records
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|home, _| routes.contains_key(&Route::CodexRecords(home.clone())));
        if routes.is_empty() {
            return;
        }
        let place = self.place().await;
        let now = Timestamp::now();
        for (route, agents) in routes {
            // Every slot taken (a read waiting long): the rest waits for the next round rather
            // than this loop for a slot.
            let Ok(permit) = Arc::clone(permits).try_acquire_owned() else {
                return;
            };
            if matches!(route, Route::Vendor(_))
                && !(self.may_ask_vendors(Instant::now())
                    && self.agent_cadence().looks_at_credential(&route, now))
            {
                continue;
            }
            let credential = match &route {
                Route::Vendor(vendor) => {
                    let vendor = *vendor;
                    let place = Place::new(place.home.clone(), place.env.clone());
                    tokio::task::spawn_blocking(move || vendor.fingerprint(&place))
                        .await
                        .ok()
                        .flatten()
                }
                _ => None,
            };
            let may_start = {
                let mut cadence = self.agent_cadence();
                cadence.is_due(&route, credential, now) && cadence.begin(&route, credential, now)
            };
            if !may_start {
                continue;
            }
            let team = Arc::clone(self);
            tokio::spawn(async move {
                team.read_route(route, agents).await;
                drop(permit);
            });
        }
    }

    /// Reads `route` and keeps what it found for `agents`.
    async fn read_route(self: Arc<Self>, route: Route, agents: Vec<String>) {
        let found = self.read(&route).await;
        let outcome = match &found {
            Ok(_) => Outcome::Read,
            Err(failure) => Outcome::Failed(*failure),
        };
        self.agent_cadence().end(&route, outcome);
        self.note_read(&agents, route_source(&route), found.is_ok())
            .await;
        match found {
            Ok(Found::Snapshot(snapshot)) => self.observe_agents(&agents, &snapshot).await,
            Ok(Found::Claude(rows)) => {
                let readings: Vec<(String, super::Reading, Option<String>)> = rows
                    .into_iter()
                    .map(|row| (row.kind, row.reading, row.name))
                    .collect();
                for agent in &agents {
                    self.observe_agent_claude(agent, readings.clone()).await;
                }
            }
            Err(failure) => {
                tracing::debug!(
                    route = route_name(&route),
                    ?failure,
                    "an agent's usage could not be read"
                );
                // Perhaps signed out: not asked again before a run shows it signed in.
                if matches!(route, Route::Agy(_)) {
                    for agent in &agents {
                        self.forget_agent_sign_in(agent);
                    }
                }
            }
        }
    }

    async fn read(&self, route: &Route) -> Result<Found, Failure> {
        match route {
            Route::CodexRecords(home) => {
                let records = self.codex_records(home);
                let home = home.clone();
                let now = Timestamp::now();
                let read = tokio::task::spawn_blocking(move || {
                    records
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .read(&home, now)
                })
                .await
                .map_err(|_| Failure::Failed)?;
                read.map(Found::Snapshot).ok_or(Failure::Missing)
            }
            Route::CodexServer(program, home) => {
                let answer = self
                    .ask_codex_limits(program, home.as_deref())
                    .await
                    .ok_or(Failure::Failed)?;
                codex_server::snapshot_of(&answer, Timestamp::now())
                    .map(Found::Snapshot)
                    .ok_or(Failure::Failed)
            }
            Route::ClaudeUsage(program) => claude::read(
                &self.computer,
                program,
                self.agent_environment().await,
                self.usage_folder(),
            )
            .await
            .map(Found::Claude),
            Route::Agy(program) => {
                let env = self.agent_environment().await;
                agy::read(&self.computer, program, env, &self.agent_quota.agy)
                    .await
                    .map(Found::Snapshot)
            }
            Route::Vendor(vendor) => {
                let place = self.place().await;
                bounded(VENDOR_LIMIT, vendor.read(&place))
                    .await
                    .map(Found::Snapshot)
            }
        }
    }

    fn ask_vendors_after(&self, after: Instant) {
        *self
            .agent_quota
            .vendors_after
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(after);
    }

    /// Whether vendors may be asked at `now`: a while after the daemon started.
    fn may_ask_vendors(&self, now: Instant) -> bool {
        self.agent_quota
            .vendors_after
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none_or(|after| now >= after)
    }

    /// The one folder a host Claude Code is asked for its usage in, beside the accounts'.
    fn usage_folder(&self) -> std::path::PathBuf {
        self.instances
            .parent()
            .unwrap_or(&self.instances)
            .join("agent-usage")
    }

    fn codex_records(&self, home: &Path) -> Arc<Mutex<CodexRecords>> {
        let mut records = self
            .agent_quota
            .records
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Arc::clone(records.entry(home.to_owned()).or_default())
    }

    /// Where the agents keep their sign-ins: the user's home and their environment.
    async fn place(&self) -> Place {
        Place::new(self.user_home().to_owned(), self.agent_environment().await)
    }

    /// The registered agents on the crew's cards.
    async fn quota_members(&self) -> Vec<Agent> {
        let named = self.crew_members().await.1;
        if named.is_empty() {
            return Vec::new();
        }
        self.registered_agents()
            .await
            .into_iter()
            .filter(|agent| named.contains(&agent.id))
            .collect()
    }

    async fn registered_agents(&self) -> Vec<Agent> {
        self.store
            .call(|store| store.list_host_agents())
            .await
            .map(|records| records.into_iter().filter_map(Agent::from_record).collect())
            .unwrap_or_default()
    }

    /// The routes `agents` are read by, each with the agents it serves.
    async fn routes_of(&self, agents: &[Agent]) -> HashMap<Route, Vec<String>> {
        let mut routes: HashMap<Route, Vec<String>> = HashMap::new();
        if agents.is_empty() {
            return routes;
        }
        let env = self.agent_environment().await;
        let is_commands_only = self
            .agent_quota
            .commands_only
            .load(std::sync::atomic::Ordering::Relaxed);
        for agent in agents {
            for route in routes_of_agent(agent, self.user_home(), &env) {
                if is_commands_only && matches!(route, Route::CodexRecords(_) | Route::Vendor(_)) {
                    continue;
                }
                if matches!(route, Route::Agy(_)) && !self.may_ask_agy(&agent.id) {
                    continue;
                }
                if matches!(route, Route::ClaudeUsage(_))
                    && !claude::is_supported(agent.version.as_deref())
                {
                    continue;
                }
                routes.entry(route).or_default().push(agent.id.clone());
            }
        }
        routes
    }
}

/// How one agent's usage is read: its kind's own sources, else its vendor.
fn routes_of_agent(agent: &Agent, home: &Path, env: &[(String, String)]) -> Vec<Route> {
    match agent.kind {
        HostAgentKind::Codex => vec![
            Route::CodexRecords(
                agent
                    .codex_home
                    .clone()
                    .unwrap_or_else(|| codex_home(home, env)),
            ),
            Route::CodexServer(agent.program.clone(), agent.codex_home.clone()),
        ],
        HostAgentKind::ClaudeCode => vec![Route::ClaudeUsage(agent.program.clone())],
        HostAgentKind::Antigravity => vec![Route::Agy(agent.program.clone())],
        // Google's terms forbid other software to use Gemini CLI's sign-in: a limit is known
        // once a run meets it.
        HostAgentKind::Gemini => Vec::new(),
        HostAgentKind::Cli | HostAgentKind::Custom => {
            Vendor::of(agent.kind, agent.cli.map(|cli| cli.id))
                .map(Route::Vendor)
                .into_iter()
                .collect()
        }
    }
}

/// What `read` found, unless it takes longer than `limit`: then it failed, and dropping it frees
/// its slot. A keychain prompt nobody answers (or a locked screen) never returns by itself; its
/// thread stays blocked, and no other keychain read starts meanwhile (`vendor::cookies`).
async fn bounded<T>(
    limit: Duration,
    read: impl std::future::Future<Output = Result<T, Failure>>,
) -> Result<T, Failure> {
    tokio::time::timeout(limit, read)
        .await
        .unwrap_or(Err(Failure::Failed))
}

/// Where what `route` reads says it came from.
fn route_source(route: &Route) -> TeamQuotaSource {
    match route {
        Route::CodexRecords(_) => TeamQuotaSource::CodexRecords,
        Route::CodexServer(..) | Route::Agy(_) => TeamQuotaSource::AgentCommand,
        Route::ClaudeUsage(_) => TeamQuotaSource::ClaudeCode,
        Route::Vendor(_) => TeamQuotaSource::Vendor,
    }
}

/// The route's kind, for logs: never a path or anything the user typed.
fn route_name(route: &Route) -> &'static str {
    match route {
        Route::CodexRecords(_) => "codex_records",
        Route::CodexServer(..) => "codex_app_server",
        Route::ClaudeUsage(_) => "claude_usage",
        Route::Agy(_) => "agy_usage",
        Route::Vendor(Vendor::Kimi) => "kimi",
        Route::Vendor(Vendor::Droid) => "droid",
        Route::Vendor(Vendor::Qoder) => "qoder",
    }
}

#[cfg(test)]
#[path = "never_read_tests.rs"]
mod never_read_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn antigravity(program: &Path) -> Agent {
        Agent {
            id: "a0agy".into(),
            name: "Antigravity".into(),
            kind: HostAgentKind::Antigravity,
            cli: None,
            program: program.to_owned(),
            args: Vec::new(),
            model: None,
            effort: None,
            concurrency: 1,
            version: None,
            codex_home: None,
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn antigravity_is_asked_only_once_a_run_showed_it_signed_in() {
        use std::os::unix::fs::PermissionsExt;

        let fixture = crate::team::tests::fixture().await;
        let program = fixture.root.join("agy");
        // Its report is not one: asked, it would fail.
        std::fs::write(
            &program,
            "#!/bin/sh\ncase \"$1\" in --version) echo 1.5.20;; *) echo signed-out;; esac\n",
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let agent = antigravity(&program);
        let team = &fixture.team;
        let has_route = |routes: &HashMap<Route, Vec<String>>| {
            routes.contains_key(&Route::Agy(program.clone()))
        };
        assert!(!has_route(
            &team.routes_of(std::slice::from_ref(&agent)).await
        ));
        let worker = cm_proto::TeamMemberRef::Agent(agent.id.clone());
        team.note_agent_sign_in(&worker, true);
        assert!(has_route(
            &team.routes_of(std::slice::from_ref(&agent)).await
        ));
        // A report that fails may mean signed out: not asked again before a run says otherwise.
        let route = Route::Agy(program.clone());
        team.agent_cadence().begin(&route, None, Timestamp::now());
        Arc::clone(team)
            .read_route(route, vec![agent.id.clone()])
            .await;
        assert!(!has_route(
            &team.routes_of(std::slice::from_ref(&agent)).await
        ));
        team.note_agent_sign_in(&worker, true);
        team.note_agent_sign_in(&worker, false);
        assert!(!has_route(
            &team.routes_of(std::slice::from_ref(&agent)).await
        ));
    }

    #[cfg(unix)]
    #[tokio::test(start_paused = true)]
    async fn vendors_are_first_asked_a_minute_after_the_start() {
        let fixture = crate::team::tests::fixture().await;
        let team = &fixture.team;
        let start = Instant::now();
        assert!(team.may_ask_vendors(start), "never started: no wait");
        team.ask_vendors_after(start + VENDOR_DELAY);
        assert!(!team.may_ask_vendors(start));
        assert!(!team.may_ask_vendors(start + Duration::from_secs(59)));
        assert!(team.may_ask_vendors(start + VENDOR_DELAY));
    }

    #[tokio::test(start_paused = true)]
    async fn a_read_that_never_ends_fails_after_its_limit() {
        let started = Instant::now();
        let read = bounded(VENDOR_LIMIT, std::future::pending::<Result<(), Failure>>()).await;
        assert_eq!(read, Err(Failure::Failed));
        assert_eq!(started.elapsed(), VENDOR_LIMIT);
        assert_eq!(bounded(VENDOR_LIMIT, async { Ok(7) }).await, Ok(7));
    }
}
