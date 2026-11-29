//! Boots a real VM through the public API and reaches SSH over the serial bridge.
//!
//! Needs Apple Silicon, `just vm-assets` and an installed base image. Run with:
//!
//! ```text
//! export CARGO_TARGET_DIR=$PWD/target/ws-vm CM_HOME=$PWD/target/spike/vm
//! just vm-assets
//! cargo test -p cm-vm --test real_vm -- --ignored --nocapture
//! ```

#![cfg(target_os = "macos")]
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use cm_guest::{GuestClient, RunOpts};
use cm_model::{HardwareArch, HardwareProfile};
use cm_vm::image::{ImageCache, ImageSource};
use cm_vm::qemu::QemuHypervisor;
use cm_vm::seed::{GuestNetwork, GuestUser, SeedConfig, SeedKeys, write_seed_with_bridge};
use cm_vm::{GuestOwner, Hypervisor, MacAddress, NicSpec, ShareSet, VmEvent, VmSpec, disk};
use uuid::Uuid;

fn home() -> PathBuf {
    std::env::var_os("CM_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/spike/vm"))
}

fn helper() -> PathBuf {
    std::env::var_os("CM_VMHELPER")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("CARGO_TARGET_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"))
                .join("debug/cm-vmhelper")
        })
}

#[tokio::test]
#[ignore = "boots a real VM; see the file header"]
async fn boots_and_answers_over_ssh() {
    let home = home();
    let image = ImageCache::new(
        home.join("components/linux"),
        home.join("downloads"),
        ImageSource::default(),
    )
    .unwrap()
    .current()
    .unwrap()
    .expect("install the base image first");
    // Same volume as the image, so the disk is an APFS clone.
    let instance = tempfile::Builder::new()
        .prefix("real-vm-")
        .tempdir_in(&home)
        .unwrap();
    let vm_dir = instance.path().join("vm");
    std::fs::create_dir_all(&vm_dir).unwrap();
    let id = Uuid::new_v4();
    disk::create_instance_disk(
        &image.disk,
        &vm_dir.join("disk.img"),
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
    let keys = cm_guest::keys::create_instance_keys(&instance.path().join("keys")).unwrap();
    let mac = MacAddress::for_instance(&id.to_string());
    let mut hardware =
        HardwareProfile::generate_for(HardwareArch::Aarch64, [0x91; 32], &[], 2048).unwrap();
    hardware.nic.mac = mac.to_string();
    let seed = SeedConfig {
        instance_id: id,
        hostname: "cmfixture-test".into(),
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
    let hypervisor = QemuHypervisor::with_helper(&helper()).unwrap();
    write_seed_with_bridge(
        &seed,
        &vm_dir.join("seed.img"),
        hypervisor.guest_bridge_seed().unwrap().as_ref(),
    )
    .unwrap();
    let spec = VmSpec {
        id: id.to_string(),
        cpus: 2,
        memory_mib: 2048,
        root_disk: vm_dir.join("disk.img"),
        seed_disk: vm_dir.join("seed.img"),
        nics: vec![NicSpec {
            mac,
            mtu: NicSpec::DEFAULT_MTU,
        }],
        shares: ShareSet::default(),
        state_dir: vm_dir.clone(),
        guest_owner: GuestOwner {
            uid: user.uid,
            gid: user.gid,
        },
        hardware: Some(hardware.clone()),
        hidden: Vec::new(),
        seed_identity: None,
    };
    hypervisor.prepare(&spec).await.unwrap();
    let mut vm = hypervisor.launch(spec).await.unwrap();
    // Keep the NIC open (unattached) for the VM's lifetime.
    let _nic = vm.nic_fds.pop().unwrap();
    let started = Instant::now();
    vm.control.start().await.unwrap();

    let auth = cm_guest::keys::load_guest_auth(&instance.path().join("keys"), &user.name).unwrap();
    let client = loop {
        if let Ok(stream) = vm.guest.connect(22).await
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
    println!("SSH ready after {:?}", started.elapsed());

    let output = client
        .run(
            "cloud-init status --wait >/dev/null; id -u; echo $HOME",
            RunOpts::default(),
        )
        .await
        .unwrap();
    assert_eq!(
        output.stdout_text(),
        format!("{}\n{}\n", user.uid, user.home)
    );
    // The seed leaves nothing for cloud-init to fail on (the locale used to).
    let status = client
        .run("cloud-init status", RunOpts::default())
        .await
        .unwrap();
    assert_eq!(status.stdout_text(), "status: done\n");

    let identity = client
        .run(
            "cat /sys/class/dmi/id/product_uuid /sys/class/dmi/id/board_serial /sys/block/vda/serial",
            RunOpts::sudo(),
        )
        .await
        .unwrap();
    assert!(identity.status.is_success(), "{}", identity.stderr_text());
    let identity = identity.stdout_text();
    let lines: Vec<_> = identity.lines().collect();
    assert_eq!(
        lines[0].to_ascii_lowercase(),
        hardware.system.uuid.to_string()
    );
    assert_eq!(lines[1], hardware.board.serial);
    assert_eq!(
        lines[2],
        hardware.disks[0]
            .serial
            .chars()
            .take(20)
            .collect::<String>()
    );

    let devices = client
        .run(
            "for device in /sys/bus/pci/devices/*; do if test -f \"$device/vendor\"; then printf '%s:%s\\n' \"$(cat \"$device/vendor\")\" \"$(cat \"$device/device\")\"; fi; done",
            RunOpts::default(),
        )
        .await
        .unwrap();
    assert!(devices.status.is_success(), "{}", devices.stderr_text());
    let devices = devices.stdout_text();
    assert!(
        devices.lines().any(|device| device == "0x1af4:0x1050"),
        "{devices}"
    );
    assert!(
        devices.lines().any(|device| device == "0x1b36:0x000d"),
        "{devices}"
    );
    println!("Hardware UUID, board/disk serials and GPU/xHCI PCI enumeration match");

    // A guest flooding its console must not grow the Mac's log without bound.
    let flood = client
        .run(
            "head -c 20000000 /dev/zero | tr '\\000' x > /dev/hvc0",
            RunOpts::sudo(),
        )
        .await
        .unwrap();
    assert!(flood.status.is_success(), "{}", flood.stderr_text());
    tokio::time::sleep(Duration::from_millis(500)).await;
    let size = |name: &str| std::fs::metadata(vm_dir.join(name)).map_or(0, |file| file.len());
    let (current, previous) = (size("console.log"), size("console.log.1"));
    println!("console.log {current} bytes, console.log.1 {previous} bytes");
    assert!(
        current <= 4 << 20 && previous <= 4 << 20,
        "{current} / {previous}"
    );
    assert!(previous > 0, "the log was never rotated");

    vm.control.request_stop().await.unwrap();
    let stopped = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            match vm.events.recv().await {
                Some(VmEvent::GuestStopped) => return true,
                Some(VmEvent::Running) => continue,
                _ => return false,
            }
        }
    })
    .await;
    assert_eq!(stopped, Ok(true));
}
