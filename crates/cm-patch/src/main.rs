//! `cm-patch`: makes and checks `.cmpatch` files for `release.sh` (`docs/release.md`
//! 〈增量更新〉). Not shipped with the app.
//!
//! ```text
//! cm-patch create --platform P --from A --to B --old <bundle> --new <bundle> --out <file>
//! cm-patch apply  --platform P --from A --to B --installed <bundle> --patch <file> --into <bundle>
//! cm-patch check  --platform P --from A --to B --old <bundle> --new <bundle> --patch <file> --into <bundle>
//! cm-patch stage   --platform P --from A --to B --patch <file> --dir <installation> --tag T
//! cm-patch swap    --platform P --from A --to B --patch <file> --dir <installation> --tag T --last a,b
//! cm-patch discard --platform P --from A --to B --patch <file> --dir <installation> --tag T
//! ```
//!
//! `check` applies the patch to `--old` as the app does, into `--into` (which must not exist),
//! and compares the result with `--new`; the result stays for further checks.
//!
//! `stage`, `swap` and `discard` update an installation in place (`cm_patch::inplace`): the
//! Windows setup program ships this tool inside a patch's setup program and runs them. Exit
//! codes: 0 done; 1 failed, the installation as it was; 2 usage; 3 `swap` failed and could not
//! put every file back; 4 `swap` done, some old files go at the next restart.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use cm_patch::inplace::{self, SwapError};
use cm_patch::{Header, PatchError, apply, compare, create};

const USAGE: &str =
    "usage: cm-patch create|apply|check|stage|swap|discard --platform P --from A --to B …";
const BROKEN: u8 = 3;
const AT_RESTART: u8 = 4;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let Some((command, rest)) = arguments.split_first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let options = match options(rest) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("cm-patch: {message}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(command, &options) {
        Ok(Done { output, code }) => {
            println!("{output}");
            ExitCode::from(code)
        }
        Err(Failure::Usage(message)) => {
            eprintln!("cm-patch: {message}\n{USAGE}");
            ExitCode::from(2)
        }
        Err(Failure::Patch(error)) => {
            eprintln!("cm-patch: {error}");
            ExitCode::FAILURE
        }
        Err(Failure::Broken(message)) => {
            eprintln!("cm-patch: {message}");
            ExitCode::from(BROKEN)
        }
    }
}

struct Done {
    output: String,
    code: u8,
}

impl From<String> for Done {
    fn from(output: String) -> Self {
        Self { output, code: 0 }
    }
}

enum Failure {
    Usage(String),
    Patch(PatchError),
    /// A swap that could not put every file back.
    Broken(String),
}

impl From<PatchError> for Failure {
    fn from(error: PatchError) -> Self {
        Self::Patch(error)
    }
}

struct Options(HashMap<String, String>);

impl Options {
    fn text(&self, name: &str) -> Result<&str, Failure> {
        self.0
            .get(name)
            .map(String::as_str)
            .ok_or_else(|| Failure::Usage(format!("--{name} is missing")))
    }

    fn path(&self, name: &str) -> Result<&Path, Failure> {
        self.text(name).map(Path::new)
    }

    fn header(&self) -> Result<Header, Failure> {
        Ok(Header {
            platform: self.text("platform")?.to_owned(),
            from: self.text("from")?.to_owned(),
            to: self.text("to")?.to_owned(),
        })
    }
}

fn options(arguments: &[String]) -> Result<Options, String> {
    let mut found = HashMap::new();
    let mut rest = arguments.iter();
    while let Some(flag) = rest.next() {
        let name = flag
            .strip_prefix("--")
            .filter(|name| !name.is_empty())
            .ok_or_else(|| format!("unexpected argument {flag:?}"))?;
        let value = rest.next().ok_or_else(|| format!("{flag} takes a value"))?;
        if found.insert(name.to_owned(), value.clone()).is_some() {
            return Err(format!("{flag} is given twice"));
        }
    }
    Ok(Options(found))
}

type Command = fn(&Options) -> Result<Done, Failure>;

fn run(command: &str, options: &Options) -> Result<Done, Failure> {
    let (allowed, output): (&[&str], Command) = match command {
        "create" => (&["old", "new", "out"], |options| {
            create_patch(options).map(Done::from)
        }),
        "apply" => (&["installed", "patch", "into"], |options| {
            apply_patch(options).map(Done::from)
        }),
        "check" => (&["old", "new", "patch", "into"], |options| {
            check_patch(options).map(Done::from)
        }),
        "stage" => (&["patch", "dir", "tag"], stage_patch),
        "swap" => (&["patch", "dir", "tag", "last"], swap_patch),
        "discard" => (&["patch", "dir", "tag"], discard_patch),
        _ => return Err(Failure::Usage(format!("unknown command {command:?}"))),
    };
    if let Some(name) = options.0.keys().find(|name| {
        !["platform", "from", "to"].contains(&name.as_str()) && !allowed.contains(&name.as_str())
    }) {
        return Err(Failure::Usage(format!(
            "--{name} does not apply to {command}"
        )));
    }
    output(options)
}

fn create_patch(options: &Options) -> Result<String, Failure> {
    let summary = create(
        options.path("old")?,
        options.path("new")?,
        &options.header()?,
        options.path("out")?,
    )?;
    serde_json::to_string(&summary)
        .map_err(|error| Failure::Usage(format!("could not describe the patch: {error}")))
}

fn apply_patch(options: &Options) -> Result<String, Failure> {
    let applied = apply(
        options.path("patch")?,
        options.path("installed")?,
        options.path("into")?,
        &options.header()?,
    )?;
    Ok(format!(
        "{} files: {} copied, {} decoded",
        applied.files, applied.copied, applied.decoded
    ))
}

fn check_patch(options: &Options) -> Result<String, Failure> {
    let into: PathBuf = options.path("into")?.to_owned();
    let applied = apply(
        options.path("patch")?,
        options.path("old")?,
        &into,
        &options.header()?,
    )?;
    compare(&into, options.path("new")?)?;
    Ok(format!(
        "the patch makes the new bundle: {} files, {} copied, {} decoded",
        applied.files, applied.copied, applied.decoded
    ))
}

fn stage_patch(options: &Options) -> Result<Done, Failure> {
    let staged = inplace::stage(
        options.path("patch")?,
        options.path("dir")?,
        &options.header()?,
        options.text("tag")?,
    )?;
    Ok(Done::from(format!(
        "staged {} files and {} new folders; {} installed files checked as they are",
        staged.written, staged.folders, staged.kept
    )))
}

fn swap_patch(options: &Options) -> Result<Done, Failure> {
    let last: Vec<String> = options
        .text("last")?
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect();
    let swapped = inplace::swap(
        options.path("patch")?,
        options.path("dir")?,
        &options.header()?,
        options.text("tag")?,
        &last,
    )
    .map_err(|error| match error {
        SwapError::Restored(error) => Failure::Patch(error),
        broken @ SwapError::Broken { .. } => Failure::Broken(broken.to_string()),
    })?;
    let mut output = format!(
        "replaced {} files, removed {}",
        swapped.replaced, swapped.removed
    );
    for name in &swapped.at_restart {
        output.push_str(&format!("\nremoves at the next restart: {name}"));
    }
    let code = if swapped.at_restart.is_empty() {
        0
    } else {
        AT_RESTART
    };
    Ok(Done { output, code })
}

fn discard_patch(options: &Options) -> Result<Done, Failure> {
    let removed = inplace::discard(
        options.path("patch")?,
        options.path("dir")?,
        &options.header()?,
        options.text("tag")?,
    )?;
    Ok(Done::from(format!("removed {removed} staged files")))
}
