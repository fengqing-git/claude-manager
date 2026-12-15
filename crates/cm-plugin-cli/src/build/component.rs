//! What a built `plugin.wasm` must be: a component that imports only the plugin API,
//! `wasi:cli` and `wasi:clocks`, the only things the app gives plugins, within the size the
//! store takes.

use std::fs;
use std::path::Path;

use wasmparser::{Encoding, Parser, Payload};

use crate::report::Finding;

/// The largest component, in bytes: the largest package the store takes.
pub const MAX_BYTES: u64 = 50 * 1024 * 1024;
/// What a component may import: package and the start of the version.
const ALLOWED: [(&str, &str); 3] = [
    ("claude-manager:plugin/", "1."),
    ("wasi:cli/", "0.3."),
    ("wasi:clocks/", "0.3."),
];
/// What jco brings in when the bundled code uses a Node.js API, by the module it names: the
/// globals that lead there, and what the SDK has instead. The app gives plugins none of it.
const NODE_MODULES: [(&str, &str, &str); 9] = [
    (
        "node:timers",
        "setTimeout, setInterval, setImmediate",
        "clock.sleep",
    ),
    ("node:console", "console", "log"),
    ("node:http", "fetch, node:http", "http"),
    ("node:https", "fetch, node:https", "http"),
    ("node:fs", "node:fs", "storage"),
    ("node:crypto", "crypto, node:crypto", ""),
    ("node:process", "process, node:process", ""),
    ("node:path", "node:path", ""),
    ("node:os", "node:os", ""),
];
/// The line jco writes above each import it adds to the world it is given.
const JCO_ADDED: &str = "// Added by Jco because bundled source imports ";

/// The names of the component's own imports.
pub fn imports(bytes: &[u8]) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    let mut depth = 0_usize;
    for payload in Parser::new(0).parse_all(bytes) {
        let payload = payload.map_err(|error| error.to_string())?;
        match payload {
            Payload::Version { encoding, .. } if depth == 0 => {
                if encoding != Encoding::Component {
                    return Err("a core module, not a component".to_owned());
                }
            }
            Payload::ModuleSection { .. } | Payload::ComponentSection { .. } => depth += 1,
            Payload::End(_) => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
            Payload::ComponentImportSection(reader) if depth == 0 => {
                for import in reader {
                    let import = import.map_err(|error| error.to_string())?;
                    names.push(import.name.full_name().into_owned());
                }
            }
            _ => {}
        }
    }
    Ok(names)
}

/// Whether the app gives a component what `name` imports.
pub fn is_allowed(name: &str) -> bool {
    ALLOWED.iter().any(|(package, version)| {
        name.strip_prefix(package)
            .and_then(|rest| rest.split_once('@'))
            .is_some_and(|(interface, found)| !interface.is_empty() && found.starts_with(version))
    })
}

/// Everything wrong with `bytes` as a plugin's component.
pub fn check(bytes: &[u8]) -> Vec<Finding> {
    let mut findings = Vec::new();
    let size = bytes.len() as u64;
    if size > MAX_BYTES {
        findings.push(
            Finding::error("component_too_large")
                .arg("bytes", size.to_string())
                .arg("max_bytes", MAX_BYTES.to_string()),
        );
    }
    let names = match imports(bytes) {
        Ok(names) => names,
        Err(error) => {
            findings.push(Finding::error("not_component").arg("error", error));
            return findings;
        }
    };
    for name in names.iter().filter(|name| !is_allowed(name)) {
        findings.push(import_finding(name));
    }
    findings
}

fn import_finding(name: &str) -> Finding {
    if let Some(interface) = name.strip_prefix("jco:node/") {
        let interface = interface.split('@').next().unwrap_or_default();
        return node_finding(&format!("node:{interface}"), name);
    }
    if name.starts_with("wasi:random/") {
        return Finding::error("wasi_random").arg("import", name.to_owned());
    }
    Finding::error("component_import").arg("import", name.to_owned())
}

/// A Node.js API the plugin's code uses, by the module jco names.
fn node_finding(module: &str, import: &str) -> Finding {
    let (global, instead) = NODE_MODULES
        .iter()
        .find(|(known, _, _)| *known == module)
        .map_or((module, ""), |(_, global, instead)| (*global, *instead));
    let mut finding = Finding::error("node_global")
        .arg("module", module.to_owned())
        .arg("global", global.to_owned());
    if !import.is_empty() {
        finding = finding.arg("import", import.to_owned());
    }
    if !instead.is_empty() {
        finding = finding.arg("instead", instead);
    }
    finding
}

/// What jco added to the world in `wit`, its copy of the SDK's, for the Node.js APIs the
/// bundled code uses: each such import, whether or not jco went on to build the component.
pub fn injected(wit: &Path) -> Vec<Finding> {
    let mut files: Vec<_> = fs::read_dir(wit)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "wit"))
        .collect();
    files.sort();
    let mut findings: Vec<Finding> = Vec::new();
    for file in files {
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        for (index, line) in lines.iter().enumerate() {
            let Some(module) = line
                .strip_prefix(JCO_ADDED)
                .map(|rest| rest.trim_end_matches('.'))
            else {
                continue;
            };
            let import = lines
                .get(index + 1)
                .and_then(|next| next.strip_prefix("import "))
                .map_or("", |rest| rest.trim_end_matches(';').trim());
            if !findings
                .iter()
                .any(|known| known.get("module") == Some(module))
            {
                findings.push(node_finding(module, import));
            }
        }
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowed_imports() {
        for name in [
            "claude-manager:plugin/log@1.0.0",
            "claude-manager:plugin/storage@1.2.0",
            "wasi:cli/stdout@0.3.0-rc-2025-09-16",
            "wasi:clocks/monotonic-clock@0.3.0",
        ] {
            assert!(is_allowed(name), "{name}");
        }
        for name in [
            "claude-manager:plugin/log@2.0.0",
            "claude-manager:plugin@1.0.0",
            "wasi:filesystem/types@0.3.0",
            "wasi:cli/stdout@0.2.0",
            "wasi:random/random@0.3.0",
            "jco:node/timers@0.1.0",
        ] {
            assert!(!is_allowed(name), "{name}");
        }
    }

    #[test]
    fn says_what_to_use_instead() {
        let finding = import_finding("jco:node/timers@0.1.0");
        assert_eq!(finding.code, "node_global");
        assert_eq!(finding.get("module"), Some("node:timers"));
        assert_eq!(finding.get("instead"), Some("clock.sleep"));
        let unknown = import_finding("jco:node/zlib@0.1.0");
        assert_eq!(unknown.get("global"), Some("node:zlib"));
        assert_eq!(unknown.get("instead"), None);
        assert_eq!(
            import_finding("wasi:random/random@0.3.0").code,
            "wasi_random"
        );
        assert_eq!(
            import_finding("wasi:sockets/tcp@0.3.0").code,
            "component_import"
        );
    }

    #[test]
    fn finds_what_jco_added_to_the_world() {
        let wit = tempfile::tempdir().expect("temp");
        let world = "package claude-manager:plugin@1.0.0;\n\nworld app {\n  import log;\n  \
            // Added by Jco because bundled source imports node:crypto.\n  \
            import wasi:random/random@0.2.12;\n  \
            // Added by Jco because bundled source imports node:timers.\n  \
            import jco:node/timers@0.1.0;\n  \
            // Added by Jco so the node:timers host can invoke guest callbacks.\n  \
            export jco:node/timers-callbacks@0.1.0;\n  \
            // Added by Jco because bundled source imports node:timers.\n  \
            import jco:node/timers@0.1.0;\n}\n";
        fs::write(wit.path().join("world.wit"), world).expect("world");
        fs::write(wit.path().join("log.wit"), "interface log {}\n").expect("log");
        let found = injected(wit.path());
        let modules: Vec<_> = found.iter().map(|finding| finding.get("module")).collect();
        assert_eq!(modules, [Some("node:crypto"), Some("node:timers")]);
        assert_eq!(found[0].get("import"), Some("wasi:random/random@0.2.12"));
        assert_eq!(found[1].get("instead"), Some("clock.sleep"));
        assert!(injected(&wit.path().join("missing")).is_empty());
    }

    #[test]
    fn core_modules_and_other_bytes_are_not_components() {
        let module = b"\0asm\x01\0\0\0";
        assert_eq!(check(module)[0].code, "not_component");
        assert_eq!(check(b"not wasm")[0].code, "not_component");
        let component = b"\0asm\x0d\0\x01\0";
        assert!(check(component).is_empty());
    }
}
