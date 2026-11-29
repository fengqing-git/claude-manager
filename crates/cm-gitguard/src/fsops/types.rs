use std::time::SystemTime;

/// Names of our own temporary files, which the guard ignores wherever it finds them.
pub(crate) const TEMP_PREFIX: &str = ".cm-guard-";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    File,
    Directory,
    Symlink,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Meta {
    pub(crate) kind: Kind,
    /// Permission bits only.
    pub(crate) mode: u32,
    pub(crate) size: u64,
    /// When the file's contents or metadata last changed; the kernel sets this, so a VM
    /// can't backdate it.
    pub(crate) changed: SystemTime,
}

/// What is at a path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Contents {
    Missing,
    File {
        bytes: Vec<u8>,
        meta: Meta,
    },
    Link {
        target: Vec<u8>,
        meta: Meta,
    },
    /// A regular file larger than the limit given.
    TooLarge(Meta),
    /// A folder, FIFO, device, or socket.
    Other(Meta),
}
