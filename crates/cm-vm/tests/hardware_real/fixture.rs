use std::path::PathBuf;
use std::time::{Duration, Instant};

use cm_guest::{GuestClient, RunOpts};
use cm_model::HardwareProfile;
use cm_vm::image::{ImageCache, ImageSource};
use cm_vm::qemu::QemuHypervisor;
use cm_vm::seed::{GuestNetwork, GuestUser, SeedConfig, SeedKeys, write_seed_with_bridge};
use cm_vm::{
    GuestOwner, Hypervisor, LaunchedVm, MacAddress, NicSpec, ShareSet, VmEvent, VmSpec, disk,
};
use uuid::Uuid;

pub struct Machine {
    pub profile: HardwareProfile,
    pub directory: tempfile::TempDir,
    pub hypervisor: QemuHypervisor,
    pub spec: VmSpec,
    pub user: GuestUser,
    vm: Option<LaunchedVm>,
    client: Option<GuestClient>,
    peer: Option<tokio::task::JoinHandle<std::io::Result<()>>>,
}

impl Machine {
    pub async fn new(profile: HardwareProfile) -> Self {
        let mut machine = Self::staged(profile).await;
        machine.start().await;
        machine.storage_marker(true).await;
        machine
    }

    pub async fn staged(profile: HardwareProfile) -> Self {
        let home = std::env::var_os("CM_HOME").map(PathBuf::from).unwrap();
        assert!(
            home.is_absolute(),
            "CM_HOME must be an absolute test data path"
        );
        let image = ImageCache::new(
            home.join("components/linux"),
            home.join("downloads"),
            ImageSource::default(),
        )
        .unwrap()
        .current()
        .unwrap()
        .expect("install the test base image first");
        let directory = tempfile::Builder::new()
            .prefix("hardware-acceptance-")
            .tempdir_in(home)
            .unwrap();
        let state = directory.path().join("vm");
        std::fs::create_dir(&state).unwrap();
        disk::create_instance_disk(
            &image.disk,
            &state.join("disk.img"),
            disk::DEFAULT_DISK_SIZE,
        )
        .unwrap();
        let account = nix::unistd::User::from_uid(nix::unistd::getuid())
            .unwrap()
            .unwrap();
        let user = GuestUser::from_host(
            &account.name,
            account.uid.as_raw(),
            account.gid.as_raw(),
            &account.dir,
        )
        .unwrap();
        let keys = cm_guest::keys::create_instance_keys(&directory.path().join("keys")).unwrap();
        let id = Uuid::new_v4();
        let mac = MacAddress::parse(&profile.nic.mac).unwrap();
        let config = SeedConfig {
            instance_id: id,
            hostname: format!("fixture-{}", &id.to_string()[..8]),
            user: user.clone(),
            mac,
            network: GuestNetwork::default(),
            keys: SeedKeys {
                authorized_key: keys.client_public.clone(),
                host_private_key: keys.host_private.clone(),
                host_public_key: keys.host_public.clone(),
            },
            timezone: "UTC".into(),
        };
        let helper = std::env::var_os("CM_VMHELPER").map(PathBuf::from).unwrap();
        let hypervisor = QemuHypervisor::with_helper(&helper).unwrap();
        write_seed_with_bridge(
            &config,
            &state.join("seed.img"),
            hypervisor.guest_bridge_seed().unwrap().as_ref(),
        )
        .unwrap();
        let spec = VmSpec {
            id: id.to_string(),
            cpus: 2,
            memory_mib: 2048,
            root_disk: state.join("disk.img"),
            seed_disk: state.join("seed.img"),
            nics: vec![NicSpec {
                mac,
                mtu: NicSpec::DEFAULT_MTU,
            }],
            shares: ShareSet::default(),
            state_dir: state,
            guest_owner: GuestOwner {
                uid: user.uid,
                gid: user.gid,
            },
            hardware: Some(profile.clone()),
            hidden: Vec::new(),
            seed_identity: None,
        };
        Self {
            profile,
            directory,
            hypervisor,
            spec,
            user,
            vm: None,
            client: None,
            peer: None,
        }
    }

    pub async fn start(&mut self) {
        self.hypervisor.prepare(&self.spec).await.unwrap();
        let mut vm = self.hypervisor.launch(self.spec.clone()).await.unwrap();
        self.peer = Some(tokio::spawn(super::network::serve(
            vm.nic_fds.pop().unwrap(),
        )));
        vm.control.start().await.unwrap();
        self.vm = Some(vm);
        let auth =
            cm_guest::keys::load_guest_auth(&self.directory.path().join("keys"), &self.user.name)
                .unwrap();
        let started = Instant::now();
        let client = loop {
            if let Ok(stream) = self.vm.as_ref().unwrap().guest.connect(22).await
                && let Ok(client) = GuestClient::connect(stream, &auth).await
            {
                break client;
            }
            assert!(
                started.elapsed() < Duration::from_secs(120),
                "SSH never became ready"
            );
            tokio::time::sleep(Duration::from_millis(250)).await;
        };
        let output = client
            .run("cloud-init status --wait", RunOpts::default())
            .await
            .unwrap();
        assert!(output.status.is_success(), "{}", output.stdout_text());
        self.client = Some(client);
    }

    pub async fn inventory(&self) -> serde_json::Value {
        let script = format!("python3 - <<'PY'\n{}\nPY", include_str!("inventory.py"));
        let output = self
            .client
            .as_ref()
            .unwrap()
            .run(&script, RunOpts::sudo())
            .await
            .unwrap();
        assert!(output.status.is_success(), "{}", output.stderr_text());
        serde_json::from_str(&output.stdout_text()).unwrap()
    }

    pub async fn check_network(&self) {
        let output = self
            .client
            .as_ref()
            .unwrap()
            .run("ping -c 1 -W 3 10.98.0.1", RunOpts::default())
            .await
            .unwrap();
        assert!(
            output.status.is_success(),
            "{} {}",
            output.stdout_text(),
            output.stderr_text()
        );
    }

    pub async fn storage_marker(&self, create: bool) {
        let mut command = if create {
            format!(
                "printf '%s' '{}' > /var/tmp/cm-hardware-identity; sync; ",
                self.spec.id
            )
        } else {
            String::new()
        };
        command.push_str(&format!(
            "test \"$(cat /var/tmp/cm-hardware-identity)\" = '{id}'",
            id = self.spec.id
        ));
        let result = self
            .client
            .as_ref()
            .unwrap()
            .run(&command, RunOpts::sudo())
            .await
            .unwrap();
        assert!(result.status.is_success(), "{}", result.stderr_text());
    }

    pub async fn restart(&mut self) {
        self.stop().await;
        self.start().await;
        self.storage_marker(false).await;
    }

    pub async fn stop(&mut self) {
        self.client = None;
        if let Some(mut vm) = self.vm.take() {
            vm.control.request_stop().await.unwrap();
            let stopped = tokio::time::timeout(Duration::from_secs(45), async {
                loop {
                    match vm.events.recv().await {
                        Some(VmEvent::GuestStopped) => break,
                        Some(VmEvent::Running) => {}
                        other => panic!("unexpected VM event: {other:?}"),
                    }
                }
            })
            .await;
            assert!(stopped.is_ok(), "guest did not shut down");
        }
        if let Some(peer) = self.peer.take() {
            peer.abort();
        }
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        if let Some(peer) = self.peer.take() {
            peer.abort();
        }
    }
}
