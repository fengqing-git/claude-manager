//! Shared folders on a real VM: what Linux can and cannot do through virtio-fs.
//!
//! Needs Apple Silicon, `just helper` and an installed base image. Run with:
//!
//! ```text
//! export CM_HOME=$PWD/target/spike/vm
//! just helper
//! cargo test -p cm-vm --test real_shares -- --ignored --nocapture
//! ```

#![cfg(target_os = "macos")]
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cm_guest::{GuestClient, RunOpts};
use cm_vm::image::{ImageCache, ImageSource};
use cm_vm::qemu::QemuHypervisor;
use cm_vm::seed::{GuestNetwork, GuestUser, SeedConfig, SeedKeys, write_seed_with_bridge};
use cm_vm::{
    GuestOwner, Hypervisor, LaunchedVm, MacAddress, NicSpec, ShareKey, ShareSet, SharedDir,
    VmEvent, VmSpec, disk,
};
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

/// What the helper and the guest console said, when the test fails.
struct LogsOnFailure(PathBuf);

impl Drop for LogsOnFailure {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            return;
        }
        for name in ["helper.log", "console.log"] {
            let text = std::fs::read(self.0.join(name)).unwrap_or_default();
            let tail = &text[text.len().saturating_sub(6000)..];
            println!("--- {name}\n{}", String::from_utf8_lossy(tail));
        }
    }
}

struct Guest {
    client: GuestClient,
}

impl Guest {
    /// Runs as root and returns stdout; a failure says what failed.
    async fn root(&self, script: &str) -> String {
        println!("# {script}");
        let output = self.client.run(script, RunOpts::sudo()).await.unwrap();
        assert!(
            output.status.is_success(),
            "{script}\nstdout: {}\nstderr: {}",
            output.stdout_text(),
            output.stderr_text()
        );
        output.stdout_text()
    }

    /// Runs as the guest user.
    async fn user(&self, script: &str) -> String {
        println!("$ {script}");
        let output = self.client.run(script, RunOpts::default()).await.unwrap();
        assert!(
            output.status.is_success(),
            "{script}\nstdout: {}\nstderr: {}",
            output.stdout_text(),
            output.stderr_text()
        );
        output.stdout_text()
    }

    /// The exit code of a script that is expected to fail, with its stderr.
    async fn fails(&self, script: &str) -> String {
        let output = self.client.run(script, RunOpts::default()).await.unwrap();
        assert!(
            !output.status.is_success(),
            "{script} should have failed\nstdout: {}",
            output.stdout_text()
        );
        output.stderr_text()
    }
}

fn share_set(shares: &[(&str, &Path, bool)]) -> ShareSet {
    let mut set = ShareSet::default();
    for (key, path, read_only) in shares {
        set.0.insert(
            ShareKey::new(*key).unwrap(),
            SharedDir {
                host_path: path.to_path_buf(),
                read_only: *read_only,
                conversations: None,
            },
        );
    }
    set
}

async fn boot(
    instance: &Path,
    shares: ShareSet,
    guest_owner: &mut Option<GuestOwner>,
) -> (LaunchedVm, Guest) {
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
    let vm_dir = instance.join("vm");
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
    let keys = cm_guest::keys::create_instance_keys(&instance.join("keys")).unwrap();
    let mac = MacAddress::for_instance(&id.to_string());
    let seed = SeedConfig {
        instance_id: id,
        hostname: "cmfixture-shares".into(),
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
    let owner = GuestOwner {
        uid: user.uid,
        gid: user.gid,
    };
    *guest_owner = Some(owner);
    let spec = VmSpec {
        id: id.to_string(),
        cpus: 4,
        memory_mib: 4096,
        root_disk: vm_dir.join("disk.img"),
        seed_disk: vm_dir.join("seed.img"),
        nics: vec![NicSpec {
            mac,
            mtu: NicSpec::DEFAULT_MTU,
        }],
        shares,
        state_dir: vm_dir.clone(),
        guest_owner: owner,
        hardware: None,
        hidden: Vec::new(),
        seed_identity: None,
    };
    let vm = hypervisor.launch(spec).await.unwrap();
    vm.control.start().await.unwrap();
    let auth = cm_guest::keys::load_guest_auth(&instance.join("keys"), &user.name).unwrap();
    let started = Instant::now();
    let client = loop {
        if let Ok(stream) = vm.guest.connect(22).await
            && let Ok(client) = GuestClient::connect(stream, &auth).await
        {
            break client;
        }
        assert!(
            started.elapsed() < Duration::from_secs(180),
            "SSH never became ready"
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
    };
    let guest = Guest { client };
    guest
        .root("cloud-init status --wait >/dev/null; true")
        .await;
    (vm, guest)
}

#[tokio::test]
#[ignore = "boots a real VM; see the file header"]
async fn linux_uses_the_shared_folders_within_their_limits() {
    let home = std::fs::canonicalize(home()).unwrap();
    let instance = tempfile::Builder::new()
        .prefix("real-shares-")
        .tempdir_in(&home)
        .unwrap();
    let _report = LogsOnFailure(instance.path().join("vm"));
    let folders = instance.path().join("folders");
    let writable = folders.join("work 專案");
    let read_only = folders.join("docs");
    let outside = folders.join("outside");
    for folder in [&writable, &read_only, &outside] {
        std::fs::create_dir_all(folder).unwrap();
    }
    std::fs::write(outside.join("secret.txt"), "outside").unwrap();
    std::fs::write(read_only.join("readme.txt"), "keep me").unwrap();
    std::fs::write(writable.join("from-mac.txt"), "from the mac\n").unwrap();
    std::os::unix::fs::symlink(outside.join("secret.txt"), writable.join("escape")).unwrap();
    std::os::unix::fs::symlink(&outside, writable.join("escape-dir")).unwrap();

    let mut owner = None;
    let (mut vm, guest) = boot(
        instance.path(),
        share_set(&[("work", &writable, false), ("docs", &read_only, true)]),
        &mut owner,
    )
    .await;
    let owner = owner.unwrap();

    guest
        .root("mkdir -p /mnt/cm && mount -t virtiofs cm /mnt/cm && mount | grep ' /mnt/cm '")
        .await;
    assert_eq!(guest.root("ls -a /mnt/cm").await, ".\n..\ndocs\nwork\n");

    // Ordinary work, as the guest user.
    assert_eq!(
        guest.user("cat /mnt/cm/work/from-mac.txt").await,
        "from the mac\n"
    );
    let identity = guest
        .user("stat -c '%u %g' /mnt/cm/work/from-mac.txt")
        .await;
    assert_eq!(identity, format!("{} {}\n", owner.uid, owner.gid));
    guest
        .user(
            "set -eu; cd /mnt/cm/work; \
             echo hello > a.txt; mv a.txt b.txt; cat b.txt >/dev/null; \
             mkdir -p d/e/f; touch d/e/f/g; rm -r d; \
             ln b.txt hard.txt; [ \"$(stat -c %h hard.txt)\" = 2 ]; \
             [ \"$(stat -c %i hard.txt)\" = \"$(stat -c %i b.txt)\" ]; \
             ln -s b.txt link.txt; [ \"$(readlink link.txt)\" = b.txt ]; \
             chmod 750 b.txt; [ \"$(stat -c %a b.txt)\" = 750 ]; \
             touch -d '2020-02-03 04:05:06 UTC' b.txt; \
             [ \"$(stat -c %Y b.txt)\" = 1580702706 ]; \
             truncate -s 1M sparse; [ \"$(stat -c %s sparse)\" = 1048576 ]; \
             dd if=/dev/urandom of=big bs=1M count=64 status=none conv=fsync; \
             sha256sum big > big.sum; sha256sum -c big.sum >/dev/null; \
             printf 'x' | setfattr -n user.cm -v hello b.txt 2>/dev/null || true",
        )
        .await;
    assert_eq!(
        std::fs::read(writable.join("b.txt")).unwrap(),
        b"hello\n",
        "the write reached the Mac"
    );
    assert_eq!(
        std::fs::metadata(writable.join("big")).unwrap().len(),
        64 << 20
    );

    // Changes on the Mac show up in Linux without a remount.
    std::fs::write(writable.join("late.txt"), "written later").unwrap();
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!(
        guest.user("cat /mnt/cm/work/late.txt").await,
        "written later"
    );

    // Writable shared mmap and a real database, which sshfs could not do.
    let sqlite = guest
        .user(
            "cd /mnt/cm/work && python3 -I -c \"
import mmap, os, sqlite3
fd = os.open('m.bin', os.O_CREAT | os.O_RDWR, 0o600)
os.ftruncate(fd, 4096)
map = mmap.mmap(fd, 4096)
map[:5] = b'mmap!'
map.flush()
map.close()
os.close(fd)
print(open('m.bin','rb').read(5).decode())
db = sqlite3.connect('w.db')
print(db.execute('pragma journal_mode=wal').fetchone()[0])
db.execute('create table t(x)')
db.execute('insert into t values (42)')
db.commit()
print(db.execute('select x from t').fetchone()[0])
\"",
        )
        .await;
    assert_eq!(sqlite, "mmap!\nwal\n42\n");

    // A unix socket: tmux, ssh and language servers bind one inside the project.
    let socket = guest
        .user(
            "cd /mnt/cm/work && python3 -I -c \"
import socket
server = socket.socket(socket.AF_UNIX)
server.bind('s.sock')
server.listen(1)
client = socket.socket(socket.AF_UNIX)
client.connect('s.sock')
peer, _ = server.accept()
client.send(b'ping')
print(peer.recv(4).decode())
\"; rm s.sock",
        )
        .await;
    assert_eq!(socket, "ping\n");

    // A git repository with its index and object database.
    let git = guest
        .user(
            "set -eu; if command -v git >/dev/null; then cd /mnt/cm/work; git init -q repo; cd repo; \
             git config user.email t@example.invalid; git config user.name t; \
             echo one > f; git add f; git commit -qm one; git status --porcelain | wc -l; \
             else echo 0; fi",
        )
        .await;
    assert_eq!(git.trim(), "0");

    // The symlinks stay links in Linux and never reach the Mac's files behind them.
    let target = guest.user("readlink /mnt/cm/work/escape").await;
    assert_eq!(target.trim(), outside.join("secret.txt").to_str().unwrap());
    guest.fails("cat /mnt/cm/work/escape").await;
    guest.fails("ls /mnt/cm/work/escape-dir/").await;
    guest.fails("cat /mnt/cm/work/../secret.txt").await;

    // Read-only is enforced by the device, even for root.
    assert_eq!(guest.user("cat /mnt/cm/docs/readme.txt").await, "keep me");
    for script in [
        "echo x > /mnt/cm/docs/readme.txt",
        "touch /mnt/cm/docs/new",
        "rm /mnt/cm/docs/readme.txt",
        "mkdir /mnt/cm/docs/d",
        "mv /mnt/cm/docs/readme.txt /mnt/cm/docs/r",
        "chmod 600 /mnt/cm/docs/readme.txt",
    ] {
        let output = guest.client.run(script, RunOpts::sudo()).await.unwrap();
        assert!(!output.status.is_success(), "{script}");
    }
    assert_eq!(
        std::fs::read(read_only.join("readme.txt")).unwrap(),
        b"keep me"
    );
    assert!(!read_only.join("new").exists());

    // The virtual root cannot be changed.
    guest.root("! touch /mnt/cm/new 2>/dev/null").await;
    guest.root("! rmdir /mnt/cm/work 2>/dev/null").await;
    guest.root("! mv /mnt/cm/work /mnt/cm/w 2>/dev/null").await;

    // Withdrawing a folder takes effect at once, also for files already open.
    guest
        .user(
            "cd /; (exec 9</mnt/cm/docs/readme.txt; sleep 3; cat <&9 >/tmp/after 2>&1; \
             echo \"$?\" >/tmp/after.code) >/dev/null 2>&1 &",
        )
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    vm.shares
        .apply(&share_set(&[("work", &writable, false)]))
        .await
        .unwrap();
    assert_eq!(guest.root("ls -a /mnt/cm").await, ".\n..\nwork\n");
    guest.fails("cat /mnt/cm/docs/readme.txt").await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_ne!(
        guest.user("cat /tmp/after.code").await.trim(),
        "0",
        "a file left open must stop working when its folder is withdrawn"
    );

    // Adding one needs no restart.
    vm.shares
        .apply(&share_set(&[
            ("work", &writable, false),
            ("again", &read_only, true),
        ]))
        .await
        .unwrap();
    assert_eq!(guest.user("cat /mnt/cm/again/readme.txt").await, "keep me");

    // How fast everyday work is. Reported, not asserted.
    let timing = guest
        .user(
            "set -eu; cd /mnt/cm/work; mkdir perf; cd perf; \
             now() { date +%s%N; }; report() { echo \"$1: $(( ($(now) - $2) / 1000000 )) ms\"; }; \
             t=$(now); for i in $(seq 1 2000); do : > f$i; done; report 'create 2000 empty files' $t; \
             t=$(now); for i in $(seq 1 2000); do stat f$i >/dev/null; done; report 'stat 2000 files' $t; \
             t=$(now); find . -type f | wc -l >/dev/null; ls -l >/dev/null; report 'find and ls -l' $t; \
             t=$(now); dd if=/dev/zero of=big bs=1M count=512 status=none conv=fsync; report 'write 512 MiB' $t; \
             t=$(now); cat big >/dev/null; report 'read 512 MiB (page cache may help)' $t; \
             t=$(now); rm -rf ../perf; report 'delete all' $t",
        )
        .await;
    println!("{timing}");

    // Unmounting finishes, so Linux can power off.
    let started = Instant::now();
    guest.root("cd /; umount /mnt/cm").await;
    println!("unmounted in {:?}", started.elapsed());
    assert!(started.elapsed() < Duration::from_secs(5));
    guest
        .root("mount -t virtiofs cm /mnt/cm; cat /mnt/cm/work/late.txt >/dev/null; umount /mnt/cm")
        .await;

    let powered_off = Instant::now();
    guest.root("systemctl --no-block poweroff").await;
    let stopped = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            match vm.events.recv().await {
                Some(VmEvent::GuestStopped) | None => return,
                Some(_) => {}
            }
        }
    })
    .await;
    println!("powered off in {:?}", powered_off.elapsed());
    assert!(stopped.is_ok(), "Linux did not power off");
    vm.control.force_stop().await.unwrap();
}
