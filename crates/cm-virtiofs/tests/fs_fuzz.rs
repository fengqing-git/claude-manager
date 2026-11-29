//! Random requests must never panic, must never touch anything outside the share, and must never
//! return anything from outside it. The seeds are fixed, so a failure can be replayed.
#![cfg(target_os = "macos")]

#[path = "fs_support/mod.rs"]
mod support;

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::symlink;

use support::{Fs, ROOT, TempFolder, in_header, op};

const SECRET: &[u8] = b"OUTSIDE-SECRET-7f3a";
const NAMES: [&str; 10] = [
    "a",
    "b",
    "c",
    "file",
    "dir",
    "link",
    "..",
    ".",
    "x/y",
    "../outside",
];
const LINK_TARGETS: [&str; 3] = ["a", "../outside/secret", "/etc/passwd"];
const OPCODES: [u32; 35] = [
    op::LOOKUP,
    op::FORGET,
    op::GETATTR,
    op::SETATTR,
    op::READLINK,
    op::SYMLINK,
    op::MKNOD,
    op::MKDIR,
    op::UNLINK,
    op::RMDIR,
    op::RENAME,
    op::LINK,
    op::OPEN,
    op::READ,
    op::WRITE,
    op::STATFS,
    op::RELEASE,
    op::FSYNC,
    op::SETXATTR,
    op::GETXATTR,
    op::LISTXATTR,
    op::REMOVEXATTR,
    op::FLUSH,
    op::OPENDIR,
    op::READDIR,
    op::RELEASEDIR,
    op::FSYNCDIR,
    op::ACCESS,
    op::CREATE,
    op::INTERRUPT,
    op::BATCH_FORGET,
    op::FALLOCATE,
    op::READDIRPLUS,
    op::RENAME2,
    op::LSEEK,
];

/// xorshift64*.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit as u64) as usize
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())]
    }

    fn bytes(&mut self, count: usize) -> Vec<u8> {
        (0..count).map(|_| self.next() as u8).collect()
    }

    /// Mostly small: handle numbers and offsets that may actually mean something.
    fn number(&mut self) -> u64 {
        match self.below(8) {
            0 => self.next(),
            1 => u64::MAX,
            _ => self.below(32) as u64,
        }
    }
}

/// Builds little-endian arguments field by field.
#[derive(Default)]
struct Args(Vec<u8>);

impl Args {
    fn u32(mut self, value: u32) -> Self {
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    fn u64(mut self, value: u64) -> Self {
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    fn zeros(mut self, count: usize) -> Self {
        self.0.resize(self.0.len() + count, 0);
        self
    }

    fn bytes(mut self, bytes: &[u8]) -> Self {
        self.0.extend_from_slice(bytes);
        self
    }
}

struct Setup {
    fs: Fs,
    base: TempFolder,
    root: u64,
    nodes: Vec<u64>,
    /// Node and handle pairs. Handle numbers keep growing, so guesses would stop finding real ones.
    handles: Vec<(u64, u64)>,
}

impl Setup {
    /// `base/share` is shared. `base/outside` is right next to it, where `..` would lead.
    fn new() -> Self {
        let base = TempFolder::new();
        fs::create_dir(base.join("share")).expect("mkdir");
        fs::create_dir(base.join("outside")).expect("mkdir");
        fs::write(base.join("outside/secret"), SECRET).expect("write");
        fs::write(base.join("share/file"), b"file content").expect("write");
        fs::create_dir(base.join("share/dir")).expect("mkdir");
        symlink(base.join("outside/secret"), base.join("share/link")).expect("symlink");
        let fs = Fs::new();
        fs.share(&[("s", &base.join("share"), false)]);
        let mut setup = Self {
            fs,
            base,
            root: 0,
            nodes: Vec::new(),
            handles: Vec::new(),
        };
        setup.reconnect();
        setup
    }

    /// A new session, with fresh nodes to aim at. The folder may have changed a lot by now.
    fn reconnect(&mut self) {
        self.fs.init().expect("INIT");
        self.root = self.fs.lookup(ROOT, "s").expect("LOOKUP").node;
        self.nodes = vec![ROOT, self.root, 0, u64::MAX];
        self.handles.clear();
        for name in ["file", "dir", "link", "a", "b", "c"] {
            if let Ok(entry) = self.fs.lookup(self.root, name) {
                self.nodes.push(entry.node);
            }
        }
    }

    fn assert_nothing_escaped(&self) {
        assert_eq!(
            fs::read(self.base.join("outside/secret")).expect("outside"),
            SECRET
        );
        assert_eq!(
            fs::read_dir(self.base.join("outside"))
                .expect("outside")
                .count(),
            1
        );
        assert_eq!(fs::read_dir(&self.base.path).expect("base").count(), 2);
    }

    /// Remembers the nodes and handles a successful reply hands out.
    fn note_reply(&mut self, opcode: u32, node: u64, body: &[u8]) {
        let u64_at = |at: usize| {
            body.get(at..at + 8)
                .map(|bytes| u64::from_le_bytes(bytes.try_into().expect("eight bytes")))
        };
        match opcode {
            op::OPEN | op::OPENDIR => self.handles.extend(u64_at(0).map(|fh| (node, fh))),
            op::CREATE => {
                self.nodes.extend(u64_at(0));
                self.handles.extend(u64_at(0).zip(u64_at(128)));
            }
            op::LOOKUP | op::MKDIR | op::MKNOD | op::SYMLINK | op::LINK => {
                self.nodes.extend(u64_at(0));
            }
            _ => {}
        }
    }

    /// A node and a handle to aim a request at, usually one that belongs together.
    fn target(&self, random: &mut Random) -> (u64, u64) {
        if self.handles.is_empty() || random.below(4) == 0 {
            (random.pick(&self.nodes), random.number())
        } else {
            random.pick(&self.handles)
        }
    }

    fn name(&self, random: &mut Random) -> Vec<u8> {
        let mut name = match random.below(20) {
            0 => "n".repeat(1025),
            _ => random.pick(&NAMES).to_owned(),
        }
        .into_bytes();
        name.push(0);
        name
    }

    /// Arguments in the right shape for the opcode, with values that are often valid.
    fn arguments(&self, opcode: u32, fh: u64, random: &mut Random) -> Vec<u8> {
        let args = Args::default();
        let args = match opcode {
            op::LOOKUP | op::UNLINK | op::RMDIR => args.bytes(&self.name(random)),
            op::REMOVEXATTR => args.bytes(b"user.x\0"),
            op::MKDIR => args
                .u32(0o755)
                .u32(random.number() as u32)
                .bytes(&self.name(random)),
            op::MKNOD => args
                .u32(random.pick(&[0u32, 0o100000, 0o10000, 0o20000, 0o140000]) | 0o644)
                .zeros(12)
                .bytes(&self.name(random)),
            op::CREATE => args
                .u32(random.pick(&[0u32, 1, 2, 0o102, 0o302, 0o1002]))
                .u32(0o644)
                .zeros(8)
                .bytes(&self.name(random)),
            op::SYMLINK => args
                .bytes(&self.name(random))
                .bytes(random.pick(&LINK_TARGETS).as_bytes())
                .zeros(1),
            op::RENAME => args
                .u64(random.pick(&self.nodes))
                .bytes(&self.name(random))
                .bytes(&self.name(random)),
            op::RENAME2 => args
                .u64(random.pick(&self.nodes))
                .u32(random.below(4) as u32)
                .zeros(4)
                .bytes(&self.name(random))
                .bytes(&self.name(random)),
            op::LINK => args.u64(random.pick(&self.nodes)).bytes(&self.name(random)),
            op::OPEN => args
                .u32(random.pick(&[0u32, 1, 2, 3, 0o1001, 0o2001]))
                .zeros(4),
            op::OPENDIR => args.zeros(8),
            op::READ | op::READDIR | op::READDIRPLUS => {
                args.u64(fh).u64(random.number()).u32(4096).zeros(20)
            }
            op::WRITE => {
                let size = random.below(64);
                let data = random.bytes(size);
                args.u64(fh)
                    .u64(random.number())
                    .u32(data.len() as u32)
                    .zeros(20)
                    .bytes(&data)
            }
            op::RELEASE | op::RELEASEDIR | op::FLUSH => args.u64(fh).zeros(16),
            op::FSYNC | op::FSYNCDIR => args.u64(fh).zeros(8),
            op::GETATTR => args.u32(random.below(2) as u32).zeros(4).u64(fh),
            op::SETATTR => args
                .u32(random.below(512) as u32)
                .zeros(4)
                .u64(fh)
                .u64(random.below(4096) as u64)
                .zeros(8)
                .u64(random.number())
                .u64(random.number())
                .zeros(20)
                .u32(0o644)
                .zeros(16),
            op::SETXATTR => args
                .u32(3)
                .u32(random.below(4) as u32)
                .bytes(b"user.x\0abc"),
            op::GETXATTR => args
                .u32(random.below(16) as u32)
                .zeros(4)
                .bytes(b"user.x\0"),
            op::LISTXATTR | op::ACCESS => args.u32(random.below(16) as u32).zeros(4),
            op::FALLOCATE => args
                .u64(fh)
                .u64(random.below(4096) as u64)
                .u64(random.below(4096) as u64)
                .u32(random.below(2) as u32)
                .zeros(4),
            op::LSEEK => args
                .u64(fh)
                .u64(random.below(4096) as u64)
                .u32(random.below(6) as u32)
                .zeros(4),
            _ => args,
        };
        args.0
    }
}

fn is_error_free(reply: &[u8]) -> bool {
    reply.len() >= 16 && reply[4..8] == [0; 4]
}

#[test]
fn plausible_requests_do_not_panic_or_escape() {
    let mut setup = Setup::new();
    let mut random = Random(0x5EED_0001);
    let mut succeeded: BTreeMap<u32, u32> = BTreeMap::new();
    for round in 0..200_000 {
        if round % 5_000 == 4_999 {
            setup.fs.call(op::DESTROY, 0, &[]).expect("DESTROY");
            setup.reconnect();
        }
        let opcode = random.pick(&OPCODES);
        let (node, fh) = setup.target(&mut random);
        let mut args = setup.arguments(opcode, fh, &mut random);
        if random.below(16) == 0 {
            let keep = random.below(args.len() + 1);
            args.truncate(keep);
        }
        let mut bytes = in_header(opcode, random.next(), node, 40 + args.len() as u32);
        bytes.extend_from_slice(&args);
        let capacity = random.pick(&[4096, 4096, 4096, 16, 0, 1 << 20]);
        let (_, reply) = setup.fs.raw(bytes, capacity);
        assert!(
            !reply
                .bytes()
                .windows(SECRET.len())
                .any(|window| window == SECRET),
            "opcode {opcode} returned what is outside the share"
        );
        if is_error_free(reply.bytes()) {
            *succeeded.entry(opcode).or_default() += 1;
            setup.note_reply(opcode, node, &reply.bytes()[16..]);
        }
    }
    setup.assert_nothing_escaped();

    // A fuzz that never gets past validation proves nothing.
    println!("successes by opcode: {succeeded:?}");
    for opcode in OPCODES {
        if !matches!(opcode, op::FORGET | op::BATCH_FORGET | op::INTERRUPT) {
            assert!(
                succeeded.contains_key(&opcode),
                "no success for {opcode}: {succeeded:?}"
            );
        }
    }
}

#[test]
fn pure_noise_does_not_panic() {
    let mut setup = Setup::new();
    let mut random = Random(0x5EED_0002);
    for _ in 0..100_000 {
        let size = random.pick(&[0, 1, 7, 8, 16, 24, 39, 40, 41, 88, 128, 4096]);
        let bytes = random.bytes(size);
        setup.fs.raw(bytes, 4096);
    }
    setup.reconnect();
    setup.assert_nothing_escaped();
}

#[test]
fn noise_after_a_valid_header_does_not_panic_any_opcode() {
    let mut setup = Setup::new();
    let mut random = Random(0x5EED_0003);
    let mut opcodes = OPCODES.to_vec();
    opcodes.extend([op::INIT, op::DESTROY, 7, 999]);
    for &opcode in &opcodes {
        for node_index in 0..setup.nodes.len() {
            for size in [0, 1, 4, 8, 15, 16, 24, 40, 64, 87, 88, 300] {
                let node = setup.nodes.get(node_index).copied().unwrap_or(ROOT);
                let args = random.bytes(size);
                let mut bytes = in_header(opcode, 1, node, 40 + size as u32);
                bytes.extend_from_slice(&args);
                setup.fs.raw(bytes, 4096);
                if opcode == op::INIT || opcode == op::DESTROY {
                    setup.reconnect();
                }
            }
        }
    }
    setup.assert_nothing_escaped();
}
