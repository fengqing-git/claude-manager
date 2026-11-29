//! Git configuration files: reading them as git does, and taking entries out in place.

pub(crate) mod edit;
pub(crate) mod parse;
pub(crate) mod value;

#[cfg(test)]
mod differential;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use self::parse::{Entry, NameParts};
use crate::rules::{self, Context};

/// The entries git would act on dangerously, in file order.
pub(crate) fn dangerous<'a>(entries: &'a [Entry], context: &Context<'_>) -> Vec<&'a Entry> {
    entries
        .iter()
        .filter(|entry| rules::is_dangerous(&entry.name, entry.value.as_deref(), context))
        .collect()
}

/// Files that `include.path` and `includeIf.*.path` pull in (conditions are not evaluated:
/// any of them may apply). Relative paths start at the including file's folder.
pub(crate) fn includes(entries: &[Entry], file: &Path, home: &Path) -> Vec<PathBuf> {
    let base = file.parent().unwrap_or(Path::new("/"));
    entries
        .iter()
        .filter(|entry| {
            NameParts::split(&entry.name).is_some_and(|parts| {
                matches!(parts.section, b"include" | b"includeif") && parts.variable == b"path"
            })
        })
        .filter_map(|entry| value::expand_path(entry.value.as_deref()?, base, home))
        .collect()
}

/// Every value of a variable without a subsection, such as `core.hookspath`.
pub(crate) fn values<'a>(entries: &'a [Entry], name: &[u8]) -> Vec<&'a [u8]> {
    entries
        .iter()
        .filter(|entry| entry.name == name)
        .filter_map(|entry| entry.value.as_deref())
        .collect()
}
