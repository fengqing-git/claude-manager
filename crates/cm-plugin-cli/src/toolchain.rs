//! The tools a plugin is built with, at the versions the SDK pins: this is the one place they
//! are named. cm-plugin installs nothing; when a tool is missing it says how to install it.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::process::{Run, Runner, find};

/// The Rust toolchain: `wasm32-wasip3` needs 1.100 or later.
pub const RUST: &str = "1.100.1";
pub const WASM_TARGET: &str = "wasm32-wasip3";
/// Node.js at least this major version.
pub const MIN_NODE: u32 = 20;
/// npm at least this major version: lockfiles of version 2 and 3.
pub const MIN_NPM: u32 = 7;

/// A tool a TypeScript plugin builds with, from its own lockfile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NpmTool {
    pub name: &'static str,
    pub version: &'static str,
    /// What the lockfile must say the package is, so that the name cannot stand for another one.
    pub integrity: &'static str,
}

impl NpmTool {
    /// Where npm downloads the package from.
    pub fn tarball(&self) -> String {
        let base = self.name.rsplit('/').next().unwrap_or(self.name);
        format!(
            "https://registry.npmjs.org/{}/-/{base}-{}.tgz",
            self.name, self.version
        )
    }
}

pub const TYPESCRIPT: NpmTool = NpmTool {
    name: "typescript",
    version: "7.0.2",
    integrity: "sha512-8FYau96o3NKOhbjKi/qNvG/W5jhzxkbdm5sj9AbZ/5T5sWqn3hJgLfGx27sRKZWTvyzCP8dLRBTf5tBTSRVUNA==",
};
pub const JCO: NpmTool = NpmTool {
    name: "@bytecodealliance/jco",
    version: "1.43.0",
    integrity: "sha512-tx296CilxHBbdnMhfJ947FA4b28mG/G6drM6HsiAAGiI+cbmmDJ41EFV8dj0bwDZ/mLtE3vVS81pQNB21nhdVg==",
};
/// The QuickJS engine jco builds a component with.
pub const COMPONENTIZE_QJS: NpmTool = NpmTool {
    name: "componentize-qjs",
    version: "0.5.0",
    integrity: "sha512-vsuvlO1XZ+BwpaBXmwBBkrqY3eCXONG57cMn8EVJJ3o5R8yjnfMfbgtEMq8RaA4EO0BHVVXtb3ts+1UYaI/qdw==",
};
pub const NPM_TOOLS: [NpmTool; 3] = [TYPESCRIPT, JCO, COMPONENTIZE_QJS];

/// The versions cm-plugin builds with, for reports.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pinned {
    pub rust: &'static str,
    pub target: &'static str,
    pub typescript: &'static str,
    pub jco: &'static str,
    pub componentize_qjs: &'static str,
}

pub const PINNED: Pinned = Pinned {
    rust: RUST,
    target: WASM_TARGET,
    typescript: TYPESCRIPT.version,
    jco: JCO.version,
    componentize_qjs: COMPONENTIZE_QJS.version,
};

/// A tool that is not there, or not at the pinned version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missing {
    /// No `cargo` or `rustc` on `PATH`.
    Rust,
    /// rustup is there but not the pinned toolchain.
    Toolchain,
    /// The toolchain answers with another version.
    RustVersion {
        found: String,
    },
    /// The toolchain has no standard library for the component target.
    Target,
    Node,
    NodeVersion {
        found: String,
    },
    Npm,
    NpmVersion {
        found: String,
    },
    /// A package of the plugin's lockfile is not the pinned tool.
    NpmTool {
        tool: NpmTool,
        found: Option<String>,
    },
}

/// The Rust toolchain as found.
#[derive(Debug, Clone)]
pub struct Rust {
    pub cargo: PathBuf,
    pub rustc: String,
    pub cargo_version: String,
    /// Where the toolchain is, for remapping paths that point into it.
    pub sysroot: PathBuf,
}

/// The environment that makes rustup's proxies run the pinned toolchain and never install one.
pub fn rust_env() -> [(&'static str, &'static str); 2] {
    [("RUSTUP_TOOLCHAIN", RUST), ("RUSTUP_AUTO_INSTALL", "0")]
}

fn rust_run<'a>(program: &'a Path, cwd: &'a Path) -> Run<'a> {
    rust_env()
        .into_iter()
        .fold(Run::new(program, cwd), |run, (key, value)| {
            run.env(key, value)
        })
}

/// Finds the pinned Rust toolchain with the component target.
pub fn rust(runner: &Runner, cwd: &Path) -> Result<Rust, Missing> {
    let cargo = find("cargo").ok_or(Missing::Rust)?;
    let rustc = find("rustc").ok_or(Missing::Rust)?;
    let version = runner
        .run(&rust_run(&rustc, cwd).arg("-vV"))
        .map_err(|_| Missing::Rust)?;
    let text = String::from_utf8_lossy(&version.stdout);
    let release = text
        .lines()
        .find_map(|line| line.strip_prefix("release: "))
        .map(str::trim);
    let release = match release {
        Some(release) if version.success() => release.to_owned(),
        _ if find("rustup").is_some() => return Err(Missing::Toolchain),
        _ => return Err(Missing::Rust),
    };
    if release != RUST {
        return Err(Missing::RustVersion { found: release });
    }
    let print = |what: &str| -> Option<PathBuf> {
        let output = runner
            .run(&rust_run(&rustc, cwd).args(["--print", what, "--target", WASM_TARGET]))
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        (output.success() && !text.is_empty()).then(|| PathBuf::from(text))
    };
    let target_libdir = print("target-libdir").ok_or(Missing::Target)?;
    if !target_libdir.is_dir() {
        return Err(Missing::Target);
    }
    let sysroot = print("sysroot").ok_or(Missing::Target)?;
    let cargo_version = runner
        .run(&rust_run(&cargo, cwd).arg("-V"))
        .ok()
        .filter(|output| output.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .ok_or(Missing::Rust)?;
    Ok(Rust {
        cargo,
        rustc: release,
        cargo_version,
        sysroot,
    })
}

/// Node.js and npm as found.
#[derive(Debug, Clone)]
pub struct Node {
    pub node: PathBuf,
    pub npm: PathBuf,
    pub node_version: String,
    pub npm_version: String,
}

fn major(version: &str) -> Option<u32> {
    version
        .trim()
        .trim_start_matches('v')
        .split('.')
        .next()?
        .parse()
        .ok()
}

/// Finds Node.js and npm of at least the versions above.
pub fn node(runner: &Runner, cwd: &Path) -> Result<Node, Missing> {
    let node = find("node").ok_or(Missing::Node)?;
    let npm = find("npm").ok_or(Missing::Npm)?;
    let version = |program: &Path, missing: Missing| -> Result<String, Missing> {
        let output = runner
            .run(&Run::new(program, cwd).arg("--version"))
            .map_err(|_| missing.clone())?;
        if !output.success() {
            return Err(missing);
        }
        Ok(String::from_utf8_lossy(&output.stdout)
            .trim()
            .trim_start_matches('v')
            .to_owned())
    };
    let node_version = version(&node, Missing::Node)?;
    if major(&node_version).is_none_or(|found| found < MIN_NODE) {
        return Err(Missing::NodeVersion {
            found: node_version,
        });
    }
    let npm_version = version(&npm, Missing::Npm)?;
    if major(&npm_version).is_none_or(|found| found < MIN_NPM) {
        return Err(Missing::NpmVersion { found: npm_version });
    }
    Ok(Node {
        node,
        npm,
        node_version,
        npm_version,
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::Value;

    use super::*;

    fn sdk() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk")
    }

    #[test]
    fn the_pins_are_the_sdks() {
        let toolchain = fs::read_to_string(sdk().join("rust-toolchain.toml")).expect("toolchain");
        assert!(
            toolchain.contains(&format!("channel = \"{RUST}\"")),
            "{toolchain}"
        );
        assert!(toolchain.contains(WASM_TARGET));
        let readme = fs::read_to_string(sdk().join("rust/claude-manager-plugin/README.md"))
            .expect("the Rust SDK's README");
        for command in [
            format!("rustup toolchain install {RUST} --target {WASM_TARGET}"),
            format!("rustup override set {RUST}"),
        ] {
            assert!(readme.contains(&command), "{command}");
        }
        for package in [
            "ts/plugin/package.json",
            "examples/account-activity/package.json",
        ] {
            let json: Value =
                serde_json::from_slice(&fs::read(sdk().join(package)).expect(package))
                    .expect("json");
            assert_eq!(
                json["devDependencies"]["typescript"], TYPESCRIPT.version,
                "{package}"
            );
            assert_eq!(
                json["devDependencies"]["@bytecodealliance/jco"], JCO.version,
                "{package}"
            );
        }
        let lock: Value = serde_json::from_slice(
            &fs::read(sdk().join("examples/account-activity/package-lock.json")).expect("lock"),
        )
        .expect("json");
        for tool in NPM_TOOLS {
            let entry = &lock["packages"][format!("node_modules/{}", tool.name)];
            assert_eq!(entry["version"], tool.version, "{}", tool.name);
            assert_eq!(entry["resolved"], tool.tarball(), "{}", tool.name);
            assert_eq!(entry["integrity"], tool.integrity, "{}", tool.name);
        }
    }

    #[test]
    fn majors() {
        assert_eq!(major("v24.18.0\n"), Some(24));
        assert_eq!(major("11.16.0"), Some(11));
        assert_eq!(major("x"), None);
    }
}
