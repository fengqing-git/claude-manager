//! Everything the public API is made from, apart from the method table itself.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::overrides::{OverrideError, Overrides};
use crate::rust::{SourceError, Sources};
use crate::ts::{self, Declaration, ParseError};

/// What `just gen` writes, from the repository's root.
const DECLARATIONS: &str = "apps/desktop/src/gen/proto";
const OVERRIDES: &str = "crates/cm-api-gen/overrides.toml";
const STATIC_WIT: &str = "crates/cm-api-gen/wit-static";

pub struct Repository {
    /// By their TypeScript names.
    pub declarations: HashMap<String, Declaration>,
    pub sources: Sources,
    pub overrides: Overrides,
    /// The WIT files written by hand: name and text.
    pub wit: Vec<(String, String)>,
}

#[derive(Debug, Error)]
pub enum ReadError {
    #[error("reading {path}")]
    File {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{path} is not what ts-rs writes")]
    Declaration {
        path: PathBuf,
        #[source]
        source: ParseError,
    },
    #[error("reading {OVERRIDES}")]
    Overrides(#[from] toml::de::Error),
    #[error("{OVERRIDES} does not fit the types")]
    Override(#[from] OverrideError),
    #[error("reading the types of the wire")]
    Source(#[from] SourceError),
}

impl Repository {
    pub fn read(root: &Path) -> Result<Self, ReadError> {
        let declarations = declarations(&root.join(DECLARATIONS))?;
        let overrides: Overrides = toml::from_str(&text(&root.join(OVERRIDES))?)?;
        overrides.check(&declarations)?;
        Ok(Self {
            declarations,
            sources: Sources::read(root)?,
            overrides,
            wit: folder(&root.join(STATIC_WIT))?,
        })
    }
}

fn declarations(path: &Path) -> Result<HashMap<String, Declaration>, ReadError> {
    let mut declarations = HashMap::new();
    for (name, text) in folder(path)? {
        // The index only lists the other files.
        if name == "index.ts" {
            continue;
        }
        let declaration = ts::parse(&text).map_err(|source| ReadError::Declaration {
            path: path.join(name),
            source,
        })?;
        declarations.insert(declaration.name.clone(), declaration);
    }
    Ok(declarations)
}

/// The names and texts of a folder's files.
fn folder(path: &Path) -> Result<Vec<(String, String)>, ReadError> {
    let failed = |source| ReadError::File {
        path: path.to_owned(),
        source,
    };
    let mut files = Vec::new();
    for entry in fs::read_dir(path).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        files.push((name, text(&entry.path())?));
    }
    Ok(files)
}

fn text(path: &Path) -> Result<String, ReadError> {
    fs::read_to_string(path).map_err(|source| ReadError::File {
        path: path.to_owned(),
        source,
    })
}
