use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use super::*;
use crate::monitor_hooks::tests::python;

const HELPER: &str = include_str!("../helper.py");

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn guest() -> PathBuf {
    repository().join("apps/desktop/guest/claude-gui")
}

/// `PLUGIN_FILES` in `guestFiles.ts`: each name and the file it imports.
fn shipped_plugin_files() -> BTreeMap<String, PathBuf> {
    let folder = repository().join("apps/desktop/src/features/claudeChat");
    let source = std::fs::read_to_string(folder.join("guestFiles.ts")).unwrap();
    let mut imports = HashMap::new();
    for line in source.lines() {
        let Some((name, path)) = line
            .strip_prefix("import ")
            .and_then(|rest| rest.split_once(" from '"))
        else {
            continue;
        };
        if let Some(path) = path.strip_suffix("?raw';") {
            imports.insert(name.to_owned(), folder.join(path));
        }
    }
    let (_, block) = source
        .split_once("export const PLUGIN_FILES")
        .expect("guestFiles.ts lists the plugin's files");
    let (_, block) = block.split_once("= {").unwrap();
    let (block, _) = block.split_once("};").unwrap();
    block
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            let (key, name) = line.trim_end_matches(',').split_once(": ").unwrap();
            let key = key.strip_prefix('\'').unwrap().strip_suffix('\'').unwrap();
            (key.to_owned(), imports[name].clone())
        })
        .collect()
}

#[test]
fn the_embedded_plugin_is_the_one_the_app_ships() {
    let shipped = shipped_plugin_files();
    let embedded: BTreeMap<&str, &str> = PLUGIN_FILES.into_iter().collect();
    assert_eq!(
        shipped.keys().map(String::as_str).collect::<Vec<_>>(),
        embedded.keys().copied().collect::<Vec<_>>(),
        "PLUGIN_FILES here and in guestFiles.ts name the same files"
    );
    let plugin = guest().join("plugin");
    for (name, imported) in &shipped {
        assert_eq!(
            std::fs::canonicalize(imported).unwrap(),
            std::fs::canonicalize(plugin.join(name)).unwrap(),
            "{name}"
        );
        assert_eq!(
            embedded[name.as_str()],
            std::fs::read_to_string(imported).unwrap(),
            "{name}"
        );
    }
}

#[test]
fn the_manifest_is_the_one_bridge_py_writes() {
    let source = std::fs::read_to_string(guest().join("bridge.py")).unwrap();
    let (_, rest) = source
        .split_once("MARKETPLACE_MANIFEST = \"\"\"")
        .expect("bridge.py has the manifest");
    let (manifest, _) = rest.split_once("\"\"\"").unwrap();
    assert!(!manifest.contains('\\'), "read as written");
    assert_eq!(manifest, MANIFEST);
    let parsed: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    assert_eq!(parsed["name"], NAME);
    assert_eq!(
        format!("{}@{NAME}", parsed["plugins"][0]["name"].as_str().unwrap()),
        PLUGIN
    );
}

#[test]
fn the_tree_puts_the_plugin_in_cm() {
    let tree = tree();
    assert_eq!(tree.len(), PLUGIN_FILES.len() + 1);
    assert_eq!(tree[".claude-plugin/marketplace.json"], MANIFEST);
    for (path, content) in PLUGIN_FILES {
        assert_eq!(tree[&format!("cm/{path}")], content);
    }
}

/// Runs `body` with the helper as `module` and `bridge.py` as `bridge`, after a prelude that
/// points both at `folder` and gives them this crate's tree (`tree`, as bytes) and the app's
/// plugin files (`files`).
fn with_both(body: &str) -> String {
    let folder = tempfile::tempdir().unwrap();
    std::fs::copy(guest().join("bridge.py"), folder.path().join("bridge.py")).unwrap();
    let request = serde_json::json!({
        "tree": tree(),
        "files": BTreeMap::from(PLUGIN_FILES),
    });
    std::fs::write(folder.path().join("request.json"), request.to_string()).unwrap();
    python(HELPER, folder.path(), &format!("{PRELUDE}\n{body}"))
}

const PRELUDE: &str = r##"
import fcntl, shlex, shutil, subprocess, threading, time
module.OWNER = (os.getuid(), os.getgid())
me = os.getuid()
bridge = {'__name__': 'bridge'}
exec(compile(open(os.path.join(folder, 'bridge.py')).read(), 'bridge.py', 'exec'), bridge)
bridge['BASE'] = os.path.join(folder, 'cache')
os.makedirs(bridge['BASE'])
request = json.load(open(os.path.join(folder, 'request.json')))
tree = module.marketplace_tree(request['tree'])
files = request['files']
parent = os.path.join(folder, 'share', 'cm')
target = os.path.join(parent, 'marketplace')
wanted = bridge['tree_entries'](bridge['marketplace_tree'](files))

def refuse_root(arguments):
    raise AssertionError('the bridge ran root')

STAND_INS = 'chown() { :; }\n'
if not shutil.which('flock', path='/usr/sbin:/usr/bin:/sbin:/bin'):
    code = 'import fcntl, sys; fcntl.flock(int(sys.argv[-1]), fcntl.LOCK_EX)'
    STAND_INS += 'flock() { %s -I -c %s "$@"; }\n' % (shlex.quote(sys.executable), shlex.quote(code))

def bridge_root(arguments):
    """The bridge's own root script, run as this user with `chown` (and a missing flock(1))
    stood in for."""
    script = STAND_INS + bridge['MARKETPLACE_SCRIPT']
    done = subprocess.run(['/bin/sh', '-c', script, 'cm-marketplace'] + list(arguments),
                          cwd=folder, env={}, capture_output=True, timeout=60)
    return done.returncode == 0

def change():
    with open(os.path.join(target, 'cm', 'hooks', 'hooks.json'), 'a') as file:
        file.write(' ')

def is_as_installed(path):
    return bridge['read_entries'](path, me) == wanted
"##;

#[test]
fn the_tree_and_its_digest_are_the_ones_bridge_py_makes() {
    let output = with_both(
        r#"
import hashlib
known = {'a/b': hashlib.sha256(b'x').hexdigest(), 'a/': None}
theirs = bridge['marketplace_tree'](files)
print(json.dumps([
    tree == theirs,
    module.tree_entries(tree) == bridge['tree_entries'](theirs),
    module.entries_digest(module.tree_entries(tree)),
    bridge['entries_digest'](bridge['tree_entries'](theirs)),
    module.tree_entries({'a/b': b'x'}) == known,
    module.entries_digest(known),
]))
"#,
    );
    let (is_same_tree, is_same_entries, ours, theirs, is_known, known): (
        bool,
        bool,
        String,
        String,
        bool,
        String,
    ) = serde_json::from_str(output.trim()).unwrap();
    assert!(is_same_tree, "the same paths and bytes as bridge.py's tree");
    assert!(is_same_entries);
    assert_eq!(ours, theirs);
    assert!(is_known);
    // The vector test_bridge_marketplace.py holds the bridge's digest to.
    assert_eq!(
        known,
        "a3c23a2dfac2e8258932790639a5f80aafe38a56d4f39e36dafe1cf093416f31"
    );
}

#[test]
fn the_helper_installs_keeps_and_repairs_the_folder() {
    let output = with_both(
        r#"
answers = [module.install_marketplace(tree, target)]
fresh = is_as_installed(target)
inode = os.lstat(target).st_ino
answers.append(module.install_marketplace(tree, target))
kept = os.lstat(target).st_ino == inode
change()
answers.append(module.install_marketplace(tree, target))
os.chmod(os.path.join(target, 'cm'), 0o775)
answers.append(module.install_marketplace(tree, target))
real = os.path.join(folder, 'real')
os.rename(target, real)
os.symlink(real, target)
answers.append(module.install_marketplace(tree, target))
unfollowed = is_as_installed(real) and not os.path.islink(target)
newer = dict(tree)
newer['cm/hooks/new.ts'] = b'export {};\n'
answers.append(module.install_marketplace(newer, target))
answers.append(module.install_marketplace(tree, target))
print(json.dumps([answers, fresh, kept, unfollowed, is_as_installed(target),
    open(target + '.digest').read(), bridge['entries_digest'](wanted),
    sorted(os.listdir(parent)), oct(os.lstat(parent).st_mode & 0o7777)]))
"#,
    );
    let (answers, fresh, kept, unfollowed, is_current, stamp, digest, listing, mode): (
        Vec<String>,
        bool,
        bool,
        bool,
        bool,
        String,
        String,
        Vec<String>,
        String,
    ) = serde_json::from_str(output.trim()).unwrap();
    assert_eq!(
        answers,
        [
            "installed",
            "current",
            "repaired",
            "repaired",
            "repaired",
            "installed",
            "installed"
        ]
    );
    assert!(fresh, "folders 0755, files 0644, as bridge.py reads them");
    assert!(kept, "an unchanged folder is left alone");
    assert!(
        unfollowed,
        "a link in its place is replaced, never followed"
    );
    assert!(is_current);
    assert_eq!(stamp, format!("{digest}\n"));
    assert_eq!(listing, [".lock", "marketplace", "marketplace.digest"]);
    assert_eq!(mode, "0o755");
}

#[test]
fn the_bridge_and_the_helper_each_find_the_others_install_current() {
    let output = with_both(
        r#"
answers = [module.install_marketplace(tree, target)]
answers.append(bridge['install_marketplace'](files, target, refuse_root, me))
shutil.rmtree(target)
os.unlink(target + '.digest')
answers.append(bridge['install_marketplace'](files, target, bridge_root, me))
answers.append(module.install_marketplace(tree, target))
change()
answers.append(module.install_marketplace(tree, target))
answers.append(bridge['install_marketplace'](files, target, refuse_root, me))
change()
answers.append(bridge['install_marketplace'](files, target, bridge_root, me))
answers.append(module.install_marketplace(tree, target))
print(json.dumps([answers, sorted(os.listdir(parent))]))
"#,
    );
    let (answers, listing): (Vec<String>, Vec<String>) =
        serde_json::from_str(output.trim()).unwrap();
    assert_eq!(
        answers,
        [
            "installed",
            "current",
            "installed",
            "current",
            "repaired",
            "current",
            "repaired",
            "current"
        ]
    );
    assert_eq!(listing, [".lock", "marketplace", "marketplace.digest"]);
}

#[test]
fn a_folder_the_bridge_wrote_reads_as_this_versions_plugin() {
    let output = with_both(
        r#"
module.MARKETPLACE = target
before = module.marketplace_digest()
written = bridge['install_marketplace'](files, target, bridge_root, me)
print(json.dumps([before, written, module.marketplace_digest(),
    module.install_marketplace(tree, target)]))
"#,
    );
    let (before, written, after, again): (Option<String>, String, Option<String>, String) =
        serde_json::from_str(output.trim()).unwrap();
    assert_eq!(before, None);
    assert_eq!(written, "installed");
    assert_eq!(after, Some(digest()), "no update is due");
    assert_eq!(again, "current");
}

#[test]
fn the_helper_waits_for_the_bridge_and_leaves_its_staging_alone() {
    let output = with_both(
        r#"
module.install_marketplace(tree, target)
theirs = os.path.join(parent, '.marketplace.bridge')
os.makedirs(os.path.join(theirs, 'new'))
held = os.open(os.path.join(parent, '.lock'), os.O_RDWR)
fcntl.flock(held, fcntl.LOCK_EX)
change()
module.MARKETPLACE_LOCK_SECONDS = 0.3
gave_up = module.install_marketplace(tree, target)
kept = os.path.isdir(os.path.join(theirs, 'new')) and not is_as_installed(target)
module.MARKETPLACE_LOCK_SECONDS = 20
answers = []
waiter = threading.Thread(target=lambda: answers.append(module.install_marketplace(tree, target)))
waiter.start()
time.sleep(0.5)
waited = waiter.is_alive() and os.path.isdir(theirs)
fcntl.flock(held, fcntl.LOCK_UN)
waiter.join(20)
print(json.dumps([gave_up, kept, waited, answers, os.path.exists(theirs),
    is_as_installed(target), sorted(os.listdir(parent))]))
"#,
    );
    let (gave_up, kept, waited, answers, is_left, is_current, listing): (
        String,
        bool,
        bool,
        Vec<String>,
        bool,
        bool,
        Vec<String>,
    ) = serde_json::from_str(output.trim()).unwrap();
    assert_eq!(gave_up, "unavailable");
    assert!(kept, "nothing was touched while the bridge held the lock");
    assert!(waited);
    assert_eq!(answers, ["repaired"]);
    assert!(
        !is_left,
        "once the lock is free, what is left there is nobody's"
    );
    assert!(is_current);
    assert_eq!(listing, [".lock", "marketplace", "marketplace.digest"]);
}

#[test]
fn the_helper_takes_only_plain_relative_paths() {
    let output = with_both(
        r#"
results = []
for given in ({'../x': 'x'}, {'/etc/x': 'x'}, {'a//b': 'x'}, {'a/./b': 'x'}, {'a/..': 'x'},
              {'': 'x'}, {'a/': 'x'}, {'a': 7}, {'a': None}, {}, ['a'], None,
              {'f%d' % index: 'x' for index in range(257)},
              {'d%d/f' % index: 'x' for index in range(129)}):
    try:
        module.marketplace_tree(given)
        results.append('taken')
    except module.Refused:
        results.append('refused')
print(json.dumps([results, sorted(module.marketplace_tree({'a/b': 'x', 'c': ''}))]))
"#,
    );
    let (results, taken): (Vec<String>, Vec<String>) = serde_json::from_str(output.trim()).unwrap();
    assert_eq!(results, vec!["refused"; 14]);
    assert_eq!(taken, ["a/b", "c"]);
}
