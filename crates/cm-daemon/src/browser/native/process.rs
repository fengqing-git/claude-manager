use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use cm_platform::browser_process::{BrowserChild, BrowserSpawn, spawn_browser_child};
use serde_json::{Value, json};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use super::bundle::Bundle;
use super::policy::Prepared;
use super::wire::{Channel, Request, invalid};
use crate::browser::exit_report::StopWhy;
use crate::browser::memory_guard::Role;
use crate::browser::regional::BrowserRegional;

pub(super) async fn serve(
    socket: UnixStream,
    bundle: Arc<Bundle>,
    profile: PathBuf,
    main: Arc<BrowserChild>,
    (stop, why): (CancellationToken, StopWhy),
    registry: Arc<Children>,
    regional: BrowserRegional,
) -> io::Result<()> {
    let channel = Channel::new(socket)?;
    match serve_requests(&channel, bundle, profile, main, &stop, &registry, &regional).await {
        Err(error) if error.kind() != io::ErrorKind::UnexpectedEof => {
            tracing::debug!(%error, "browser process channel ended");
            why.record(format!("the browser's process channel failed: {error}"));
        }
        _ => why.record("the browser's process channel closed"),
    }
    // The reason first: the session monitor reads it as soon as the stop is seen.
    stop.cancel();
    registry.finish().await
}

async fn serve_requests(
    channel: &Channel,
    bundle: Arc<Bundle>,
    profile: PathBuf,
    main: Arc<BrowserChild>,
    stop: &CancellationToken,
    registry: &Children,
    regional: &BrowserRegional,
) -> io::Result<()> {
    let mut last = 0;
    loop {
        let (request, descriptors) = tokio::select! {
            biased;
            () = stop.cancelled() => return Ok(()),
            result = channel.receive() => result?,
        };
        let id = request.id;
        if request.v != 1 || id == 0 || id > i32::MAX as u32 || id <= last {
            return Err(invalid());
        }
        last = id;
        let response = if request.op == "spawn" {
            let bundle = Arc::clone(&bundle);
            let profile = profile.clone();
            let parent = main.id();
            let cancelled = stop.clone();
            let regional = regional.clone();
            let outcome = tokio::task::spawn_blocking(move || {
                let prepared =
                    Prepared::new(request, descriptors, &bundle, &profile, parent, &regional)?;
                if cancelled.is_cancelled() {
                    return Err(io::Error::from(io::ErrorKind::Interrupted));
                }
                let role = prepared.role;
                start(prepared).map(|child| (child, role))
            })
            .await
            .map_err(io::Error::other)?;
            match outcome {
                Ok((child, role)) => registry.insert(id, child, role)?,
                Err(error) => {
                    let _ = channel
                        .send(&json!({"v":1,"id":id,"ok":false,"error":"rejected"}))
                        .await;
                    return Err(error);
                }
            }
        } else {
            registry.operate(id, request, descriptors)?
        };
        timeout(Duration::from_secs(5), channel.send(&response))
            .await
            .map_err(io::Error::other)??;
    }
}

fn start(prepared: Prepared) -> io::Result<BrowserChild> {
    let descriptors: Vec<_> = prepared
        .descriptors
        .iter()
        .map(|(fd, target)| (fd.as_fd(), *target))
        .collect();
    spawn_browser_child(&BrowserSpawn {
        program: &prepared.program,
        arguments: &prepared.arguments,
        environment: &prepared.environment,
        directory: Some(&prepared.directory),
        descriptors: &descriptors,
        process_group: prepared.new_process_group.then_some(0),
        disclaim_responsibility: prepared.disclaim,
        cpu_mitigations: prepared.mitigations,
    })
}

struct Helper {
    child: BrowserChild,
    role: Role,
}

#[derive(Default)]
struct Registry {
    children: BTreeMap<String, Helper>,
    used_pids: BTreeSet<u32>,
    rejected: Vec<BrowserChild>,
}

#[derive(Default)]
pub(super) struct Children(Mutex<Registry>);

impl Children {
    fn state(&self) -> MutexGuard<'_, Registry> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn insert(&self, id: u32, child: BrowserChild, role: Role) -> io::Result<Value> {
        self.state().insert(id, child, role)
    }

    fn operate(&self, id: u32, request: Request, descriptors: Vec<OwnedFd>) -> io::Result<Value> {
        self.state().operate(id, request, descriptors)
    }

    /// The helpers still running. Checking reaps the ones that exited, so a killed helper's
    /// last recorded footprint never counts again.
    pub(super) fn live(&self) -> Vec<(u32, Role)> {
        self.state()
            .children
            .values()
            .filter(|helper| matches!(helper.child.try_wait(), Ok(None)))
            .map(|helper| (helper.child.id(), helper.role))
            .collect()
    }

    /// Ends the renderer started as `pid`; `false` when no running renderer has that PID.
    pub(super) fn kill_renderer(&self, pid: u32) -> io::Result<bool> {
        let state = self.state();
        let Some(helper) = state
            .children
            .values()
            .find(|helper| helper.child.id() == pid && helper.role == Role::Renderer)
        else {
            return Ok(false);
        };
        Ok(helper.child.signal(true)?.is_none())
    }

    pub(super) async fn finish(&self) -> io::Result<()> {
        // The network service may still be committing cookies after the control pipe closes.
        let exited = timeout(Duration::from_secs(5), async {
            loop {
                if self.state().all_exited()? {
                    return Ok::<_, io::Error>(());
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        match exited {
            Ok(result) => result,
            Err(_) => self.shutdown().await,
        }
    }

    pub(super) async fn shutdown(&self) -> io::Result<()> {
        self.state().stop_all()?;
        timeout(Duration::from_secs(5), async {
            loop {
                if self.state().all_exited()? {
                    return Ok(());
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .map_err(io::Error::other)?
    }
}

impl Registry {
    fn insert(&mut self, id: u32, child: BrowserChild, role: Role) -> io::Result<Value> {
        if self.children.len() >= 4096
            || self
                .children
                .values()
                .filter(|helper| matches!(helper.child.try_wait(), Ok(None)))
                .count()
                >= 256
            || !self.used_pids.insert(child.id())
        {
            self.rejected.push(child);
            return Err(invalid());
        }
        let mut random = [0u8; 16];
        if let Err(error) = getrandom::fill(&mut random) {
            self.rejected.push(child);
            return Err(io::Error::other(error));
        }
        let token: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        let pid = child.id();
        if self.children.contains_key(&token) {
            self.rejected.push(child);
            return Err(invalid());
        }
        self.children.insert(token.clone(), Helper { child, role });
        Ok(json!({"v":1,"id":id,"ok":true,"pid":pid,"token":token}))
    }

    fn every_child(&self) -> impl Iterator<Item = &BrowserChild> {
        self.children
            .values()
            .map(|helper| &helper.child)
            .chain(&self.rejected)
    }

    fn stop_all(&self) -> io::Result<()> {
        let mut failure = None;
        for child in self.every_child() {
            if let Err(error) = child.signal(true) {
                failure.get_or_insert(error);
            }
        }
        failure.map_or(Ok(()), Err)
    }

    fn all_exited(&self) -> io::Result<bool> {
        let mut exited = true;
        for child in self.every_child() {
            exited &= child.try_wait()?.is_some();
        }
        Ok(exited)
    }

    fn operate(&self, id: u32, request: Request, descriptors: Vec<OwnedFd>) -> io::Result<Value> {
        if !descriptors.is_empty()
            || request.argv.is_some()
            || request.env.is_some()
            || request.fd_map.is_some()
            || request.cwd.is_some()
            || request.new_process_group.is_some()
            || request.disclaim_responsibility.is_some()
            || request.cpu_mitigations.is_some()
        {
            return Err(invalid());
        }
        let token = request.token.ok_or_else(invalid)?;
        if token.len() != 32
            || !token
                .bytes()
                .all(|value| value.is_ascii_digit() || (b'a'..=b'f').contains(&value))
        {
            return Err(invalid());
        }
        let child = &self.children.get(&token).ok_or_else(invalid)?.child;
        if request.pid != Some(child.id()) {
            return Err(invalid());
        }
        let status = match request.op.as_str() {
            "status" if request.signal.is_none() => child.try_wait()?,
            "terminate" if matches!(request.signal, Some(9 | 15)) => {
                child.signal(request.signal == Some(9))?
            }
            _ => return Err(invalid()),
        };
        Ok(match status {
            None => json!({"v":1,"id":id,"ok":true,"running":true}),
            Some(status) => {
                if let Some(code) = status.code {
                    json!({"v":1,"id":id,"ok":true,"running":false,"exit_code":code})
                } else {
                    json!({"v":1,"id":id,"ok":true,"running":false,"signal":status.signal.ok_or_else(invalid)?})
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn sleeper() -> BrowserChild {
        let arguments = ["30".into()];
        spawn_browser_child(&BrowserSpawn {
            program: Path::new("/bin/sleep"),
            arguments: &arguments,
            environment: &[],
            directory: None,
            descriptors: &[],
            process_group: None,
            disclaim_responsibility: false,
            cpu_mitigations: false,
        })
        .unwrap()
    }

    #[test]
    fn wrong_token_or_pid_never_signals_an_owned_child() {
        let child = sleeper();
        let pid = child.id();
        let mut registry = Registry::default();
        let response = registry.insert(1, child, Role::Renderer).unwrap();
        let token = response["token"].as_str().unwrap();
        for (candidate, target) in [("00000000000000000000000000000000", pid), (token, pid + 1)] {
            let request = serde_json::from_value(
                json!({"v":1,"id":2,"op":"terminate","pid":target,"token":candidate,"signal":9}),
            )
            .unwrap();
            assert!(registry.operate(2, request, vec![]).is_err());
            assert_eq!(registry.children[token].child.try_wait().unwrap(), None);
        }
        let request = serde_json::from_value(
            json!({"v":1,"id":3,"op":"terminate","pid":pid,"token":token,"signal":9}),
        )
        .unwrap();
        assert_eq!(registry.operate(3, request, vec![]).unwrap()["ok"], true);
    }

    #[tokio::test]
    async fn shutdown_waits_for_every_recorded_helper_to_exit() {
        let registry = Children::default();
        for id in 1..=3 {
            registry.insert(id, sleeper(), Role::Utility).unwrap();
        }
        registry.shutdown().await.unwrap();
        assert!(
            registry.state().children.values().all(|helper| helper
                .child
                .try_wait()
                .unwrap()
                .is_some())
        );
    }

    #[tokio::test]
    async fn the_memory_watch_sees_running_helpers_and_ends_only_renderers() {
        let registry = Children::default();
        let (renderer, gpu) = (sleeper(), sleeper());
        let (renderer_pid, gpu_pid) = (renderer.id(), gpu.id());
        registry.insert(1, renderer, Role::Renderer).unwrap();
        registry.insert(2, gpu, Role::Gpu).unwrap();
        let mut live = registry.live();
        live.sort_unstable_by_key(|(pid, _)| *pid);
        let mut expected = vec![(renderer_pid, Role::Renderer), (gpu_pid, Role::Gpu)];
        expected.sort_unstable_by_key(|(pid, _)| *pid);
        assert_eq!(live, expected);

        assert!(!registry.kill_renderer(gpu_pid).unwrap());
        assert!(!registry.kill_renderer(renderer_pid + gpu_pid).unwrap());
        assert!(registry.kill_renderer(renderer_pid).unwrap());
        timeout(Duration::from_secs(5), async {
            while registry.live().len() != 1 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(registry.live(), vec![(gpu_pid, Role::Gpu)]);
        assert!(!registry.kill_renderer(renderer_pid).unwrap());
        registry.shutdown().await.unwrap();
    }
}
