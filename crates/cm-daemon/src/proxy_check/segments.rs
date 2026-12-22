//! Which server of a route does not work, once a check through all of them has failed. The
//! proxy engine accepts a connection before any server has answered, so that failure alone does
//! not say. So the front nodes are tried without the servers behind them, and a SOCKS5 exit is
//! logged in to, with a user name and password that only ever go through the front nodes.

use std::time::Duration;

use cm_instance::{ExitIpError, ExitIpService, ProxyConfig, check_exit_ip_with};
use cm_netstack::{Socks5, log_in};
use cm_proto::{ApiError, ErrorCode};
use futures::future::join_all;
use tokio::sync::watch;
use tokio::time::{sleep, timeout};

use super::draft_config;
use crate::proxy_core::{Endpoint, ProxyCores};
use crate::proxy_upstream::{CoreUpstream, ServerName, Upstream, key_of};

/// How long the search may take. What is known by then decides.
const LIMIT: Duration = Duration::from_secs(10);

/// After a check of the whole `route` failed with `error`: which part of it does not work.
/// `name` is the exit's in errors.
pub(crate) async fn locate_failure(
    cores: &ProxyCores,
    exit_ip: &ExitIpService,
    route: &CoreUpstream,
    name: &str,
    error: ApiError,
) -> ApiError {
    locate_within(LIMIT, cores, exit_ip, route, name, error).await
}

/// [`locate_failure`], in no more than `limit`.
pub(crate) async fn locate_within(
    limit: Duration,
    cores: &ProxyCores,
    exit_ip: &ExitIpService,
    route: &CoreUpstream,
    name: &str,
    error: ApiError,
) -> ApiError {
    let fronts = route.spec.server_count().saturating_sub(1);
    if fronts == 0 || !is_unanswered(error.code) {
        return error;
    }
    let exit = route
        .spec
        .socks_exit()
        .map(|exit| draft_config(&exit.host, exit.port, exit.credentials.as_ref()));
    let search = Search {
        cores,
        exit_ip,
        route,
        found: watch::Sender::new(Findings::new(fronts, exit.is_some())),
        exit,
        patience: limit * 4 / 5,
    };
    tokio::select! {
        _ = join_all((1..=fronts).map(|place| search.try_front(place))) => {}
        () = search.decided() => {}
        () = sleep(limit) => {}
    }
    search.found.borrow().answer(name, &route.servers, error)
}

/// Whether nothing came back through the whole route. `exit_ip_unavailable` does not say so: a
/// service answered, only without an address, and every server on the way there works.
fn is_unanswered(code: ErrorCode) -> bool {
    matches!(code, ErrorCode::ProxyUnreachable | ErrorCode::ProxyTimeout)
}

struct Search<'a> {
    cores: &'a ProxyCores,
    exit_ip: &'a ExitIpService,
    route: &'a CoreUpstream,
    /// The exit, when it is a plain SOCKS5 server.
    exit: Option<ProxyConfig>,
    /// How long front nodes may take to answer, once their engine runs.
    patience: Duration,
    found: watch::Sender<Findings>,
}

impl Search<'_> {
    /// Tries the route only as far as the front node at `place`, in an engine of its own.
    async fn try_front(&self, place: usize) {
        let Some(spec) = self.route.spec.without_exits(place) else {
            return;
        };
        let front = CoreUpstream {
            key: key_of(&spec),
            spec,
            label: self.route.label.clone(),
            servers: self.route.servers.iter().skip(place).cloned().collect(),
        };
        let endpoint = match self.cores.endpoint(Upstream::Core(front)).await {
            Ok(endpoint) => endpoint,
            Err(error) => {
                self.found.send_modify(|found| found.engine = Some(error));
                return;
            }
        };
        let login = async {
            if place == 1 {
                self.log_in(&endpoint).await;
            }
        };
        tokio::join!(self.ask(&endpoint, place), login);
    }

    /// Finds out whether anything comes back through `endpoint`, which ends at the front node at
    /// `place`.
    async fn ask(&self, endpoint: &Endpoint, place: usize) {
        let check = check_exit_ip_with(&endpoint.config, self.exit_ip);
        let works = match timeout(self.patience, check).await {
            Ok(Ok(_)) => Some(true),
            Ok(Err(ExitIpError::ServiceUnavailable(failures))) => Some(
                failures
                    .0
                    .iter()
                    .any(|(_, failure)| !matches!(failure, ExitIpError::Request(_))),
            ),
            // The engine itself did not do its part, which says nothing about the nodes.
            Ok(Err(_)) => None,
            // How a server that is blocked on the way looks.
            Err(_) => Some(false),
        };
        self.found.send_modify(|found| found.works[place] = works);
    }

    /// Logs in to the exit through `endpoint`, behind which are all the front nodes.
    async fn log_in(&self, endpoint: &Endpoint) {
        let Some(exit) = &self.exit else {
            return;
        };
        let fronts = Socks5::new(endpoint.config.clone());
        // The engine agrees to this before it has reached anything.
        let Ok(mut stream) = fronts.connect_domain(&exit.host, exit.port).await else {
            return;
        };
        let login = match log_in(&mut stream, exit.auth.as_ref()).await {
            Ok(()) => Login::Accepted,
            Err(error) if error.is_auth_failure() => Login::Refused,
            // What is no SOCKS5 answer may be the web page a front node shows to strangers.
            Err(_) => Login::Silent,
        };
        self.found.send_modify(|found| found.login = login);
    }

    /// Completes once nothing that is still being tried can change the answer.
    async fn decided(&self) {
        let mut found = self.found.subscribe();
        let _ = found.wait_for(Findings::is_decided).await;
    }
}

/// What is known about a route that does not work.
pub(super) struct Findings {
    /// Whether the route works as far as the server at each place, the exit first. `None` is
    /// not known.
    pub(super) works: Vec<Option<bool>>,
    pub(super) login: Login,
    /// Why an engine did not start.
    pub(super) engine: Option<ApiError>,
}

/// What the exit said to a login through the front nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Login {
    Pending,
    /// Nothing, or it was not asked: it is no plain SOCKS5 server.
    Silent,
    Refused,
    Accepted,
}

/// What a route's failure comes down to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Blame {
    /// The server at this place does not answer, and all those on the way to it work.
    Server(usize),
    /// The exit refused the user name or password.
    Login,
    /// The exit let this computer in, but leads nowhere.
    Internet,
}

impl Findings {
    /// Nothing but that the exit, behind so many `fronts`, does not work.
    pub(super) fn new(fronts: usize, can_log_in: bool) -> Self {
        let mut works = vec![Some(false)];
        works.resize(fronts + 1, None);
        Self {
            works,
            login: if can_log_in {
                Login::Pending
            } else {
                Login::Silent
            },
            engine: None,
        }
    }

    pub(super) fn is_decided(&self) -> bool {
        match self.login {
            Login::Pending => false,
            Login::Silent => self.works.get(1) == Some(&Some(true)),
            Login::Refused | Login::Accepted => true,
        }
    }

    /// The error for the proxy `name`, whose route goes through `servers`: `error`, which the
    /// whole of it failed with, when nothing better is known.
    pub(super) fn answer(&self, name: &str, servers: &[ServerName], error: ApiError) -> ApiError {
        let blame = self.blame();
        tracing::info!(
            servers = servers.len(),
            ?blame,
            "looked for what fails in the route of a proxy"
        );
        match blame {
            Some(blame) => blame.error(name, servers),
            None => self.engine.clone().unwrap_or(error),
        }
    }

    fn blame(&self) -> Option<Blame> {
        match self.login {
            Login::Refused => return Some(Blame::Login),
            Login::Accepted => return Some(Blame::Internet),
            Login::Pending | Login::Silent => {}
        }
        // Whatever works was reached through all the servers in front of it, so they do too.
        let working = self
            .works
            .iter()
            .position(|works| *works == Some(true))
            .unwrap_or(self.works.len());
        let next = working.checked_sub(1)?;
        (self.works[next] == Some(false)).then_some(Blame::Server(next))
    }
}

impl Blame {
    /// Names proxies only, never an address or a user name.
    fn error(self, name: &str, servers: &[ServerName]) -> ApiError {
        let (code, message, front) = match self {
            Self::Server(0) => (
                ErrorCode::ProxyExitUnreachable,
                "the proxy does not answer through the one in front of it",
                front_name(servers, 1),
            ),
            Self::Server(place) => (
                ErrorCode::ProxyFrontUnreachable,
                "a proxy in front of this one can't be reached",
                front_name(servers, place),
            ),
            Self::Login => (
                ErrorCode::ProxyAuthFailed,
                "the proxy refused the user name or password",
                None,
            ),
            Self::Internet => (
                ErrorCode::ProxyExitNoInternet,
                "the proxy accepted the login, but nothing answers through it",
                None,
            ),
        };
        let error = ApiError::new(code, message).with_param("proxy", name);
        match front {
            Some(front) => error.with_param("front", front),
            None => error,
        }
    }
}

/// The saved proxy whose server is at `place`. `None` for a front node pasted together with
/// the exit itself; one pasted with another proxy goes by that one's name.
fn front_name(servers: &[ServerName], place: usize) -> Option<&str> {
    servers
        .get(1..=place)?
        .iter()
        .rev()
        .find_map(|server| match server {
            ServerName::Proxy(name) => Some(name.as_str()),
            ServerName::Pasted => None,
        })
}
