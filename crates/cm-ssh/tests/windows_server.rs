//! Against a real Windows server (Microsoft's OpenSSH): it is recognized as Windows, and our
//! public key is added to an authorized keys file as sshd needs it (UTF-8, no duplicates, and
//! for administrators an ACL of only Administrators and SYSTEM).
//!
//! The installer writes to files under `%TEMP%\cm-ssh-test-<random>`, never to the server's
//! real key files, and the folder is removed at the end. Point it at a server that already
//! accepts a key:
//!
//! ```sh
//! WINDOWS_SSH_TARGET=user@host WINDOWS_SSH_KEY=~/.ssh/id_ed25519 \
//! WINDOWS_SSH_HOST_KEY="$(ssh-keyscan -t ed25519 host 2>/dev/null | cut -d' ' -f2-)" \
//! cargo test -p cm-ssh --test windows_server -- --ignored --nocapture
//! ```

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use cm_ssh::{
    ConnectOptions, Connection, Credentials, ExecRequest, Exit, Hop, HostKey, HostKeyCheck,
    Platform, Route, Transport, powershell,
};

fn wanted(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

fn route() -> Route {
    let target = wanted("WINDOWS_SSH_TARGET");
    let (user, address) = target.split_once('@').expect("user@host");
    let (host, port) = match address.rsplit_once(':') {
        Some((host, port)) => (host.to_owned(), port.parse().unwrap()),
        None => (address.to_owned(), 22),
    };
    let key = wanted("WINDOWS_SSH_KEY");
    let key = match key.strip_prefix("~/") {
        Some(rest) => format!("{}/{rest}", wanted("HOME")),
        None => key,
    };
    let key = std::fs::read_to_string(key).unwrap();
    Route {
        transport: Transport::Direct,
        hops: vec![Hop {
            host,
            port,
            user: user.to_owned(),
            credentials: Credentials::Key(Arc::new(
                cm_ssh::decode_private_key(&key, None).unwrap(),
            )),
            host_key: HostKeyCheck::Expect(
                HostKey::parse_openssh(&wanted("WINDOWS_SSH_HOST_KEY")).unwrap(),
            ),
        }],
    }
}

/// Runs a PowerShell script; its stdout, after checking it succeeded.
async fn powershell(connection: &Connection, script: &str) -> String {
    let output = connection
        .exec(ExecRequest {
            command: powershell::command(script),
            stdin: None,
            timeout: Duration::from_secs(60),
            max_output: 64 * 1024,
        })
        .await
        .unwrap();
    assert_eq!(
        output.exit,
        Exit::Code(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[tokio::test]
#[ignore = "needs a Windows SSH server; see the top of this file"]
async fn keys_go_where_and_how_windows_sshd_reads_them() {
    let (connection, info) = Connection::open(&route(), &ConnectOptions::default())
        .await
        .unwrap();
    assert_eq!(info.platform, Platform::Windows);
    assert_eq!(connection.platform(), Platform::Windows);
    let root = powershell(
        &connection,
        "$d = Join-Path $env:TEMP ('cm-ssh-test-' + [Guid]::NewGuid().ToString('N').Substring(0, 8)); [void][IO.Directory]::CreateDirectory($d); $d.Replace('\\', '/')",
    )
    .await
    .trim()
    .to_owned();
    assert!(root.contains("cm-ssh-test-"), "{root}");
    let first = cm_ssh::public_key_line(&cm_ssh::generate_ed25519(), "first");
    let second = cm_ssh::public_key_line(&cm_ssh::generate_ed25519(), "second");
    let (first, second) = (first.as_str(), second.as_str());
    let first_key = first.split(' ').nth(1).unwrap();

    // As an administrator: the shared file, created with its strict ACL; once only.
    let admins = format!("{root}/ssh [1]/administrators_authorized_keys");
    for _ in 0..2 {
        cm_ssh::install_public_key_on_windows_into(&connection, first, &admins, true)
            .await
            .unwrap();
    }
    let report = powershell(
        &connection,
        &format!(
            "$f = {}\n[IO.File]::ReadAllText($f)\n$acl = Get-Acl -LiteralPath $f\n'protected=' + $acl.AreAccessRulesProtected\n$acl.Access | ForEach-Object {{ 'rule=' + $_.IdentityReference.Translate([Security.Principal.SecurityIdentifier]).Value + ':' + $_.AccessControlType + ':' + $_.FileSystemRights }}\n",
            powershell::literal(&admins)
        ),
    )
    .await;
    println!("{report}");
    assert_eq!(report.matches(first_key).count(), 1, "{report}");
    assert!(report.starts_with(&format!("{first}\r\n")), "{report}");
    assert!(report.contains("protected=True"), "{report}");
    let mut rules: Vec<&str> = report
        .lines()
        .filter_map(|line| line.strip_prefix("rule="))
        .collect();
    rules.sort_unstable();
    assert_eq!(
        rules,
        [
            "S-1-5-18:Allow:FullControl",
            "S-1-5-32-544:Allow:FullControl"
        ]
    );

    // As a user: appended after an existing last line that has no line break.
    let user = format!("{root}/home/.ssh/authorized_keys");
    powershell(
        &connection,
        &format!(
            "$f = {}\n[void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($f))\n[IO.File]::WriteAllText($f, {})\n",
            powershell::literal(&user),
            powershell::literal(second)
        ),
    )
    .await;
    cm_ssh::install_public_key_on_windows_into(&connection, first, &user, false)
        .await
        .unwrap();
    cm_ssh::install_public_key_on_windows_into(&connection, second, &user, false)
        .await
        .unwrap();
    let content = powershell(
        &connection,
        &format!("[IO.File]::ReadAllText({})", powershell::literal(&user)),
    )
    .await;
    // PowerShell ends its output with one more line break.
    assert_eq!(content, format!("{second}\r\n{first}\r\n\r\n"));

    // A file saved as UTF-16 (as Windows PowerShell's `>` writes it) is refused, not mangled.
    let wide = format!("{root}/wide/authorized_keys");
    powershell(
        &connection,
        &format!(
            "$f = {}\n[void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($f))\n[IO.File]::WriteAllText($f, {}, [Text.Encoding]::Unicode)\n",
            powershell::literal(&wide),
            powershell::literal(second)
        ),
    )
    .await;
    let refused = cm_ssh::install_public_key_on_windows_into(&connection, first, &wide, false)
        .await
        .unwrap_err();
    assert!(refused.to_string().contains("UTF-16"), "{refused}");

    powershell(
        &connection,
        &format!(
            "Remove-Item -LiteralPath {} -Recurse -Force",
            powershell::literal(&root)
        ),
    )
    .await;
    connection.disconnect().await;
}
