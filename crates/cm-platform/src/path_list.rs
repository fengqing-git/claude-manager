//! `PATH`-style lists as Windows keeps them, searching them for commands, and the names of
//! the terminal commands' files. Plain text handling, so that it is tested on every platform.

mod names;

#[cfg_attr(not(windows), allow(unused_imports))]
pub(crate) use names::{NEW, RETIRED, command_name, install_location, is_leftover, temporary_name};

/// The longest value an environment variable can hold, in UTF-16 units.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const MAX_VARIABLE_LEN: usize = 32767;
/// What Windows searches when `PATHEXT` names nothing usable.
const DEFAULT_EXTENSIONS: &str = ".COM;.EXE;.BAT;.CMD";
const MAX_NAME_LEN: usize = 64;

/// The folder `entry` names, as a command search reads it: without surrounding whitespace or
/// double quotes.
pub(crate) fn unquoted(entry: &str) -> &str {
    let entry = entry.trim();
    entry
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .unwrap_or(entry)
}

/// `entry` in the form two entries naming the same folder share: unquoted, with `\` for every
/// separator, without trailing separators, and in ASCII lowercase.
pub(crate) fn comparable(entry: &str) -> String {
    unquoted(entry)
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

/// `dir` spelled as a `PATH` entry: without trailing separators, except for a drive's root.
pub(crate) fn entry_for(dir: &str) -> String {
    let trimmed = dir.trim_end_matches(['\\', '/']);
    if trimmed.is_empty() {
        dir.to_owned()
    } else if trimmed.len() == 2 && trimmed.ends_with(':') {
        format!("{trimmed}\\")
    } else {
        trimmed.to_owned()
    }
}

/// Whether `entry` can go into a `PATH` value as it is: a single entry that every program
/// reads the same way and that no variable expansion changes.
pub(crate) fn is_plain_entry(entry: &str) -> bool {
    !entry.is_empty()
        && entry.trim() == entry
        && !entry
            .chars()
            .any(|character| character.is_control() || matches!(character, ';' | '"' | '%'))
}

/// `value` with `entry` as its last entry, or `None` when an entry naming the same folder is
/// there already. `expand` turns an entry into what it means, as variables are expanded. A
/// value ending with `;` keeps ending with one, so removing the entry restores it exactly.
pub(crate) fn with_entry(
    value: &str,
    entry: &str,
    expand: impl Fn(&str) -> String,
) -> Option<String> {
    let wanted = comparable(&expand(entry));
    if wanted.is_empty()
        || value
            .split(';')
            .any(|existing| comparable(&expand(existing)) == wanted)
    {
        return None;
    }
    Some(if value.is_empty() {
        entry.to_owned()
    } else if let Some(rest) = value.strip_suffix(';') {
        format!("{rest};{entry};")
    } else {
        format!("{value};{entry}")
    })
}

/// `value` without every entry naming the same folder as `entry`, every other entry kept as
/// it was; `None` when there is none.
pub(crate) fn without_entry(
    value: &str,
    entry: &str,
    expand: impl Fn(&str) -> String,
) -> Option<String> {
    let unwanted = comparable(&expand(entry));
    if unwanted.is_empty() {
        return None;
    }
    let entries: Vec<&str> = value.split(';').collect();
    let kept: Vec<&str> = entries
        .iter()
        .copied()
        .filter(|existing| comparable(&expand(existing)) != unwanted)
        .collect();
    (kept.len() != entries.len()).then(|| kept.join(";"))
}

/// The folders a command search goes through, in order.
pub(crate) fn search_dirs(value: &str) -> impl Iterator<Item = &str> {
    value
        .split(';')
        .map(unquoted)
        .filter(|entry| !entry.is_empty())
}

/// The extensions a command search tries, in lowercase, from a `PATHEXT` value; the Windows
/// default when it names none.
pub(crate) fn extensions(value: Option<&str>) -> Vec<String> {
    let parse = |value: &str| -> Vec<String> {
        value
            .split(';')
            .map(str::trim)
            .filter(|extension| {
                extension.len() > 1
                    && extension.starts_with('.')
                    && !extension[1..].contains(['.', '\\', '/', ':', '*', '?', '"'])
            })
            .map(str::to_ascii_lowercase)
            .collect()
    };
    let found = parse(value.unwrap_or_default());
    if found.is_empty() {
        parse(DEFAULT_EXTENSIONS)
    } else {
        found
    }
}

/// Every file that `name` can run, folder by folder and, within a folder, extension by
/// extension, as `exists` finds them.
pub(crate) fn find_command(
    dirs: &[String],
    extensions: &[String],
    name: &str,
    mut exists: impl FnMut(&str) -> bool,
) -> Vec<String> {
    let mut found = Vec::new();
    for dir in dirs {
        let dir = dir.trim_end_matches(['\\', '/']);
        if dir.is_empty() {
            continue;
        }
        for extension in extensions {
            let candidate = format!("{dir}\\{name}{extension}");
            if exists(&candidate) {
                found.push(candidate);
            }
        }
    }
    found
}

/// Whether `name` is a plain command name to search for: 1–64 characters of
/// `[A-Za-z0-9_-]`.
pub(crate) fn is_command_name(name: &str) -> bool {
    (1..=MAX_NAME_LEN).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn as_is(entry: &str) -> String {
        entry.to_owned()
    }

    fn expand_profile(entry: &str) -> String {
        entry.replace("%USERPROFILE%", r"C:\Users\Alice")
    }

    const BIN: &str = r"C:\Users\Alice\.local\bin";

    #[test]
    fn compares_entries_by_the_folder_they_name() {
        for same in [
            r"C:\Users\Alice\.local\bin",
            r"c:\users\alice\.local\bin\",
            r"C:/Users/Alice/.local/bin/",
            r#" "C:\Users\Alice\.local\bin" "#,
            "C:\\Users\\Alice\\.local\\bin\\\\",
        ] {
            assert_eq!(comparable(same), comparable(BIN), "{same:?}");
        }
        for other in [
            r"C:\Users\Alice\.local\bin2",
            r"C:\Users\Alice\.local",
            r"D:\Users\Alice\.local\bin",
            "",
        ] {
            assert_ne!(comparable(other), comparable(BIN), "{other:?}");
        }
        assert_eq!(unquoted(r#""C:\Program Files\x""#), r"C:\Program Files\x");
        assert_eq!(unquoted("\""), "\"");
        assert_eq!(unquoted("  "), "");
    }

    #[test]
    fn appends_the_entry_last_unless_it_is_there() {
        let cases = [
            ("", BIN.to_owned()),
            (r"C:\a", format!(r"C:\a;{BIN}")),
            (r"C:\a;C:\b", format!(r"C:\a;C:\b;{BIN}")),
            (r"C:\a;", format!(r"C:\a;{BIN};")),
            (";", format!(";{BIN};")),
            (r"C:\a;;C:\b", format!(r"C:\a;;C:\b;{BIN}")),
        ];
        for (value, expected) in cases {
            assert_eq!(with_entry(value, BIN, as_is).as_deref(), Some(&*expected));
        }
        for present in [
            BIN.to_owned(),
            format!(r"{BIN}\;C:\a"),
            r"C:\a;c:\users\alice\.local\BIN".to_owned(),
            r"C:\a;%USERPROFILE%\.local\bin".to_owned(),
        ] {
            assert_eq!(with_entry(&present, BIN, expand_profile), None, "{present}");
        }
        assert!(
            with_entry(r"%USERPROFILE%\.local\bin", BIN, as_is).is_some(),
            "variables count only where the value's type expands them"
        );
        assert_eq!(with_entry(r"C:\a", "", as_is), None);
        assert_eq!(with_entry(r"C:\a", r"\", as_is), None);
    }

    #[test]
    fn removing_after_adding_restores_the_value_exactly() {
        for original in [
            "",
            ";",
            r"C:\a",
            r"C:\a;",
            r"C:\a;;C:\b",
            r"%SystemRoot%\system32; C:\with space ;;",
            "C:\\caf\u{e9};\"D:\\quoted;dir\"",
        ] {
            let added = with_entry(original, BIN, as_is).unwrap();
            assert_eq!(with_entry(&added, BIN, as_is), None, "adding twice");
            assert_eq!(
                without_entry(&added, BIN, as_is).as_deref(),
                Some(original),
                "{added:?}"
            );
        }
    }

    #[test]
    fn removes_every_entry_naming_the_folder_and_nothing_else() {
        let value = format!(r"{BIN};C:\a;;c:\users\alice\.local\bin\;C:\b;{BIN}2");
        assert_eq!(
            without_entry(&value, BIN, as_is).as_deref(),
            Some(&*format!(r"C:\a;;C:\b;{BIN}2"))
        );
        assert_eq!(
            without_entry(r"C:\a;%USERPROFILE%\.local\bin", BIN, expand_profile).as_deref(),
            Some(r"C:\a")
        );
        assert_eq!(without_entry(BIN, BIN, as_is).as_deref(), Some(""));
        assert_eq!(
            without_entry(&format!("{BIN};"), BIN, as_is).as_deref(),
            Some("")
        );
        assert_eq!(without_entry(r"C:\a;C:\b", BIN, as_is), None);
        assert_eq!(without_entry("", BIN, as_is), None);
        assert_eq!(without_entry(r"C:\a;;", "", as_is), None);
    }

    #[test]
    fn spells_folders_as_plain_entries() {
        assert_eq!(entry_for(r"C:\Users\Alice\.local\bin\"), BIN);
        assert_eq!(entry_for(BIN), BIN);
        assert_eq!(entry_for(r"D:\"), r"D:\");
        assert_eq!(entry_for(r"D:\\"), r"D:\");
        assert_eq!(entry_for(r"\"), r"\");
        assert!(is_plain_entry(BIN));
        assert!(is_plain_entry(r"D:\Program Files (x86)\tools"));
        for odd in [
            "",
            r" C:\a",
            r"C:\a ",
            r"C:\a;b",
            r#"C:\"a""#,
            r"C:\100%\bin",
            "C:\\a\nb",
        ] {
            assert!(!is_plain_entry(odd), "{odd:?}");
        }
    }

    #[test]
    fn searches_folders_in_order_then_extensions_in_order() {
        let dirs: Vec<String> = search_dirs(r#"C:\one;;"C:\two\"; D:\ ;"#)
            .map(str::to_owned)
            .collect();
        assert_eq!(dirs, [r"C:\one", r"C:\two\", r"D:\"]);
        let extensions = extensions(Some(".COM;.EXE;.BAT"));
        let files = [
            r"C:\two\claude1.bat",
            r"C:\one\claude1.exe",
            r"D:\claude1.com",
            r"C:\one\cm.exe",
        ];
        let found = find_command(&dirs, &extensions, "claude1", |path| files.contains(&path));
        assert_eq!(
            found,
            [
                r"C:\one\claude1.exe",
                r"C:\two\claude1.bat",
                r"D:\claude1.com"
            ]
        );
        assert_eq!(
            find_command(&dirs, &extensions, "claude2", |_| true).len(),
            9
        );
        assert!(find_command(&dirs, &extensions, "claude2", |_| false).is_empty());
        assert!(find_command(&[String::new(), r"\".into()], &extensions, "x", |_| true).is_empty());
    }

    #[test]
    fn reads_pathext_or_falls_back_to_the_default() {
        assert_eq!(
            extensions(Some(" .COM; .exe;;.Bat;.CMD;.VBS;.JS;.WS;.MSC ")),
            [".com", ".exe", ".bat", ".cmd", ".vbs", ".js", ".ws", ".msc"]
        );
        let default = [".com", ".exe", ".bat", ".cmd"];
        assert_eq!(extensions(None), default);
        assert_eq!(extensions(Some("")), default);
        assert_eq!(extensions(Some("exe;.;..x;.a\\b")), default);
    }

    #[test]
    fn accepts_only_plain_command_names() {
        for name in ["cm", "claude-manager", "claude12", "a_b", "X", "-x"] {
            assert!(is_command_name(name), "{name:?}");
        }
        for name in ["", "a b", "a.b", "$(x)", "a;b", "a\\b", "caf\u{e9}"] {
            assert!(!is_command_name(name), "{name:?}");
        }
        assert!(is_command_name(&"x".repeat(64)));
        assert!(!is_command_name(&"x".repeat(65)));
    }
}
