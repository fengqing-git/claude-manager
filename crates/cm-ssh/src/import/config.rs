//! `~/.ssh/config`: the subset needed to register servers (Host, HostName, User, Port,
//! IdentityFile, ProxyJump, Include). Values combine as OpenSSH does: for each concrete
//! alias every matching block counts, the first value of a keyword wins, identity files
//! add up. Wildcard and negated aliases and `Match` blocks are skipped.

use std::path::{Path, PathBuf};

use crate::error::Error;

const MAX_FILE: u64 = 1024 * 1024;
const MAX_FILES: usize = 64;
const MAX_DEPTH: usize = 16;
const MAX_HOSTS: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigHost {
    pub alias: String,
    pub host: String,
    pub port: u16,
    pub user: Option<String>,
    pub identity_files: Vec<PathBuf>,
    pub proxy_jump: Option<String>,
}

/// One `Host` (or skipped `Match`) block's settings, in file order.
#[derive(Debug, Default)]
struct Block {
    patterns: Vec<String>,
    is_match: bool,
    settings: Vec<(String, String)>,
}

/// `~/.ssh/config` and its `Include`s.
pub fn read_config(home: &Path) -> Result<Vec<ConfigHost>, Error> {
    let ssh_dir = home.join(".ssh");
    let path = ssh_dir.join("config");
    let mut blocks = vec![Block {
        patterns: vec!["*".into()],
        ..Block::default()
    }];
    let mut files = 0;
    match read_file(&path, &ssh_dir, 0, &mut files, &mut blocks) {
        Ok(()) => {}
        Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Vec::new());
        }
        Err(error) => return Err(error),
    }
    let local_user = home
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_owned();
    let mut aliases: Vec<String> = Vec::new();
    for block in blocks.iter().filter(|block| !block.is_match) {
        for pattern in &block.patterns {
            let is_concrete = !pattern.contains(['*', '?', '!']) && !pattern.is_empty();
            if is_concrete && !aliases.contains(pattern) && aliases.len() < MAX_HOSTS {
                aliases.push(pattern.clone());
            }
        }
    }
    Ok(aliases
        .into_iter()
        .map(|alias| resolve(&alias, &blocks, home, &local_user))
        .collect())
}

fn read_file(
    path: &Path,
    ssh_dir: &Path,
    depth: usize,
    files: &mut usize,
    blocks: &mut Vec<Block>,
) -> Result<(), Error> {
    *files += 1;
    if depth > MAX_DEPTH || *files > MAX_FILES {
        return Err(Error::invalid_data("too many nested SSH config includes"));
    }
    let metadata = std::fs::metadata(path)?;
    if metadata.len() > MAX_FILE {
        return Err(Error::invalid_data(format!(
            "{} is too large",
            path.display()
        )));
    }
    let text = std::fs::read_to_string(path)?;
    for line in text.lines() {
        let Some((keyword, value)) = split_line(line) else {
            continue;
        };
        match keyword.as_str() {
            "host" => blocks.push(Block {
                patterns: words(&value),
                ..Block::default()
            }),
            "match" => blocks.push(Block {
                is_match: true,
                ..Block::default()
            }),
            "include" => {
                for pattern in words(&value) {
                    for included in expand_include(&pattern, ssh_dir) {
                        // A missing or unreadable include is skipped, as OpenSSH does.
                        match read_file(&included, ssh_dir, depth + 1, files, blocks) {
                            Err(Error::Io(error))
                                if matches!(
                                    error.kind(),
                                    std::io::ErrorKind::NotFound
                                        | std::io::ErrorKind::PermissionDenied
                                ) => {}
                            other => other?,
                        }
                    }
                }
            }
            _ => {
                if let Some(block) = blocks.last_mut() {
                    block.settings.push((keyword, value));
                }
            }
        }
    }
    Ok(())
}

/// `Keyword value` or `Keyword=value`, lowercased keyword; comments and blanks are `None`.
fn split_line(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let split = line.find(|c: char| c.is_whitespace() || c == '=')?;
    let keyword = line[..split].to_ascii_lowercase();
    let value = line[split..]
        .trim_start_matches(|c: char| c.is_whitespace())
        .trim_start_matches('=')
        .trim()
        .to_owned();
    Some((keyword, value))
}

/// Whitespace-separated words, with double quotes grouping.
fn words(value: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut is_quoted = false;
    for character in value.chars() {
        match character {
            '"' => is_quoted = !is_quoted,
            c if c.is_whitespace() && !is_quoted => {
                if !current.is_empty() {
                    words.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

fn expand_include(pattern: &str, ssh_dir: &Path) -> Vec<PathBuf> {
    let path = if let Some(rest) = pattern.strip_prefix("~/") {
        ssh_dir.parent().unwrap_or(ssh_dir).join(rest)
    } else if Path::new(pattern).is_absolute() {
        PathBuf::from(pattern)
    } else {
        ssh_dir.join(pattern)
    };
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return Vec::new();
    };
    if !name.contains(['*', '?']) {
        return vec![path];
    }
    let Some(dir) = path.parent() else {
        return Vec::new();
    };
    let Ok(listing) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut matches: Vec<PathBuf> = listing
        .filter_map(Result::ok)
        .filter_map(|item| {
            let file = item.file_name().into_string().ok()?;
            crate::transfer::glob_matches(name, &file).then(|| dir.join(file))
        })
        .collect();
    matches.sort();
    matches.truncate(MAX_FILES);
    matches
}

fn resolve(alias: &str, blocks: &[Block], home: &Path, local_user: &str) -> ConfigHost {
    let mut host_name = None;
    let mut user = None;
    let mut port = None;
    let mut proxy_jump = None;
    let mut identities = Vec::new();
    for block in blocks
        .iter()
        .filter(|block| !block.is_match && applies(block, alias))
    {
        for (keyword, value) in &block.settings {
            let first = words(value).into_iter().next().unwrap_or_default();
            match keyword.as_str() {
                "hostname" if host_name.is_none() => host_name = Some(first),
                "user" if user.is_none() => user = Some(first),
                "port" if port.is_none() => port = first.parse::<u16>().ok(),
                "proxyjump" if proxy_jump.is_none() => proxy_jump = Some(first),
                "identityfile" => identities.push(first),
                _ => {}
            }
        }
    }
    let host = host_name.map_or_else(|| alias.to_owned(), |name| name.replace("%h", alias));
    let remote_user = user.clone().unwrap_or_else(|| local_user.to_owned());
    let identity_files = identities
        .into_iter()
        .map(|file| expand_identity(&file, home, local_user, &host, &remote_user))
        .collect();
    ConfigHost {
        alias: alias.to_owned(),
        host,
        port: port.unwrap_or(22),
        user,
        identity_files,
        proxy_jump: proxy_jump.filter(|value| !value.eq_ignore_ascii_case("none")),
    }
}

fn applies(block: &Block, alias: &str) -> bool {
    let mut is_match = false;
    for pattern in &block.patterns {
        if let Some(negated) = pattern.strip_prefix('!') {
            if crate::transfer::glob_matches(negated, alias) {
                return false;
            }
        } else if crate::transfer::glob_matches(pattern, alias) {
            is_match = true;
        }
    }
    is_match
}

fn expand_identity(
    file: &str,
    home: &Path,
    local_user: &str,
    host: &str,
    remote_user: &str,
) -> PathBuf {
    let home_text = home.to_string_lossy();
    let mut expanded = String::new();
    let mut characters = file.chars().peekable();
    while let Some(character) = characters.next() {
        if character != '%' {
            expanded.push(character);
            continue;
        }
        match characters.next() {
            Some('d') => expanded.push_str(&home_text),
            Some('u') => expanded.push_str(local_user),
            Some('h') => expanded.push_str(host),
            Some('r') => expanded.push_str(remote_user),
            Some('%') => expanded.push('%'),
            Some(other) => {
                expanded.push('%');
                expanded.push(other);
            }
            None => expanded.push('%'),
        }
    }
    if let Some(rest) = expanded.strip_prefix("~/") {
        return home.join(rest);
    }
    let path = PathBuf::from(&expanded);
    if path.is_absolute() {
        path
    } else {
        home.join(".ssh").join(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_hosts_with_defaults_includes_and_skips_patterns() {
        let home = tempfile::tempdir().unwrap();
        let ssh = home.path().join(".ssh");
        std::fs::create_dir_all(ssh.join("conf.d")).unwrap();
        std::fs::write(
            ssh.join("config"),
            "Include conf.d/*.conf\n\
             Host web web-alias\n  HostName 10.0.0.5\n  User deploy\n  IdentityFile ~/.ssh/id_web\n\
             Host *.internal !bad\n  User nobody\n\
             Match host foo\n  User matched\n\
             Host bastion\n  HostName=bastion.example.com\n  Port 2222\n  ProxyJump none\n\
             Host *\n  User fallback\n  IdentityFile %d/.ssh/id_%r@%h\n",
        )
        .unwrap();
        std::fs::write(
            ssh.join("conf.d/a.conf"),
            "Host db\n  HostName db.%h.lan\n  ProxyJump bastion\n",
        )
        .unwrap();
        let hosts = read_config(home.path()).unwrap();
        let aliases: Vec<&str> = hosts.iter().map(|host| host.alias.as_str()).collect();
        assert_eq!(aliases, ["db", "web", "web-alias", "bastion"]);
        let db = &hosts[0];
        assert_eq!(db.host, "db.db.lan");
        assert_eq!(db.proxy_jump.as_deref(), Some("bastion"));
        assert_eq!(db.user.as_deref(), Some("fallback"));
        let web = &hosts[1];
        assert_eq!(
            (web.host.as_str(), web.port, web.user.as_deref()),
            ("10.0.0.5", 22, Some("deploy"))
        );
        assert_eq!(web.identity_files[0], home.path().join(".ssh/id_web"));
        assert_eq!(
            web.identity_files[1],
            home.path().join(".ssh/id_deploy@10.0.0.5")
        );
        let bastion = &hosts[3];
        assert_eq!((bastion.port, bastion.proxy_jump.clone()), (2222, None));
    }

    #[test]
    fn missing_config_is_empty_and_include_loops_stop() {
        let home = tempfile::tempdir().unwrap();
        assert!(read_config(home.path()).unwrap().is_empty());
        let ssh = home.path().join(".ssh");
        std::fs::create_dir_all(&ssh).unwrap();
        std::fs::write(ssh.join("config"), "Include config\nHost a\n").unwrap();
        assert!(read_config(home.path()).is_err());
    }
}
