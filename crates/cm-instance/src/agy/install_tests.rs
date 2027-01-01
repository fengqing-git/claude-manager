//! The installer as Linux runs it, against a download server on this computer. How the pieces
//! come in is Codex's (`codex::install_tests`); here it is what differs for agy.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::process::Command;
use std::sync::LazyLock;

use sha2::{Digest as _, Sha512};

use super::install::{Package, Source, install_script};
use super::test_linux::Linux;
use crate::codex::install_tests::guest::{Run, Running, names_in, wait_until};
use crate::codex::install_tests::package::{noise, place, program};
use crate::codex::install_tests::server::{Manners, Server};

const VERSION: &str = "1.6.6";
const OLD: &str = "1.6.2";
const MACHINE: &str = "aarch64";
const PATH: &str = "linux-arm/cli_linux_arm64.tar.gz";
/// More than is in it, as the real one is told of too.
const UNPACKED_BYTES: u64 = 20_000_000;
/// How much is asked for at once.
const PIECE: usize = 4_000_000;
const NOTHING: [&str; 0] = [];

/// Says who it is, as long as nothing of the person's is in its environment and nothing of the
/// installer's is missing there.
const ANSWERS: &str = r#"[ "$1" = acp ] && [ -d "$HOME" ] && [ -z "$(ls -A "$HOME")" ] || exit 9
[ "$AGY_CLI_DISABLE_AUTO_UPDATE$AGY_CLI_FORCE_FILE_TOKEN_STORAGE" = truetrue ] || exit 9
[ -z "${GEMINI_API_KEY:-}" ] || exit 9
read -r asked
case $asked in *'"method":"initialize"'*) ;; *) exit 9 ;; esac
echo '{"jsonrpc":"2.0","result":{"protocolVersion":1,"agentInfo":{"name":"Antigravity ACP Server","version":"1.6.6"}},"id":1}'
exit 0
"#;
const FAILS: &str = "echo 'no such library' >&2\nexit 1\n";

static GOOD: LazyLock<Packed> = LazyLock::new(|| Packed::new("antigravity", ANSWERS));
static BROKEN: LazyLock<Packed> = LazyLock::new(|| Packed::new("antigravity", FAILS));
static STRANGE: LazyLock<Packed> = LazyLock::new(|| Packed::new("something", ANSWERS));

/// The official package in miniature: one program, with enough noise after it for three pieces.
struct Packed {
    bytes: Vec<u8>,
    sha512: String,
}

impl Packed {
    fn new(name: &str, body: &str) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let mut content = program(body);
        content.extend(noise(9_500_000));
        place(&folder.path().join(name), &content);
        let packed = folder.path().join("package.tar.gz");
        let mut tar = Command::new("tar");
        tar.arg("-czf")
            .arg(&packed)
            .arg("-C")
            .arg(folder.path())
            .arg(name)
            // A Mac would put in files of its own about these.
            .env("COPYFILE_DISABLE", "1");
        assert!(
            cm_platform::std_child_output(&mut tar)
                .unwrap()
                .status
                .success()
        );
        let bytes = fs::read(&packed).unwrap();
        let digest = Sha512::digest(&bytes);
        Self {
            sha512: digest.iter().map(|byte| format!("{byte:02x}")).collect(),
            bytes,
        }
    }
}

struct Guest {
    linux: Linux,
    server: Server,
    package: &'static Packed,
}

impl Guest {
    fn new() -> Self {
        Self::with(&GOOD)
    }

    fn with(package: &'static Packed) -> Self {
        let linux = Linux::new();
        linux.stand_in("uname", &format!("echo {MACHINE}\n"));
        fs::create_dir_all(linux.path("/usr/local")).unwrap();
        Self {
            server: Server::start(PATH.to_owned(), &package.bytes),
            linux,
            package,
        }
    }

    /// Something in `/usr/local/lib/cm/agy`.
    fn agy(&self, name: &str) -> PathBuf {
        self.linux.path("/usr/local/lib/cm/agy").join(name)
    }

    fn received(&self, name: &str) -> PathBuf {
        let folder = self.agy(".download").join(&self.package.sha512[..12]);
        folder.join(name)
    }

    fn files(&self) -> Vec<String> {
        names_in(&self.agy(""))
    }

    /// Without what was received only.
    fn unpacked(&self) -> Vec<String> {
        let mut names = self.files();
        names.retain(|name| !name.starts_with(".download/"));
        names
    }

    fn current(&self) -> Option<String> {
        let target = fs::read_link(self.agy("current")).ok()?;
        Some(target.into_os_string().into_string().unwrap())
    }

    fn start(&self) -> Running {
        let (nothing, root) = ("0".repeat(128), self.linux.root());
        let packages = [
            // The server does not have it either.
            Package {
                machine: "x86_64",
                path: "linux-x64/cli_linux_x64.tar.gz",
                bytes: 1,
                sha512: &nothing,
            },
            Package {
                machine: MACHINE,
                path: PATH,
                bytes: self.package.bytes.len() as u64,
                sha512: &self.package.sha512,
            },
        ];
        let script = install_script(&Source {
            root: &root,
            uid: self.linux.user().uid,
            version: VERSION,
            downloads: &self.server.downloads(),
            protocols: "=http",
            unpacked_bytes: UNPACKED_BYTES,
            packages: &packages,
        });
        Running::start(self.linux.folder(), &script)
    }

    fn install(&self) -> Run {
        let run = self.start().finish();
        // The folder it was tried in goes in any case.
        assert_eq!(names_in(&self.linux.folder().join("tmp")), NOTHING);
        assert_eq!(
            fs::read_dir(self.linux.folder().join("tmp"))
                .unwrap()
                .count(),
            0
        );
        run
    }

    /// The release is in place whole and in use, with only `others` beside it, and nothing is left
    /// of the work.
    #[track_caller]
    fn assert_installed(&self, others: &[&str]) {
        let mut expected = vec![VERSION.to_owned(), "current".to_owned()];
        expected.extend(others.iter().map(|&other| other.to_owned()));
        expected.sort_unstable();
        let mut found: Vec<_> = fs::read_dir(self.agy(""))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        found.sort_unstable();
        assert_eq!(found, expected);
        assert_eq!(self.current().as_deref(), Some(VERSION));
        assert_eq!(names_in(&self.agy(VERSION)), ["agy"]);
    }

    /// The parts of the package that were asked for since the server had `earlier` requests.
    fn asked_since(&self, earlier: usize) -> Vec<std::ops::Range<usize>> {
        let requests = self.server.requests().split_off(earlier);
        let mut ranges: Vec<_> = requests
            .into_iter()
            .map(|request| request.range)
            .filter(|range| !range.is_empty())
            .collect();
        ranges.sort_by_key(|range| range.start);
        ranges
    }
}

#[test]
fn the_package_comes_in_pieces_answers_and_is_in_use() {
    let guest = Guest::new();
    let run = guest.install();
    assert_eq!(run.code, Some(0), "{run:?}");
    guest.assert_installed(&[]);
    let all = guest.package.bytes.len();
    assert_eq!(
        guest.asked_since(0),
        [0..PIECE, PIECE..2 * PIECE, 2 * PIECE..all]
    );
    let lines: Vec<_> = run.stdout.lines().collect();
    let last = lines.len() - 2;
    assert_eq!(lines[last..], ["unpacking", "installed 1.6.6"]);
    assert_eq!(lines[last - 1], format!("bytes {all} {all}"));

    // Once it is there, nothing is fetched again.
    let earlier = guest.server.requests().len();
    let run = guest.install();
    assert_eq!(run.stdout, "installed 1.6.6\n", "{run:?}");
    assert_eq!(guest.server.requests().len(), earlier);
}

#[test]
fn after_a_power_cut_only_what_is_missing_is_fetched() {
    let guest = Guest::new();
    guest.server.behaves(Manners {
        holds_from: Some(PIECE),
        ..Manners::default()
    });
    let size = |name: &str| fs::metadata(guest.received(name)).map_or(0, |file| file.len());
    let running = guest.start();
    let has_come = wait_until(|| {
        size("piece-0000") == PIECE as u64
            && size("piece-0001.part") > 0
            && size("piece-0002.part") > 0
    });
    assert!(has_come, "{:?}", guest.files());
    running.cut_off();
    assert_eq!(guest.unpacked(), NOTHING);
    let halves = ["piece-0001.part", "piece-0002.part"].map(|name| size(name) as usize);
    // What a cut later on leaves behind.
    place(&guest.agy(".unpack/agy"), b"half of it");

    guest.server.behaves(Manners::default());
    let earlier = guest.server.requests().len();
    let run = guest.install();
    assert_eq!(run.code, Some(0), "{run:?}");
    guest.assert_installed(&[]);
    let all = guest.package.bytes.len();
    assert_eq!(
        guest.asked_since(earlier),
        [PIECE + halves[0]..2 * PIECE, 2 * PIECE + halves[1]..all]
    );
}

#[test]
fn a_package_that_is_not_the_expected_one_is_deleted_and_never_unpacked() {
    let guest = Guest::new();
    guest.linux.has(OLD);
    guest.server.behaves(Manners {
        is_damaged: true,
        ..Manners::default()
    });
    let before = guest.files();
    let run = guest.install();
    assert!(run.is_worth_another(), "{run:?}");
    assert!(run.reason().contains("SHA-512"), "{run:?}");
    assert!(!run.stdout.contains("unpacking"), "{run:?}");
    assert_eq!(guest.files(), before);
    assert_eq!(guest.current().as_deref(), Some(OLD));

    guest.server.behaves(Manners::default());
    assert_eq!(guest.install().code, Some(0));
    guest.assert_installed(&[OLD]);
}

#[test]
fn a_release_that_does_not_run_here_leaves_the_one_before_it_in_use() {
    let guest = Guest::with(&BROKEN);
    guest.linux.has(OLD);
    for _ in 0..2 {
        let run = guest.install();
        assert!(run.is_worth_another(), "{run:?}");
        assert_eq!(run.reason(), "agy 1.6.6 does not run here: no such library");
        assert_eq!(guest.current().as_deref(), Some(OLD));
    }
    // It waits there: each piece was asked for once.
    assert_eq!(guest.asked_since(0).len(), 3);
    assert!(guest.agy(OLD).join("agy").is_file());

    // Whatever kept it from running is gone.
    place(&guest.agy(VERSION).join("agy"), &program(ANSWERS));
    let run = guest.install();
    assert_eq!(run.code, Some(0), "{run:?}");
    guest.assert_installed(&[OLD]);
    assert_eq!(guest.asked_since(0).len(), 3);
}

#[test]
fn another_release_than_the_expected_one_is_not_taken_for_it() {
    let guest = Guest::new();
    let other = ANSWERS.replace("1.6.6", "1.6.7");
    place(&guest.agy(VERSION).join("agy"), &program(&other));
    let run = guest.install();
    assert!(run.reason().ends_with("it gave no answer"), "{run:?}");
    assert_eq!(guest.current(), None);
}

#[test]
fn without_room_for_all_of_it_nothing_is_fetched() {
    let guest = Guest::new();
    // Enough for the package and enough for what is in it, but not for both.
    let free = UNPACKED_BYTES / 1024 + 1;
    let body = format!("echo Filesystem\necho '/dev/vda1 99999999 1 {free} 1% /'\n");
    guest.linux.stand_in("df", &body);
    let run = guest.install();
    assert_eq!(run.code, Some(20), "{run:?}");
    let needed = (UNPACKED_BYTES + guest.package.bytes.len() as u64) / 1_000_000;
    let mut numbers = run.reason().split(' ').filter_map(|word| word.parse().ok());
    assert!(numbers.next() >= Some(needed), "{run:?}");
    assert!(guest.server.requests().is_empty());
    assert_eq!(guest.files(), NOTHING);
}

#[test]
fn a_package_without_the_program_is_refused() {
    let guest = Guest::with(&STRANGE);
    let run = guest.install();
    assert!(run.is_worth_another(), "{run:?}");
    assert!(run.reason().starts_with("cannot unpack "), "{run:?}");
    assert_eq!(guest.unpacked(), NOTHING);
}

#[test]
fn what_cannot_be_mended_by_another_attempt_says_so() {
    let guest = Guest::new();
    guest.linux.stand_in("uname", "echo riscv64\n");
    let run = guest.install();
    assert_eq!(run.code, Some(21), "{run:?}");
    assert!(run.reason().contains("riscv64"), "{run:?}");

    let guest = Guest::new();
    place(&guest.agy("notes"), b"theirs");
    let mounted = guest.agy("").canonicalize().unwrap();
    let place = mounted.to_str().unwrap();
    let place = place.replace('\\', r"\134").replace(' ', r"\040");
    guest.linux.write(
        "/proc/self/mountinfo",
        &format!("36 31 0:54 / {place} rw - virtiofs cm rw\n"),
    );
    let run = guest.install();
    assert_eq!(run.code, Some(22), "{run:?}");
    assert!(run.reason().contains("is mounted at /"), "{run:?}");
    assert_eq!(guest.files(), ["notes"]);
    assert!(guest.server.requests().is_empty());
}

#[test]
fn a_computer_that_went_off_before_the_change_goes_on_from_there() {
    let guest = Guest::new();
    assert_eq!(guest.install().code, Some(0));
    guest.linux.has(OLD);
    symlink("gone", guest.agy(".current")).unwrap();
    let earlier = guest.server.requests().len();
    let run = guest.install();
    assert_eq!(run.code, Some(0), "{run:?}");
    guest.assert_installed(&[OLD]);
    assert_eq!(guest.server.requests().len(), earlier);
}

#[test]
fn the_script_for_the_real_linux_is_valid_and_speaks_https_only() {
    let script = install_script(&Source::official(501));
    assert!(
        script.starts_with("# cm-agy: install\nroot=''\nuid='501'\n"),
        "{script:.60}"
    );
    assert!(script.contains("\nprotocols='=https'\n"));
    let mut command = Command::new("/bin/sh");
    command.args(["-n", "-c", &script]);
    let output = cm_platform::std_child_output(&mut command).unwrap();
    assert!(output.status.success(), "{output:?}");
}
