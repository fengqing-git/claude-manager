//! Exclude patterns for sync: `*` (within a name), `?`, `**` (any number of folders) and a
//! trailing `/` for folders only. A pattern without `/` matches a name at any depth; one
//! with `/` matches the whole path from the root.

const MAX_PATTERN: usize = 1024;

#[derive(Debug, Clone)]
pub(crate) struct Excludes {
    patterns: Vec<Pattern>,
}

#[derive(Debug, Clone)]
struct Pattern {
    segments: Vec<String>,
    is_anchored: bool,
    is_folder_only: bool,
}

impl Excludes {
    pub(crate) fn new(patterns: &[String]) -> Self {
        let patterns = patterns
            .iter()
            .filter(|pattern| !pattern.is_empty() && pattern.len() <= MAX_PATTERN)
            .map(|pattern| {
                let is_folder_only = pattern.ends_with('/');
                let trimmed = pattern.trim_end_matches('/').trim_start_matches("./");
                let is_anchored = trimmed.contains('/');
                Pattern {
                    segments: trimmed
                        .trim_start_matches('/')
                        .split('/')
                        .filter(|segment| !segment.is_empty())
                        .map(str::to_owned)
                        .collect(),
                    is_anchored,
                    is_folder_only,
                }
            })
            .filter(|pattern| !pattern.segments.is_empty())
            .collect();
        Self { patterns }
    }

    /// Whether `path` (relative, `/`-separated) is excluded, itself or through a parent
    /// folder.
    pub(crate) fn excludes(&self, path: &str, is_folder: bool) -> bool {
        if self.patterns.is_empty() {
            return false;
        }
        let parts: Vec<&str> = path.split('/').collect();
        (1..=parts.len()).any(|end| {
            let is_this_folder = end < parts.len() || is_folder;
            self.patterns
                .iter()
                .any(|pattern| pattern.matches(&parts[..end], is_this_folder))
        })
    }
}

impl Pattern {
    fn matches(&self, parts: &[&str], is_folder: bool) -> bool {
        if self.is_folder_only && !is_folder {
            return false;
        }
        if self.is_anchored {
            let segments: Vec<&str> = self.segments.iter().map(String::as_str).collect();
            return match_segments(&segments, parts);
        }
        parts
            .last()
            .is_some_and(|name| match_name(self.segments[0].as_bytes(), name.as_bytes()))
    }
}

fn match_segments(pattern: &[&str], parts: &[&str]) -> bool {
    match pattern.split_first() {
        None => parts.is_empty(),
        Some((&"**", rest)) => (0..=parts.len()).any(|skip| match_segments(rest, &parts[skip..])),
        Some((first, rest)) => parts.split_first().is_some_and(|(part, others)| {
            match_name(first.as_bytes(), part.as_bytes()) && match_segments(rest, others)
        }),
    }
}

/// Whether `name` matches `pattern` (`*` and `?`).
pub(crate) fn glob_matches(pattern: &str, name: &str) -> bool {
    match_name(pattern.as_bytes(), name.as_bytes())
}

/// `*` and `?` within one name, iteratively (no exponential backtracking).
fn match_name(pattern: &[u8], name: &[u8]) -> bool {
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if p < pattern.len() && (pattern[p] == b'?' || pattern[p] == name[n]) {
            p += 1;
            n += 1;
        } else if p < pattern.len() && pattern[p] == b'*' {
            star = Some((p, n));
            p += 1;
        } else if let Some((star_p, star_n)) = star {
            p = star_p + 1;
            n = star_n + 1;
            star = Some((star_p, star_n + 1));
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == b'*' {
        p += 1;
    }
    p == pattern.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn excludes(patterns: &[&str]) -> Excludes {
        Excludes::new(&patterns.iter().map(|p| (*p).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn names_match_at_any_depth() {
        let set = excludes(&["*.log", "node_modules/"]);
        assert!(set.excludes("a.log", false));
        assert!(set.excludes("x/y/a.log", false));
        assert!(!set.excludes("a.logx", false));
        assert!(set.excludes("web/node_modules", true));
        assert!(set.excludes("web/node_modules/pkg/index.js", false));
        assert!(
            !set.excludes("web/node_modules", false),
            "folder-only pattern"
        );
    }

    #[test]
    fn anchored_patterns_and_double_star() {
        let set = excludes(&["build/*.o", "docs/**/draft?.md"]);
        assert!(set.excludes("build/a.o", false));
        assert!(!set.excludes("src/build/a.o", false));
        assert!(set.excludes("docs/draft1.md", false));
        assert!(set.excludes("docs/a/b/draft2.md", false));
        assert!(!set.excludes("docs/a/draft10.md", false));
    }

    #[test]
    fn star_matching_does_not_blow_up() {
        assert!(!match_name(b"*a*a*a*a*a*a*a*a*b", &[b'a'; 64]));
        assert!(match_name(b"*", b""));
        assert!(match_name(b"a*b?c", b"aXXbYc"));
    }
}
