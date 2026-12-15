//! `just api-gen` and `just api-check`.

use std::fs;
use std::path::PathBuf;

use anyhow::Context;
use clap::Parser;

/// Writes the plugin API made from the daemon's method table
#[derive(Parser)]
struct Arguments {
    /// The repository, which the method table's types are read from
    repository: PathBuf,
    /// Where to write `api/` and `wit/`
    output: PathBuf,
}

fn main() -> anyhow::Result<()> {
    let arguments = Arguments::parse();
    for (path, text) in cm_api_gen::files(&arguments.repository)? {
        let path = arguments.output.join(path);
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).with_context(|| format!("making {}", folder.display()))?;
        }
        fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
    }
    Ok(())
}
