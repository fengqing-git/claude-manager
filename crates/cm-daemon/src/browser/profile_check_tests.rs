use std::collections::HashMap;
use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use super::super::profile_check_report::{Tokens, location, log, sid_kind};
use super::*;

const USER: &str = "S-1-5-21-1111111111-2222222222-3333333333-1001";
const DAEMON: &str = "S-1-5-21-1111111111-2222222222-3333333333-500";
const OTHER: &str = "S-1-5-21-1111111111-2222222222-3333333333-1002";
const EVERYONE: &str = "S-1-1-0";

#[derive(Clone)]
struct Node {
    attributes: u32,
    links: u32,
    owner: Option<String>,
    dacl: Option<Vec<(u8, u8, u32, String)>>,
    list_error: Option<u32>,
}

impl Node {
    fn private(attributes: u32) -> Self {
        Self {
            attributes,
            links: 1,
            owner: Some(USER.into()),
            dacl: Some(vec![(0, 0, 0x1f_01ff, USER.into())]),
            list_error: None,
        }
    }
}

/// A folder tree, listed in name order as NTFS lists it.
struct Fake {
    root: PathBuf,
    nodes: HashMap<PathBuf, Node>,
    linked_ancestor: Option<PathBuf>,
    /// One folder holding this many plain files, made up as they are asked for.
    bulk: Option<(PathBuf, usize)>,
}

fn root() -> PathBuf {
    #[cfg(windows)]
    let root = r"C:\Users\someone\AppData\Local\dev.zoe.claude-manager\bc\abcd\0000\browser";
    #[cfg(not(windows))]
    let root = "/Users/someone/AppData/Local/dev.zoe.claude-manager/bc/abcd/0000/browser";
    PathBuf::from(root)
}

impl Fake {
    fn new() -> Self {
        let root = root();
        let mut nodes = HashMap::new();
        nodes.insert(root.clone(), Node::private(DIRECTORY));
        Self {
            root,
            nodes,
            linked_ancestor: None,
            bulk: None,
        }
    }

    fn path(&self, relative: &str) -> PathBuf {
        let mut path = self.root.clone();
        path.extend(relative.split('/'));
        path
    }

    fn add(&mut self, relative: &str, node: Node) -> &mut Node {
        let path = self.path(relative);
        let mut parent = path.parent().unwrap().to_owned();
        while parent != self.root && !self.nodes.contains_key(&parent) {
            self.nodes.insert(parent.clone(), Node::private(DIRECTORY));
            parent = parent.parent().unwrap().to_owned();
        }
        self.nodes.entry(path).or_insert(node)
    }

    fn file(&mut self, relative: &str) -> &mut Node {
        self.add(relative, Node::private(0x20))
    }

    fn dir(&mut self, relative: &str) -> &mut Node {
        self.add(relative, Node::private(DIRECTORY))
    }

    fn bulk_file(&self, path: &Path) -> bool {
        self.bulk
            .as_ref()
            .is_some_and(|(folder, _)| path.parent() == Some(folder.as_path()))
    }

    fn check(&self) -> Report {
        let capabilities = [("lpacChromeInstallFiles", "S-1-15-3-1024-7".to_owned())];
        check(
            self,
            &self.root,
            &Accounts {
                user: USER,
                daemon: Some(DAEMON),
                capabilities: &capabilities,
            },
        )
    }

    fn finding(&self) -> Option<Finding> {
        self.check().finding
    }
}

impl Volume for Fake {
    fn attributes(&self, path: &Path) -> Result<u32, u32> {
        if let Some(node) = self.nodes.get(path) {
            return Ok(node.attributes);
        }
        if self.bulk_file(path) {
            return Ok(0x20);
        }
        if self.root.starts_with(path) {
            let linked = self.linked_ancestor.as_deref() == Some(path);
            return Ok(DIRECTORY | if linked { REPARSE_POINT } else { 0 });
        }
        Err(2)
    }

    fn open(&self, path: &Path) -> Result<Opened, u32> {
        let node = match self.nodes.get(path) {
            Some(node) => node.clone(),
            None if self.bulk_file(path) => Node::private(0x20),
            None => return Err(2),
        };
        Ok(Opened {
            attributes: node.attributes,
            links: node.links,
            security: Ok(Security {
                owner: node.owner,
                dacl: node.dacl.map(|entries| {
                    entries
                        .into_iter()
                        .map(|(kind, flags, mask, sid)| Ace {
                            kind,
                            flags,
                            mask,
                            sid,
                        })
                        .collect()
                }),
            }),
        })
    }

    fn list(&self, directory: &Path) -> Listing {
        let mut entries: Vec<_> = self
            .nodes
            .iter()
            .filter(|(path, _)| path.parent() == Some(directory))
            .map(|(path, node)| (path.file_name().unwrap().to_owned(), node.attributes))
            .collect();
        if let Some((folder, count)) = &self.bulk
            && folder == directory
        {
            entries.extend((0..*count).map(|index| (format!("f{index:06}").into(), 0x20)));
        }
        entries.sort();
        Listing {
            entries,
            error: self.nodes.get(directory).and_then(|node| node.list_error),
        }
    }
}

fn rule(finding: Option<Finding>) -> Rule {
    finding.expect("a rule must fail").rule
}

#[test]
fn a_private_copy_passes_and_the_singleton_lock_is_skipped() {
    let mut fake = Fake::new();
    fake.file("Local State");
    fake.file("Default/Network/Cookies");
    fake.file("lockfile").owner = Some(OTHER.into());
    fake.file("Default/Preferences").owner = Some(ADMINISTRATORS.into());
    fake.file("Default/Bookmarks").owner = Some(SYSTEM.into());
    let report = fake.check();
    assert_eq!(report.finding, None);
    assert_eq!(report.files, 4);
    assert_eq!(report.root_owner.as_deref(), Some(USER));

    fake.file("Default/lockfile").owner = Some(OTHER.into());
    assert_eq!(
        fake.finding(),
        Some(Finding {
            rule: Rule::Owner {
                sid_kind: "other".into()
            },
            at: "Default/lockfile".into(),
        })
    );
}

#[test]
fn an_owner_must_be_the_core_user_system_or_administrators() {
    let mut fake = Fake::new();
    fake.file("Default/Preferences").owner = Some(DAEMON.into());
    assert_eq!(
        rule(fake.finding()),
        Rule::Owner {
            sid_kind: "daemon_user".into()
        }
    );
    let mut fake = Fake::new();
    fake.file("Default/Preferences").owner = None;
    assert_eq!(rule(fake.finding()), Rule::MissingSecurity);
    let mut fake = Fake::new();
    fake.dir("Default").dacl = None;
    assert_eq!(rule(fake.finding()), Rule::MissingSecurity);
}

#[test]
fn only_the_core_user_system_administrators_and_the_network_sandbox_may_write() {
    let accepted = [
        (0, 0, 0x0013_01bf, NETWORK_SANDBOX.to_owned()),
        (0, 0, 0x1f_01ff, SYSTEM.to_owned()),
        (0, 0, 0x1000_0000, ADMINISTRATORS.to_owned()),
        (0, 0, 0x0012_0089, EVERYONE.to_owned()),
        (1, 0, 0x1f_01ff, OTHER.to_owned()),
        (0, 0x0b, 0x1000_0000, OTHER.to_owned()),
    ];
    let mut fake = Fake::new();
    fake.file("Default/Network/Cookies")
        .dacl
        .as_mut()
        .unwrap()
        .extend(accepted);
    assert_eq!(fake.finding(), None);

    for (sid, expected) in [
        (EVERYONE, "well_known:everyone"),
        ("S-1-15-3-1024-7", "capability:lpacChromeInstallFiles"),
        ("S-1-15-3-1024-8", "capability"),
        ("S-1-15-2-1", "well_known:all_application_packages"),
        ("S-1-15-2-99-1", "app_container"),
        (OTHER, "other"),
    ] {
        let mut fake = Fake::new();
        fake.file("Default/Network/Cookies")
            .dacl
            .as_mut()
            .unwrap()
            .push((0, 0, 0x4000_0000, sid.into()));
        assert_eq!(
            fake.finding(),
            Some(Finding {
                rule: Rule::ForeignWriteAce {
                    sid_kind: expected.into(),
                    mask: 0x4000_0000,
                },
                at: "Default/Network".into(),
            }),
            "{sid}"
        );
    }
}

#[test]
fn only_allowing_and_denying_entries_are_understood() {
    let mut fake = Fake::new();
    fake.dir("Default")
        .dacl
        .as_mut()
        .unwrap()
        .push((9, 0, 0x1f_01ff, String::new()));
    assert_eq!(rule(fake.finding()), Rule::AceType { ace_type: 9 });
    let mut fake = Fake::new();
    fake.dir("Default")
        .dacl
        .as_mut()
        .unwrap()
        .push((9, 0x08, 0x1f_01ff, String::new()));
    assert_eq!(fake.finding(), None);
}

#[test]
fn a_hard_linked_file_or_a_link_inside_fails() {
    let mut fake = Fake::new();
    fake.file("Default/History").links = 2;
    assert_eq!(rule(fake.finding()), Rule::HardLink { links: 2 });
    let mut fake = Fake::new();
    fake.dir("Default/Extensions").attributes |= REPARSE_POINT;
    fake.file("Default/Extensions/inner");
    assert_eq!(
        fake.finding(),
        Some(Finding {
            rule: Rule::ReparseEntry,
            at: "Default/Extensions".into()
        })
    );
}

#[test]
fn a_link_above_the_copy_is_counted_up_from_it() {
    let mut fake = Fake::new();
    fake.file("Local State");
    fake.linked_ancestor = Some(fake.root.parent().unwrap().parent().unwrap().to_owned());
    assert_eq!(
        fake.finding(),
        Some(Finding {
            rule: Rule::ReparseParent { depth: 2 },
            at: ".".into()
        })
    );
}

#[test]
fn paths_too_long_for_the_core_fail_as_files_and_as_listings() {
    let used = fake_length(&Fake::new().root) + "/Default/".len();
    let mut fake = Fake::new();
    fake.file(&format!("Default/{}", "d".repeat(259 - used)));
    assert_eq!(fake.finding(), None);
    let mut fake = Fake::new();
    fake.file(&format!("Default/{}", "d".repeat(260 - used)));
    assert_eq!(
        fake.finding(),
        Some(Finding {
            rule: Rule::LongPath { length: 260 },
            at: "Default/<name>".into()
        })
    );
    // A folder the core can name but not list: `folder\*` is two longer.
    let mut fake = Fake::new();
    fake.dir(&format!("Default/{}", "d".repeat(258 - used)));
    fake.file("Local State");
    assert_eq!(rule(fake.finding()), Rule::LongPath { length: 260 });
}

fn fake_length(path: &Path) -> usize {
    path.as_os_str().to_string_lossy().encode_utf16().count()
}

#[test]
fn a_listing_error_counts_only_once_every_entry_passed() {
    let mut fake = Fake::new();
    fake.dir("Default").list_error = Some(5);
    fake.file("Default/Preferences");
    assert_eq!(
        fake.finding(),
        Some(Finding {
            rule: Rule::Enumeration { os_error: 5 },
            at: "Default".into()
        })
    );
    fake.file("Local State").links = 3;
    assert_eq!(rule(fake.finding()), Rule::HardLink { links: 3 });
}

#[test]
fn the_core_stops_after_one_hundred_thousand_files() {
    let mut fake = Fake::new();
    fake.dir("Default/Service Worker");
    fake.bulk = Some((fake.path("Default/Service Worker"), 100_000));
    let report = fake.check();
    assert_eq!(report.finding, None);
    assert_eq!(report.files, 100_000);
    fake.file("Local State");
    assert_eq!(rule(fake.finding()), Rule::TooManyFiles { count: 100_001 });
}

#[test]
fn only_drive_paths_are_the_core_s_spelling() {
    assert!(is_drive_path(r"C:\Users\someone\browser"));
    for path in [
        r"\\?\C:\Users\someone\browser",
        r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\browser",
        r"\\server\share\browser",
        "browser",
    ] {
        assert!(!is_drive_path(path), "{path}");
    }
}

#[test]
fn places_keep_chromium_folder_names_and_hide_sites_people_and_accounts() {
    for (relative, expected) in [
        ("", "."),
        ("Local State", "Local State"),
        ("Default/Network/Cookies", "Default/Network"),
        (
            "Default/IndexedDB/https_claude.ai_0.indexeddb.leveldb/000003.log",
            "Default/IndexedDB",
        ),
        (
            "Default/https_claude.ai_0.indexeddb.leveldb",
            "Default/<site>",
        ),
        ("%SystemDrive%/ProgramData", "<site>/ProgramData"),
        ("Default/someone@example.com", "Default/<site>"),
        ("Default/山田", "Default/<name>"),
        ("Profile 2/Extensions", "Profile 2/Extensions"),
        ("Default/a+b", "Default/<name>"),
    ] {
        let mut path = PathBuf::new();
        if !relative.is_empty() {
            path.extend(relative.split('/'));
        }
        assert_eq!(location(&path), expected, "{relative}");
    }
}

#[test]
fn sid_kinds_never_spell_an_account() {
    let capabilities = [("lpacChromeInstallFiles", "S-1-15-3-1024-7".to_owned())];
    let accounts = Accounts {
        user: USER,
        daemon: Some(DAEMON),
        capabilities: &capabilities,
    };
    for (sid, expected) in [
        (USER, "user"),
        (DAEMON, "daemon_user"),
        (OTHER, "other"),
        ("S-1-5-21-1-2-3-500", "other"),
        ("S-1-12-1-1-2-3-4", "other"),
        ("S-1-5-32-545", "well_known:users"),
        (
            "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464",
            "well_known:trusted_installer",
        ),
        ("S-1-5-80-1-2-3-4-5", "service"),
        ("S-1-5-5-0-123456", "logon_session"),
        (NETWORK_SANDBOX, "capability:lpacChromeNetworkSandbox"),
        ("S-1-15-3-1024-7", "capability:lpacChromeInstallFiles"),
        ("S-1-16-12288", "integrity_label"),
    ] {
        assert_eq!(sid_kind(sid, &accounts), expected, "{sid}");
    }
}

#[derive(Clone)]
struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn logged(report: &Report, tokens: &Tokens<'_>) -> String {
    let buffer = Buffer(Arc::default());
    let writer = buffer.clone();
    let subscriber = tracing_subscriber::fmt()
        .without_time()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::with_default(subscriber, || log(report, tokens));
    String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap()
}

#[test]
fn one_warning_names_the_rule_and_nothing_private() {
    let mut fake = Fake::new();
    fake.file("Default/IndexedDB/https_someone.example_0.indexeddb.leveldb/LOG")
        .dacl
        .as_mut()
        .unwrap()
        .push((0, 0x10, 0x0013_01bf, OTHER.into()));
    let tokens = Tokens {
        core_user: Some(USER),
        daemon_user: Some(DAEMON),
        elevation: "full",
        elevated: "yes",
    };
    let output = logged(&fake.check(), &tokens);
    assert_eq!(output.lines().count(), 1, "{output}");
    for expected in [
        "cm_browser_profile_diagnostic",
        "rule=foreign_write_ace",
        "sid_kind=other",
        "mask=0x1301bf",
        "at=Default/IndexedDB",
        "core_user=same",
        "daemon_user=different",
        "elevation=full",
        "elevated=yes",
    ] {
        assert!(output.contains(expected), "{expected} in {output}");
    }
    for private in ["S-1-5-21", "someone", "example", "Users", "AppData"] {
        assert!(!output.contains(private), "{private} in {output}");
    }

    let mut fake = Fake::new();
    fake.file("Local State");
    let tokens = Tokens {
        core_user: None,
        daemon_user: Some(USER),
        elevation: "default",
        elevated: "no",
    };
    let output = logged(&fake.check(), &tokens);
    assert!(output.contains("rule=none") && output.contains("files=1"));
    assert!(output.contains("core_user=unknown") && output.contains("daemon_user=same"));
}
