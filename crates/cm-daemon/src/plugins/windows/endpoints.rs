//! Where plugins listen for their linked windows: names the daemon chose, each for one window,
//! and the check that it is the plugin's own program that listens there.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_platform::{ProcessIdentity, ipc};
use tokio::time::Instant;

/// How long a name stays good until a window is asked for.
const LIFETIME: Duration = Duration::from_secs(10 * 60);
/// Names one plugin holds at once; another one takes the place of its oldest.
const MOST: usize = 8;
const CONNECT_LIMIT: Duration = Duration::from_secs(2);
const BUSY_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Debug, Clone)]
pub(super) struct Endpoint {
    plugin: String,
    /// As this daemon and the window's program reach it.
    pub(super) socket: PathBuf,
    /// As the plugin uses it.
    pub(super) address: String,
    since: Instant,
}

impl Endpoint {
    pub(super) fn new(plugin: &str, socket: PathBuf) -> io::Result<Self> {
        let address = ipc::address(&socket)?;
        Ok(Self {
            plugin: plugin.to_owned(),
            socket,
            address,
            since: Instant::now(),
        })
    }

    fn is_fresh(&self) -> bool {
        self.since.elapsed() < LIFETIME
    }
}

/// The names handed out and not used yet, the oldest first.
#[derive(Default)]
pub(super) struct Endpoints(Vec<Endpoint>);

impl Endpoints {
    /// Adds `endpoint`; the sockets of those that make room for it, or are too old.
    pub(super) fn add(&mut self, endpoint: Endpoint) -> Vec<PathBuf> {
        let mut dropped: Vec<Endpoint> = self.0.extract_if(.., |known| !known.is_fresh()).collect();
        let is_theirs = |known: &Endpoint| known.plugin == endpoint.plugin;
        if self.0.iter().filter(|known| is_theirs(known)).count() >= MOST
            && let Some(oldest) = self.0.iter().position(is_theirs)
        {
            dropped.push(self.0.remove(oldest));
        }
        self.0.push(endpoint);
        dropped.into_iter().map(|known| known.socket).collect()
    }

    /// The plugin's endpoint at `address`, which nobody else gets from then on.
    pub(super) fn take(&mut self, plugin: &str, address: &str) -> Option<Endpoint> {
        let at = self.0.iter().position(|known| {
            known.plugin == plugin && known.address == address && known.is_fresh()
        })?;
        Some(self.0.remove(at))
    }

    /// Takes back an endpoint no window was opened for.
    pub(super) fn give_back(&mut self, endpoint: Endpoint) {
        let at = self
            .0
            .partition_point(|known| known.since <= endpoint.since);
        self.0.insert(at, endpoint);
    }

    pub(super) fn forget_all_of(&mut self, plugin: &str) -> Vec<PathBuf> {
        self.0
            .extract_if(.., |known| known.plugin == plugin)
            .map(|known| known.socket)
            .collect()
    }

    pub(super) fn has(&self, socket: &Path) -> bool {
        self.0.iter().any(|known| known.socket == socket)
    }
}

/// Removes the sockets left behind; a pipe on Windows leaves nothing.
pub(super) fn remove(sockets: Vec<PathBuf>) {
    if cfg!(unix) {
        for socket in sockets {
            let _ = std::fs::remove_file(socket);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Problem {
    /// Nobody listens there.
    Missing,
    /// Something else than the plugin's program does.
    Foreign,
}

/// Connects to `socket` once, without a word, to see that `program` is who listens there.
pub(super) async fn check(socket: &Path, program: Option<&ProcessIdentity>) -> Result<(), Problem> {
    look(socket)?;
    let stream = tokio::time::timeout(CONNECT_LIMIT, reach(socket))
        .await
        .map_err(|_elapsed| Problem::Missing)??;
    let server = ipc::peer_process_id(&stream).map_err(|_| Problem::Foreign)?;
    drop(stream);
    let found = tokio::task::spawn_blocking(move || ProcessIdentity::of(server)).await;
    match (found, program) {
        (Ok(Ok(Some(found))), Some(program)) if found.is_same_process(program) => Ok(()),
        _ => Err(Problem::Foreign),
    }
}

async fn reach(socket: &Path) -> Result<ipc::Stream, Problem> {
    loop {
        match ipc::connect(socket).await {
            Ok(stream) => return Ok(stream),
            // Windows: every instance of the pipe is taken for the moment.
            Err(error) if cfg!(windows) && error.raw_os_error() == Some(231) => {
                tokio::time::sleep(BUSY_INTERVAL).await;
            }
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                return Err(Problem::Foreign);
            }
            Err(_) => return Err(Problem::Missing),
        }
    }
}

/// A socket of this user's, and no link to one elsewhere.
#[cfg(unix)]
fn look(socket: &Path) -> Result<(), Problem> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let metadata = match std::fs::symlink_metadata(socket) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(Problem::Missing),
        Err(_) => return Err(Problem::Foreign),
    };
    let is_own = metadata.uid() == nix::unistd::Uid::effective().as_raw();
    if metadata.file_type().is_socket() && is_own {
        Ok(())
    } else {
        Err(Problem::Foreign)
    }
}

/// A pipe's name alone says who may serve it; [`ipc::connect`] checks who does.
#[cfg(windows)]
fn look(_socket: &Path) -> Result<(), Problem> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoint(plugin: &str, name: &str) -> Endpoint {
        Endpoint::new(plugin, std::env::temp_dir().join(name)).unwrap()
    }

    #[tokio::test(start_paused = true)]
    async fn a_name_is_good_for_one_window_of_its_plugin_for_ten_minutes() {
        let mut endpoints = Endpoints::default();
        let mine = endpoint("a", "w000001");
        let address = mine.address.clone();
        assert!(endpoints.add(mine).is_empty());
        assert!(endpoints.take("b", &address).is_none(), "another plugin's");
        assert!(endpoints.take("a", "elsewhere").is_none());
        let taken = endpoints.take("a", &address).expect("its own");
        assert!(endpoints.take("a", &address).is_none(), "used");

        endpoints.give_back(taken);
        tokio::time::advance(LIFETIME - Duration::from_secs(1)).await;
        let taken = endpoints.take("a", &address).expect("still good");
        endpoints.give_back(taken);
        tokio::time::advance(Duration::from_secs(1)).await;
        assert!(endpoints.take("a", &address).is_none(), "too old");
        let dropped = endpoints.add(endpoint("b", "w000002"));
        assert_eq!(dropped, [std::env::temp_dir().join("w000001")]);
    }

    #[tokio::test(start_paused = true)]
    async fn the_ninth_name_takes_the_place_of_the_plugins_oldest() {
        let mut endpoints = Endpoints::default();
        assert!(endpoints.add(endpoint("b", "wother")).is_empty());
        for number in 0..MOST {
            tokio::time::advance(Duration::from_secs(1)).await;
            assert!(
                endpoints
                    .add(endpoint("a", &format!("w{number}")))
                    .is_empty()
            );
        }
        let dropped = endpoints.add(endpoint("a", "wlast"));
        assert_eq!(dropped, [std::env::temp_dir().join("w0")]);
        assert!(endpoints.has(&std::env::temp_dir().join("wother")));
        assert_eq!(endpoints.forget_all_of("a").len(), MOST);
        assert!(endpoints.has(&std::env::temp_dir().join("wother")));
    }

    #[cfg(unix)]
    mod listening {
        use super::*;

        fn me() -> ProcessIdentity {
            ProcessIdentity::of(std::process::id()).unwrap().unwrap()
        }

        #[tokio::test]
        async fn the_plugins_own_program_must_listen_there() {
            let folder = tempfile::tempdir().unwrap();
            let socket = folder.path().join("w3c91e0");
            assert_eq!(check(&socket, Some(&me())).await, Err(Problem::Missing));
            let _listener = ipc::Listener::bind(&socket).unwrap();
            assert_eq!(check(&socket, Some(&me())).await, Ok(()));

            let mut other = me();
            other.pid += 1;
            assert_eq!(check(&socket, Some(&other)).await, Err(Problem::Foreign));
            // The same id, taken over by a later process.
            let mut earlier = me();
            earlier.start_time_us -= 1;
            assert_eq!(check(&socket, Some(&earlier)).await, Err(Problem::Foreign));
            assert_eq!(check(&socket, None).await, Err(Problem::Foreign));
        }

        #[tokio::test]
        async fn a_link_a_file_and_a_socket_nobody_serves_are_not_endpoints() {
            let folder = tempfile::tempdir().unwrap();
            let elsewhere = folder.path().join("elsewhere");
            let _listener = ipc::Listener::bind(&elsewhere).unwrap();
            let link = folder.path().join("wlink");
            std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
            assert_eq!(check(&link, Some(&me())).await, Err(Problem::Foreign));

            let file = folder.path().join("wfile");
            std::fs::write(&file, b"").unwrap();
            assert_eq!(check(&file, Some(&me())).await, Err(Problem::Foreign));

            let left = folder.path().join("wleft");
            drop(std::os::unix::net::UnixListener::bind(&left).unwrap());
            assert_eq!(check(&left, Some(&me())).await, Err(Problem::Missing));
        }
    }
}
