//! `precompile`: compiles a plugin's component into the `.cwasm` that `run` loads, inside the
//! sandbox, and checks that every import can be answered. A `.cwasm` that this host already made
//! from the same component is kept as it is, so this is cheap to call before every start.
//!
//! On success it prints one line of JSON: `{"compiled": bool, "engine", "source", "size"}`.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::{Exit, alloc, cache, code, engine, imports, link};

/// The largest component compiled; plugins are about 0.1–2 MB, official ones larger.
const MAX_COMPONENT: u64 = 256 << 20;
/// Cranelift's own memory while it compiles.
const COMPILER_HEAP: usize = 4 << 30;

#[derive(Debug)]
pub(crate) struct Options {
    pub(crate) component: PathBuf,
    pub(crate) out: PathBuf,
    #[cfg(windows)]
    pub(crate) sandboxed: Option<Vec<usize>>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Summary {
    /// False when `out` already held this component, compiled by this host.
    pub(crate) compiled: bool,
    pub(crate) engine: String,
    /// SHA-256 of the component.
    pub(crate) source: String,
    /// Bytes of the `.cwasm`.
    pub(crate) size: u64,
}

pub(crate) fn main(options: &Options) -> Exit {
    #[cfg(windows)]
    if options.sandboxed.is_none() {
        return crate::sandbox::windows::launch_precompile(options);
    }
    match precompile(options) {
        Ok(summary) => {
            println!("{}", serde_json::to_string(&summary).unwrap_or_default());
            Exit::Done
        }
        Err(error) => {
            eprintln!("cm-plugin-host: {error}");
            Exit::Failed
        }
    }
}

fn precompile(options: &Options) -> wasmtime::Result<Summary> {
    #[cfg(windows)]
    if let Some(handles) = &options.sandboxed {
        return sandboxed(handles);
    }
    let engine = engine::new()?;
    let fingerprint = engine::fingerprint(&engine);
    let wasm = read_limited(&options.component, MAX_COMPONENT)?;
    let source = cache::sha256(&wasm);
    if let Some(size) = up_to_date(&options.out, &fingerprint, &source) {
        return Ok(Summary {
            compiled: false,
            engine: fingerprint,
            source,
            size,
        });
    }
    let out = canonical_out(&options.out)?;
    let partial = partial_path(&out)?;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial)?;
    let written = (|| -> wasmtime::Result<u64> {
        crate::sandbox::enter_precompile(&partial, &out)?;
        let sealed = compile(&engine, &fingerprint, &source, &wasm)?;
        file.write_all(&sealed)?;
        file.sync_all()?;
        std::fs::rename(&partial, &out)?;
        Ok(sealed.len() as u64)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    Ok(Summary {
        compiled: true,
        engine: fingerprint,
        source,
        size: written?,
    })
}

/// The launcher's copy: the component and the output come as handles.
#[cfg(windows)]
fn sandboxed(handles: &[usize]) -> wasmtime::Result<Summary> {
    use crate::sandbox::windows;
    windows::inside()?;
    let [input, output] = handles else {
        wasmtime::bail!("the launcher passes two handles");
    };
    let engine = engine::new()?;
    let fingerprint = engine::fingerprint(&engine);
    let wasm = windows::read_inherited(*input, MAX_COMPONENT)?;
    let source = cache::sha256(&wasm);
    let sealed = compile(&engine, &fingerprint, &source, &wasm)?;
    windows::write_inherited(*output, &sealed)?;
    Ok(Summary {
        compiled: true,
        engine: fingerprint,
        source,
        size: sealed.len() as u64,
    })
}

/// The summary when `out` already holds the component, compiled by this host.
#[cfg(windows)]
pub(crate) fn unchanged(options: &Options) -> wasmtime::Result<Option<Summary>> {
    let engine = engine::new()?;
    let fingerprint = engine::fingerprint(&engine);
    let wasm = read_limited(&options.component, MAX_COMPONENT)?;
    let source = cache::sha256(&wasm);
    Ok(
        up_to_date(&options.out, &fingerprint, &source).map(|size| Summary {
            compiled: false,
            engine: fingerprint,
            source,
            size,
        }),
    )
}

/// The sealed `.cwasm` of `wasm`, once it is known to load and link.
pub(crate) fn compile(
    engine: &wasmtime::Engine,
    fingerprint: &str,
    source: &str,
    wasm: &[u8],
) -> wasmtime::Result<Vec<u8>> {
    alloc::cap(alloc::used().saturating_add(COMPILER_HEAP));
    let compiled = engine.precompile_component(wasm)?;
    let component = code::load(engine, &compiled)?;
    imports::check(engine, &component)?;
    link::check(engine, &component)?;
    Ok(cache::seal(fingerprint, source, &compiled))
}

/// The size of `out` if it is this host's compilation of the component `source`.
pub(crate) fn up_to_date(out: &Path, fingerprint: &str, source: &str) -> Option<u64> {
    let existing = read_limited(out, crate::run::MAX_COMPILED).ok()?;
    let opened = cache::open(fingerprint, &existing).ok()?;
    (opened.source == source).then_some(existing.len() as u64)
}

/// `out` with its folder resolved, as the sandbox sees it.
fn canonical_out(out: &Path) -> std::io::Result<PathBuf> {
    let name = out
        .file_name()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "no file name"))?;
    let folder = match out.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.canonicalize()?,
        _ => std::env::current_dir()?,
    };
    Ok(folder.join(name))
}

/// `<out>.<pid>.partial`, beside `out`.
pub(crate) fn partial_path(out: &Path) -> std::io::Result<PathBuf> {
    let out = canonical_out(out)?;
    let mut partial = out.as_os_str().to_os_string();
    partial.push(format!(".{}.partial", std::process::id()));
    Ok(PathBuf::from(partial))
}

fn read_limited(path: &Path, limit: u64) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("{} is larger than {limit} bytes", path.display()),
        ));
    }
    Ok(bytes)
}
