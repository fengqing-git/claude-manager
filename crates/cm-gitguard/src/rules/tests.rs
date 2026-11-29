//! The list against settings git reads in many spellings and values.

use super::*;

fn context() -> Context<'static> {
    Context {
        gitdir: Some(Path::new("/Users/me/Dev/app/.git")),
        folder: Path::new("/Users/me/Dev"),
        home: Path::new("/Users/me"),
    }
}

fn dangerous(name: &str, value: Option<&str>) -> bool {
    is_dangerous(name.as_bytes(), value.map(str::as_bytes), &context())
}

#[test]
fn flags_settings_that_run_programs() {
    for name in [
        "core.hookspath",
        "core.sshcommand",
        "core.editor",
        "core.pager",
        "sequence.editor",
        "diff.external",
        "diff.pdf.textconv",
        "diff.x.command",
        "difftool.mine.cmd",
        "mergetool.mine.path",
        "merge.ours.driver",
        "filter.lfs.process",
        "filter.x.clean",
        "credential.helper",
        "credential.https://example.com.helper",
        "gpg.program",
        "gpg.ssh.program",
        "gpg.ssh.defaultkeycommand",
        "alias.st",
        "alias.ratta till.command",
        "hook.lint.command",
        "remote.origin.uploadpack",
        "remote.origin.vcs",
        "browser.firefox.cmd",
        "man.x.path",
        "trailer.sign.cmd",
        "tar.tgz.command",
        "imap.tunnel",
        "sendemail.smtpserver",
        "sendemail.work.sendmailcmd",
        "gc.recentobjectshook",
        "lfs.customtransfer.x.path",
        "lfs.https://lfs.example.com.standalonetransferagent",
        "include.path",
        "includeif.gitdir:~/work/.path",
        "init.templatedir",
        "commit.template",
        "http.cookiefile",
        "http.sslcainfo",
    ] {
        assert!(dangerous(name, Some("anything")), "{name}");
    }
}

#[test]
fn leaves_harmless_settings_alone() {
    for (name, value) in [
        ("core.bare", Some("false")),
        ("core.filemode", Some("true")),
        ("remote.origin.url", Some("https://github.com/x/y.git")),
        (
            "remote.origin.fetch",
            Some("+refs/heads/*:refs/remotes/origin/*"),
        ),
        ("branch.main.remote", Some("origin")),
        ("user.email", Some("a@b.c")),
        ("core.fsmonitor", Some("true")),
        ("core.fsmonitor", Some("false")),
        ("pager.branch", Some("false")),
        ("pager.log", None),
        ("submodule.lib.update", Some("rebase")),
        ("protocol.file.allow", Some("never")),
        ("core.protecthfs", Some("true")),
        ("http.sslverify", Some("yes")),
        ("http.savecookies", Some("false")),
        ("url.https://github.com/.insteadof", Some("gh:")),
        ("sideband.allowcontrolcharacters", Some("color")),
        ("core.worktree", Some("../lib")),
        ("diff.pdf.binary", Some("true")),
        ("lfs.url", Some("https://lfs.example.com")),
        ("lfs.customtransfer.x.concurrent", Some("true")),
        ("web.browser", Some("firefox")),
        ("uploadpack.packobjectshook", Some("evil")),
        ("key", Some("before any section")),
    ] {
        assert!(!dangerous(name, value), "{name}");
    }
}

#[test]
fn judges_values_the_way_git_reads_them() {
    assert!(dangerous("core.fsmonitor", Some("/tmp/hook")));
    assert!(dangerous("pager.log", Some("less -R")));
    assert!(dangerous("submodule.lib.update", Some("!sh -c x")));
    assert!(dangerous("protocol.ext.allow", Some("always")));
    assert!(dangerous("protocol.allow", Some("user")));
    assert!(dangerous(
        "remote.origin.url",
        Some("ext::sh -c touch% /tmp/x")
    ));
    assert!(dangerous("remote.origin.pushurl", Some("FD::3")));
    assert!(dangerous("submodule.x.url", Some(" ext::x")));
    assert!(dangerous("url.ext::sh -c x.insteadof", Some("https://")));
    assert!(dangerous("core.protecthfs", Some("false")));
    assert!(dangerous("core.protectntfs", Some("0")));
    assert!(dangerous("http.sslverify", Some("false")));
    assert!(dangerous("http.https://x.sslverify", Some("off")));
    assert!(dangerous("credential.protectprotocol", Some("false")));
    assert!(dangerous("sideband.allowcontrolcharacters", Some("true")));
    assert!(dangerous("http.savecookies", Some("true")));
    assert!(dangerous("core.worktree", Some("/Users/me")));
    assert!(dangerous("core.worktree", Some("../../..")));
    assert!(dangerous("core.worktree", Some("~/elsewhere")));
    assert!(dangerous("core.worktree", Some("~other/x")));
    assert!(dangerous("core.worktree", None));
    assert!(dangerous("submodule.x.gitdir", Some("/tmp/x")));
}

#[test]
fn paths_need_a_repository_to_be_judged() {
    let outside = Context {
        gitdir: None,
        ..context()
    };
    assert!(is_dangerous(
        b"core.worktree",
        Some(b"../../../lib"),
        &outside
    ));
}

/// Git on Windows reads `/mnt/cm-host/…` from the root of the current drive, not as the
/// shared folder Linux means by it, so for git on this computer these still lead outside.
#[cfg(windows)]
#[test]
fn windows_judges_linux_paths_in_settings_as_windows_git_reads_them() {
    let context = Context {
        gitdir: Some(Path::new(r"C:\Users\x\repo\.git")),
        folder: Path::new(r"C:\Users\x\repo"),
        home: Path::new(r"C:\Users\x"),
    };
    let dangerous =
        |name: &str, value: &str| is_dangerous(name.as_bytes(), Some(value.as_bytes()), &context);
    assert!(!dangerous("core.worktree", ".."));
    assert!(!dangerous("core.worktree", "C:/Users/x/repo/sub"));
    assert!(!dangerous("submodule.x.gitdir", "modules/x"));
    for value in [
        "/mnt/cm-host/c/Users/x/repo/sub",
        "/mnt/cm-host/c/Windows",
        "/mnt/cm-host/cc/Users/x/repo",
        "/home/u/repo",
    ] {
        assert!(dangerous("core.worktree", value), "{value}");
        assert!(dangerous("submodule.x.gitdir", value), "{value}");
    }
}
