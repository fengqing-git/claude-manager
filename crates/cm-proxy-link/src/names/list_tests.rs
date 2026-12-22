//! Scans the sources for the names of settings they look up or write: all are in the list.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::{fold, known};

/// The daemon's files that look into a fragment.
const DAEMON_FILES: [&str; 2] = ["hidden_proxy/node.rs", "proxy_core/config.rs"];

/// Words that are no settings of a fragment: kinds of links, values, parts of a description or
/// an error, and what the daemon configures around a fragment.
const OTHER_WORDS: &str = "
    socks5 socks5h https ss hysteria2 hy2 wg
    vless vmess trojan shadowsocks http socks hysteria wireguard
    freedom direct blackhole block loopback masque
    raw tcp xhttp splithttp kcp mkcp grpc ws websocket httpupgrade
    realm xdns xicmp salamander gecko udphop brutal
    none tls reality h3 asis file profile
    outbound server chained proxy managed
    lan localdomain example invalid localhost test local internal
    gateway loglevel access error dnsLog listen accounts levels connIdle
    rules field inboundTag outboundTag";

#[test]
fn every_name_looked_up_is_listed() {
    let mut seen = BTreeSet::new();
    for (path, code) in sources() {
        for name in names_in(&code) {
            assert_eq!(
                known(&fold(name)),
                Some(name),
                "in {}: add it to NAMES, or to OTHER_WORDS if it is no setting",
                path.display()
            );
            seen.insert(name.to_owned());
        }
    }
    for name in ["addressPortStrategy", "quicParams", "kcpSettings", "mtu"] {
        assert!(seen.contains(name), "the scan does not see {name}");
    }
}

#[test]
fn the_scan_sees_every_way_a_name_is_written() {
    let names = names_in(
        r#"
        let key = query.get("pbk").or(query
            .get("pub"));
        settings.insert("one".into(), json!("value"));
        put(&mut settings, "two", query.get("pqv").map(|key| json!(key)));
        let stream = json!({ "three": "value", "header": { "Host": host } });
        stream.pointer("/four/five").or(stream
            .get("six"));
        match name { "ws" => "sevenSettings", _ => "eightSettings" }
        "#,
    );
    let expected = [
        "one",
        "two",
        "three",
        "header",
        "four",
        "five",
        "six",
        "sevenSettings",
        "eightSettings",
    ];
    assert_eq!(names, expected);

    let names = names_in(
        r#"
        match protocol { "vless" => "nine", _ => "hop loop" };
        for key in ["ten", "none"] {}
        outbound.get("server")
        "#,
    );
    assert_eq!(names, ["nine", "ten", "server"]);
}

/// This crate's sources and [`DAEMON_FILES`], without comments and tests.
fn sources() -> Vec<(PathBuf, String)> {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let daemon = here.join("../cm-daemon/src");
    let mut files: Vec<PathBuf> = DAEMON_FILES.iter().map(|file| daemon.join(file)).collect();
    let mut folders = vec![here.join("src")];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs")
                && !path.ends_with("list_tests.rs")
            {
                files.push(path);
            }
        }
    }
    files
        .into_iter()
        .map(|path| {
            let code = code_of(&fs::read_to_string(&path).unwrap());
            (path, code)
        })
        .collect()
}

fn code_of(source: &str) -> String {
    let lines: Vec<&str> = source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    let code = lines.join("\n").replace(r#"\""#, "").replace("'\"'", "");
    let code = code.split("#[cfg(test)]\nmod ").next();
    code.unwrap_or_default().to_owned()
}

/// The names of settings in `code`: what is given to a call that looks one up or writes it, the
/// parts of a path, and every other word but [`OTHER_WORDS`]. Code that reads a link's `query`
/// has the words of links too, so there only `…Settings` and the keys of `json!` count besides.
fn names_in(code: &str) -> Vec<&str> {
    let reads_a_link = code.contains("query");
    let parts: Vec<&str> = code.split('"').collect();
    let mut names = Vec::new();
    for around in parts.windows(3).step_by(2) {
        let (before, text, after) = (around[0], around[1], around[2]);
        let is_name = if text.starts_with('/') || takes_a_name(before) {
            true
        } else if reads_a_link {
            text.ends_with("Settings") || after.trim_start().starts_with(':')
        } else {
            OTHER_WORDS.split_whitespace().all(|word| word != text)
        };
        if is_name {
            names.extend(text.split('/').filter(|word| is_word(word)));
        }
    }
    names
}

fn is_word(text: &str) -> bool {
    text.starts_with(|letter: char| letter.is_ascii_lowercase())
        && text.chars().all(|letter| letter.is_ascii_alphanumeric())
}

/// Whether `code` ends inside a call that is given the name of a setting.
fn takes_a_name(code: &str) -> bool {
    const CALLS: [&str; 6] = ["get", "contains_key", "entry", "remove", "insert", "put"];
    let Some((call, arguments)) = code.rsplit_once('(') else {
        return false;
    };
    let mut words = call
        .rsplit(|letter: char| !letter.is_alphanumeric() && letter != '_')
        .filter(|word| !word.is_empty());
    !arguments.contains(')')
        && words.next().is_some_and(|call| CALLS.contains(&call))
        && words.next() != Some("query")
}
