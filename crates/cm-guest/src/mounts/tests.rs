use std::io::Write;
use std::process::{Command, Stdio};

use super::*;

const BASE: &str = "22 1 254:1 / / rw,relatime shared:1 - ext4 /dev/vda1 rw\n";
const ROOT: &str = "61 22 0:52 / /mnt/cm rw,relatime shared:30 - virtiofs cm rw\n";

fn owner() -> MountOwner {
    MountOwner {
        uid: 501,
        user: "zoe".into(),
        home: "/Users/me".into(),
    }
}

fn desired(binds: &[(&str, &str, bool)]) -> DesiredMounts {
    DesiredMounts {
        root: ShareRoot::default(),
        owner: owner(),
        binds: binds
            .iter()
            .map(|(key, target, read_only)| BindMount {
                key: (*key).into(),
                target: (*target).into(),
                read_only: *read_only,
            })
            .collect(),
        sessions_key: None,
        session_files: Vec::new(),
    }
}

fn bind_line(id: u32, key: &str, escaped_target: &str, options: &str) -> String {
    format!("{id} 22 0:52 /{key} {escaped_target} {options},relatime shared:30 - virtiofs cm rw\n")
}

/// The generated script must at least parse as POSIX sh.
fn assert_valid_sh(script: &str) {
    let mut child = Command::new("/bin/sh")
        .arg("-n")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(script.as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success(), "invalid shell:\n{script}");
}

#[test]
fn fresh_guest_mounts_root_then_binds() {
    let script = plan(
        &desired(&[
            ("app", "/Users/me/Developer/app", false),
            ("docs", "/Volumes/Data/docs", true),
        ]),
        BASE,
    )
    .unwrap()
    .expect("work to do");
    assert_valid_sh(&script);
    assert!(script.contains("mount -t 'virtiofs' 'cm' '/mnt/cm'"));
    assert!(script.contains(
        "[ -d '/Users/me/Developer' ] || { install -d -m 0755 '/Users/me/Developer' && chown 'zoe': '/Users/me/Developer'; } || fail=1"
    ));
    assert!(script.contains("[ -d '/Volumes' ] || install -d -m 0755 '/Volumes' || fail=1"));
    assert!(script.contains("cm_bind 'app' '/Users/me/Developer/app' rw"));
    assert!(script.contains("cm_bind 'docs' '/Volumes/Data/docs' ro"));
    let root_at = script.find("mount -t").unwrap();
    assert!(root_at < script.find("cm_bind 'app'").unwrap());
}

#[test]
fn serial_filesystem_waits_for_the_existing_guest_helper() {
    let mut desired = desired(&[("app", "/workspace/app", false)]);
    desired.root.fs_type = "fuse.sshfs".into();
    desired.root.source = "cm:/".into();
    let script = plan(&desired, BASE).unwrap().unwrap();
    assert_valid_sh(&script);
    assert!(script.contains("findmnt -rn -t fuse.sshfs -S 'cm:/'"));
    assert!(!script.contains("mount -t 'fuse.sshfs'"));
    let mounted = format!(
        "{BASE}61 22 0:52 / /mnt/cm rw,relatime - fuse.sshfs cm:/ rw\n62 22 0:52 /app /workspace/app rw,relatime - fuse.sshfs cm:/ rw\n"
    );
    assert_eq!(plan(&desired, &mounted).unwrap(), None);
}

#[test]
fn nothing_to_do_when_everything_is_in_place() {
    let mountinfo = format!(
        "{BASE}{ROOT}{}",
        bind_line(62, "app", r"/Users/me/my\040app", "rw")
    );
    let result = plan(&desired(&[("app", "/Users/me/my app", false)]), &mountinfo).unwrap();
    assert_eq!(result, None);
}

#[test]
fn removes_stale_binds_and_prunes_up_to_home() {
    let mountinfo = format!(
        "{BASE}{ROOT}{}",
        bind_line(62, "old", "/Users/me/work/old", "rw")
    );
    let script = plan(&desired(&[]), &mountinfo).unwrap().unwrap();
    assert_valid_sh(&script);
    assert!(script.contains("cm_unbind '/Users/me/work/old'"));
    assert!(script.contains(
        "{ rmdir '/Users/me/work/old' 2>/dev/null && rmdir '/Users/me/work' 2>/dev/null; } || true"
    ));
    assert!(!script.contains("rmdir '/Users/me' "));
    assert!(!script.contains("mount -t"));
}

#[test]
fn switches_read_only_in_place() {
    let mountinfo = format!(
        "{BASE}{ROOT}{}",
        bind_line(62, "app", "/Users/me/app", "rw")
    );
    let script = plan(&desired(&[("app", "/Users/me/app", true)]), &mountinfo)
        .unwrap()
        .unwrap();
    assert!(script.contains(
        "mount -o remount,bind,ro '/Users/me/app' || { cm_unbind '/Users/me/app'; fail=1; }"
    ));
    assert!(!script.contains("cm_bind '"));

    let read_only = format!(
        "{BASE}{ROOT}{}",
        bind_line(62, "app", "/Users/me/app", "ro")
    );
    let script = plan(&desired(&[("app", "/Users/me/app", false)]), &read_only)
        .unwrap()
        .unwrap();
    assert!(script.contains("mount -o remount,bind,rw '/Users/me/app' || fail=1"));
}

#[test]
fn a_bind_that_cannot_be_made_read_only_is_removed() {
    // Stand-ins for mount(8): binding works, the read-only remount does not.
    let script = format!(
        "{}cm_wait() {{ return 0; }}\nmount() {{ case \"$*\" in *remount*) return 32;; esac; echo \"mount $*\"; }}\numount() {{ echo \"umount $*\"; }}\ncm_bind app /Users/me/app ro\necho \"fail=$fail\"\n",
        prelude(&ShareRoot::default())
    );
    let output = Command::new("/bin/sh")
        .arg("-c")
        .arg(&script)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        text.lines().collect::<Vec<_>>(),
        [
            "mount --bind /mnt/cm/app /Users/me/app",
            "umount /Users/me/app",
            "fail=1"
        ],
        "{text}"
    );
}

#[test]
fn rebinds_when_a_different_share_occupies_the_path() {
    let mountinfo = format!(
        "{BASE}{ROOT}{}",
        bind_line(62, "other", "/Users/me/app", "rw")
    );
    let script = plan(&desired(&[("app", "/Users/me/app", false)]), &mountinfo)
        .unwrap()
        .unwrap();
    let unbind = script.find("cm_unbind '/Users/me/app'").unwrap();
    assert!(unbind < script.find("cm_bind 'app'").unwrap());
}

#[test]
fn quotes_unusual_paths() {
    let target = "/Users/me/it's a \"test\" $(id) 中文";
    let script = plan(&desired(&[("weird", target, false)]), BASE)
        .unwrap()
        .unwrap();
    assert_valid_sh(&script);
    assert!(script.contains(&format!("cm_bind 'weird' {} rw", quote(target))));
}

#[test]
fn shares_conversations_over_claude_projects() {
    let mut wanted = desired(&[]);
    wanted.sessions_key = Some("sessions".into());
    let script = plan(&wanted, &format!("{BASE}{ROOT}")).unwrap().unwrap();
    assert_valid_sh(&script);
    assert!(script.contains("'/Users/me/.claude/.cm-sessions-migrated'"));
    assert!(script.contains(
        "runuser -u 'zoe' -- find '/Users/me/.claude/projects' -mindepth 1 -maxdepth 1 -exec cp -an -t \"$share_root\"/'sessions'/ {} +"
    ));
    assert!(script.contains("cm_bind 'sessions' '/Users/me/.claude/projects' rw"));

    let mounted = format!(
        "{BASE}{ROOT}{}",
        bind_line(63, "sessions", "/Users/me/.claude/projects", "rw")
    );
    assert_eq!(plan(&wanted, &mounted).unwrap(), None);
    let disabled = plan(&desired(&[]), &mounted).unwrap().unwrap();
    assert!(disabled.contains("cm_unbind '/Users/me/.claude/projects'"));
    assert!(!disabled.contains("rmdir '/Users/me/.claude/projects'"));
}

#[test]
fn rejects_dangerous_or_malformed_requests() {
    for (key, target) in [
        ("a", "/Users/me"),
        ("a", "/Users"),
        ("a", "/mnt/cm/x"),
        ("a", "relative/path"),
        ("a", "/Users/me/a/../b"),
        ("a", "/Users/me/new\nline"),
        ("a", "/Users/me/trailing/"),
        ("Bad_Key", "/Users/me/x"),
    ] {
        assert!(
            plan(&desired(&[(key, target, false)]), BASE).is_err(),
            "{key} {target:?}"
        );
    }
    let duplicate = desired(&[("a", "/Users/me/x", false), ("b", "/Users/me/x", false)]);
    assert!(plan(&duplicate, BASE).is_err());
}

#[test]
fn project_session_files_overlay_individual_files_and_preserve_native_directories() {
    let mut target = desired(&[]);
    target.session_files.push(SessionFile {
        project: "-Users-me-work".into(),
        name: "00112233-4455-6677-8899-aabbccddeeff.jsonl".into(),
    });
    let script = plan(&target, &format!("{BASE}{ROOT}")).unwrap().unwrap();
    assert_valid_sh(&script);
    assert!(script.contains("cm-session-mount 'bind' '/mnt/cm' '/Users/me' 'zoe' '-Users-me-work' '00112233-4455-6677-8899-aabbccddeeff.jsonl' '/Users/me/.claude/projects/-Users-me-work/00112233-4455-6677-8899-aabbccddeeff.jsonl'"));
    assert!(!script.contains("cm_bind 'sessions-projects'"));
    assert!(!script.contains("cp -an"));
    let mounted = format!(
        "{BASE}{ROOT}{}",
        bind_line(
            70,
            "sessions-projects/-Users-me-work/00112233-4455-6677-8899-aabbccddeeff.jsonl",
            "/Users/me/.claude/projects/-Users-me-work/00112233-4455-6677-8899-aabbccddeeff.jsonl",
            "rw"
        )
    );
    assert_eq!(plan(&target, &mounted).unwrap(), None);
    let removal = plan(&desired(&[]), &mounted).unwrap().unwrap();
    assert_valid_sh(&removal);
    assert!(removal.contains("cm-session-mount 'remove'"));
    assert!(!removal.contains("rm --"));
}

#[test]
fn archived_or_deleted_session_sources_use_verified_file_cleanup() {
    let target =
        "/Users/me/.claude/projects/-Users-me-work/00112233-4455-6677-8899-aabbccddeeff.jsonl";
    for source in [
        "archive/revoked-project/00112233-4455-6677-8899-aabbccddeeff.jsonl",
        "sessions-projects/-Users-me-work/00112233-4455-6677-8899-aabbccddeeff.jsonl\\040(deleted)",
    ] {
        let mounted = format!("{BASE}{ROOT}{}", bind_line(70, source, target, "rw"));
        let removal = plan(&desired(&[]), &mounted).unwrap().unwrap();
        assert_valid_sh(&removal);
        assert!(removal.contains("cm-session-mount 'remove'"));
        assert!(removal.contains("'-Users-me-work' '00112233-4455-6677-8899-aabbccddeeff.jsonl'"));
        assert!(!removal.contains(&format!("cm_unbind '{target}'")));
    }
}

#[test]
fn exact_title_sidecars_mount_and_revoke_as_individual_files() {
    let mut target = desired(&[]);
    let name = "00112233-4455-6677-8899-aabbccddeeff/custom-title.json";
    target.session_files.push(SessionFile {
        project: "-Users-me-work".into(),
        name: name.into(),
    });
    let script = plan(&target, &format!("{BASE}{ROOT}")).unwrap().unwrap();
    assert_valid_sh(&script);
    assert!(script.contains(&format!("'-Users-me-work' '{name}'")));
    assert!(!script.contains("cm_bind 'sessions-projects'"));
    let path = format!("/Users/me/.claude/projects/-Users-me-work/{name}");
    let mounted = format!(
        "{BASE}{ROOT}{}",
        bind_line(71, &format!("archive/revoked/{name}"), &path, "rw")
    );
    let removal = plan(&desired(&[]), &mounted).unwrap().unwrap();
    assert_valid_sh(&removal);
    assert!(removal.contains("cm-session-mount 'remove'"));
    assert!(removal.contains(&format!("'-Users-me-work' '{name}'")));
    assert!(!removal.contains(&format!("cm_unbind '{path}'")));
    for name in [
        "00112233-4455-6677-8899-aabbccddeeff/other.json",
        "00112233-4455-6677-8899-aabbccddeeff/sub/custom-title.json",
        "00112233-4455-6677-8899-aabbccddeeff/../custom-title.json",
    ] {
        assert!(
            session_files::source_at_target(
                &target,
                &format!("/Users/me/.claude/projects/-Users-me-work/{name}")
            )
            .is_none()
        );
    }
}

#[test]
fn session_target_recognition_does_not_cover_other_files_or_homes() {
    let wanted = desired(&[]);
    for path in [
        "/Users/other/.claude/projects/-work/00112233-4455-6677-8899-aabbccddeeff.jsonl",
        "/Users/me/.claude/projects/-work/nested/00112233-4455-6677-8899-aabbccddeeff.jsonl",
        "/Users/me/.claude/projects/-work/not-a-session.jsonl",
        "/Users/me/.claude/projects/../00112233-4455-6677-8899-aabbccddeeff.jsonl",
    ] {
        assert!(session_files::source_at_target(&wanted, path).is_none());
    }
}

#[test]
fn project_session_file_paths_reject_traversal_and_non_uuid_names() {
    for (project, name) in [
        ("../private", "00112233-4455-6677-8899-aabbccddeeff.jsonl"),
        ("-work", "../private.jsonl"),
        ("-work", "session.jsonl"),
    ] {
        let mut target = desired(&[]);
        target.session_files.push(SessionFile {
            project: project.into(),
            name: name.into(),
        });
        assert!(plan(&target, BASE).is_err());
    }
}

#[test]
fn the_conversation_view_is_mounted_with_the_disk_history_beside_it() {
    let mut wanted = desired(&[("app", "/Users/me/app", false)]);
    wanted.sessions_key = Some(CONVERSATIONS_KEY.into());
    let script = plan(&wanted, &format!("{BASE}{ROOT}")).unwrap().unwrap();
    assert_valid_sh(&script);
    let step = script
        .lines()
        .find(|line| line.starts_with("cm_view '"))
        .expect("the view is mounted by its own step");
    assert_eq!(
        step,
        "cm_view 'conversations' '/Users/me/.claude/projects' 'zoe' '/Users/me/.claude' \
         '/Users/me/.claude/.cm-conversations-migrated' \
         '/Users/me/.claude/.cm-conversations-migration.json' \
         /usr/local/libexec/cm/cm-conversations-migrate"
    );
    assert!(!script.contains("cm_bind 'conversations'"));
    assert!(script.contains("cm_bind 'app' '/Users/me/app' rw"));
    let at = |text: &str| {
        script
            .find(text)
            .unwrap_or_else(|| panic!("{text}: {script}"))
    };
    // On a shared root the view would otherwise cover the second place of the disk's folder too.
    assert!(at("mount --bind \"$4\"") < at("mount --make-private"));
    assert!(at("mount --make-private") < at("--before"));
    assert!(at("--before") < at("mount --bind \"$share_root/$1\" \"$2\" || exit 1"));
    assert!(at("mount --bind \"$share_root/$1\" \"$2\" || exit 1") < at("setsid -f"));
    assert!(script.contains(&format!("8>{CONVERSATIONS_MOVE_LOCK} ")));

    let mounted = format!(
        "{BASE}{ROOT}{}{}",
        bind_line(62, "app", "/Users/me/app", "rw"),
        bind_line(63, "conversations", "/Users/me/.claude/projects", "rw")
    );
    assert_eq!(plan(&wanted, &mounted).unwrap(), None);
}
