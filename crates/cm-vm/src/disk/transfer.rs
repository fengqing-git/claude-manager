//! Copying what a disk holds, and reading it back to compare.

use std::fs::File;
use std::io;
use std::ops::ControlFlow;

use super::contents::{Contents, ContentsHasher};
use super::ranges::Layout;
use super::reader::{Step, each_run};
use super::target::SparseTarget;

/// Writes what `source` holds to the empty `target` and waits until it is on the disk. Holes
/// stay holes, and blocks of zeros become some. Fails with `InvalidData` when `source` changed
/// meanwhile, as far as its length and its holes show that.
pub fn copy_contents(source: &File, target: &File, step: Step<'_>) -> io::Result<Contents> {
    let mut hasher = ContentsHasher::default();
    let length = copy_runs(source, target, step, |offset, run| hasher.add(offset, run))?;
    Ok(hasher.finish(length))
}

/// [`copy_contents`] for a copy that nobody compares with its source.
pub(super) fn copy_unchecked(source: &File, target: &File) -> io::Result<()> {
    copy_runs(
        source,
        target,
        &mut |_| ControlFlow::Continue(()),
        |_, _| {},
    )?;
    Ok(())
}

/// Reads what `file` holds now. Equal to what [`copy_contents`] returned when it is the same.
pub fn read_contents(file: &File, step: Step<'_>) -> io::Result<Contents> {
    let layout = Layout::of(file)?;
    let mut hasher = ContentsHasher::default();
    each_run(file, &layout, step, |offset, run| {
        hasher.add(offset, run);
        Ok(())
    })?;
    Ok(hasher.finish(layout.length))
}

fn copy_runs(
    source: &File,
    target: &File,
    step: Step<'_>,
    mut seen: impl FnMut(u64, &[u8]),
) -> io::Result<u64> {
    let layout = Layout::of(source)?;
    let mut target = SparseTarget::new(target, layout.length)?;
    each_run(source, &layout, step, |offset, run| {
        seen(offset, run);
        target.write(offset, run)
    })?;
    target.finish()?;
    if Layout::of(source)? != layout {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the original changed meanwhile",
        ));
    }
    Ok(layout.length)
}

#[cfg(test)]
#[path = "transfer_tests.rs"]
mod tests;
