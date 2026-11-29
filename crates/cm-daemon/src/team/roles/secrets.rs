//! Lines that look like a secret, left out of whatever members share with the team: handoff
//! packs, checkpoints, `team_status` and the activity feed (`docs/role-teams.md`〈安全〉). The
//! check of one line is the shared one (`crate::teams::secrets`); this adds whole private-key
//! blocks, whose body lines look like nothing by themselves.

/// Whether one line looks like it holds a secret, or starts or ends a private key.
pub(in crate::team) fn is_secret_line(line: &str) -> bool {
    is_key_edge(line) || crate::teams::secrets::is_secret_line(line)
}

/// `text` without the lines that look like a secret (whole private key blocks included), and
/// the 1-based numbers of the lines left out.
pub(in crate::team) fn strip(text: &str) -> (String, Vec<usize>) {
    let mut kept: Vec<&str> = Vec::new();
    let mut removed = Vec::new();
    let mut in_key = false;
    for (index, line) in text.split('\n').enumerate() {
        let is_removed = in_key || is_key_begin(line) || is_secret_line(line);
        if in_key || is_key_begin(line) {
            in_key = !is_key_end(line);
        }
        if is_removed {
            removed.push(index + 1);
        } else {
            kept.push(line);
        }
    }
    (kept.join("\n"), removed)
}

fn is_key_begin(line: &str) -> bool {
    line.contains("-----BEGIN ") && line.contains("PRIVATE KEY")
}

fn is_key_end(line: &str) -> bool {
    line.contains("-----END ") && line.contains("PRIVATE KEY")
}

fn is_key_edge(line: &str) -> bool {
    is_key_begin(line) || is_key_end(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_edges_and_the_shared_check_are_secrets() {
        for line in [
            "-----BEGIN OPENSSH PRIVATE KEY-----",
            "-----END RSA PRIVATE KEY-----",
            "token ghp_abcdefghijklmnopqrstuvwxyz0123456789",
            "password=hunter2",
        ] {
            assert!(is_secret_line(line), "{line}");
        }
        assert!(!is_secret_line(
            "Added the password field to the sign-in form"
        ));
    }

    #[test]
    fn strip_leaves_out_secret_lines_and_whole_key_blocks() {
        let text = "Step one done\nGITHUB_TOKEN=ghp_abcdefghijklmnopqrstuvwxyz0123456789\n\
                    -----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA\nabc\n\
                    -----END RSA PRIVATE KEY-----\nStep two next";
        let (kept, removed) = strip(text);
        assert_eq!(kept, "Step one done\nStep two next");
        assert_eq!(removed, [2, 3, 4, 5, 6]);
        let (kept, removed) = strip("-----BEGIN PRIVATE KEY-----\nMIIE\nrest");
        assert_eq!(kept, "");
        assert_eq!(removed, [1, 2, 3], "an unended block runs to the end");
        assert_eq!(strip("plain\ntext"), ("plain\ntext".to_owned(), Vec::new()));
    }
}
