//! The FUSE wire format and request dispatch.
//!
//! The guest is not trusted: everything it sends is validated here or by the tree, and a bad
//! request gets an error reply, never a panic. Errors stay host errno values until the reply is
//! written, which is the one place they are translated.
#![cfg(target_os = "macos")]

mod abi;
mod args;
mod errno;
mod flags;
mod ops;
mod ops_io;
mod wire;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use nix::errno::Errno;

use crate::transport::{Handler, ReplyBody, RequestBody};
use crate::tree::{Operation, SharedTree};

use abi::{IN_HEADER_BYTES, InHeader, MAX_REQUEST_BYTES, OUT_HEADER_BYTES, opcode};
use args::Args;

/// Serves one FUSE session. Called from several threads at once; all shared state is in the tree.
pub struct FuseServer {
    tree: Arc<SharedTree>,
    is_initialized: AtomicBool,
}

impl FuseServer {
    pub fn new(tree: Arc<SharedTree>) -> Self {
        Self {
            tree,
            is_initialized: AtomicBool::new(false),
        }
    }
}

impl Handler for FuseServer {
    fn handle(&self, request: &mut dyn RequestBody, reply: &mut dyn ReplyBody) -> bool {
        let total = request.remaining();
        let mut header_bytes = [0; IN_HEADER_BYTES];
        if total < IN_HEADER_BYTES || request.read_exact(&mut header_bytes).is_err() {
            finish_reply(reply, 0, Err(Errno::EINVAL));
            return true;
        }
        let header = InHeader::parse(&header_bytes);
        let is_valid_length = header.len as usize == total && total <= MAX_REQUEST_BYTES;
        tracing::debug!(
            opcode = header.opcode,
            unique = header.unique,
            "fuse request"
        );

        if matches!(
            header.opcode,
            opcode::FORGET | opcode::BATCH_FORGET | opcode::INTERRUPT
        ) {
            if is_valid_length && header.opcode != opcode::INTERRUPT {
                self.handle_forget(&header, request);
            }
            return false;
        }

        if reply.write_all(&[0; OUT_HEADER_BYTES]).is_err() {
            return true;
        }
        let result = if !is_valid_length || header.total_extlen != 0 {
            Err(Errno::EINVAL)
        } else {
            self.dispatch(&header, request, reply)
        };
        if let Err(error) = result {
            self.note_refusal(&header, error);
        }
        finish_reply(reply, header.unique, result);
        true
    }
}

impl FuseServer {
    /// The log hears of macOS refusing what reads a shared folder: finding, opening, reading.
    /// Creating is left out: the tree itself refuses names of hidden folders with `EACCES`.
    fn note_refusal(&self, header: &InHeader, error: Errno) {
        let operation = match header.opcode {
            opcode::LOOKUP => Operation::Lookup,
            opcode::OPEN | opcode::OPENDIR => Operation::Open,
            opcode::READ | opcode::READDIR | opcode::READDIRPLUS => Operation::Read,
            _ => return,
        };
        if let Some(note) = self.tree.note_refusal(header.node, operation, error) {
            note.log();
        }
    }

    fn handle_forget(&self, header: &InHeader, request: &mut dyn RequestBody) {
        if !self.is_initialized.load(Ordering::Acquire) {
            return;
        }
        let Ok(bytes) = read_arguments(request) else {
            return;
        };
        let mut args = Args::new(&bytes);
        if header.opcode == opcode::FORGET {
            if let (Ok(count), true) = (args.u64(), args.is_empty()) {
                self.tree.forget(header.node, count);
            }
        } else {
            // A bad batch is ignored whole: there is no way to tell the guest about it, and half
            // a batch would be no more correct than none.
            let _ = self.batch_forget(&mut args);
        }
    }

    fn batch_forget(&self, args: &mut Args<'_>) -> Result<(), Errno> {
        const ONE_BYTES: usize = 16;
        let count = args.u32()? as usize;
        args.skip(4)?;
        if count.checked_mul(ONE_BYTES) != Some(args.remaining()) {
            return Err(Errno::EINVAL);
        }
        for _ in 0..count {
            let node = args.u64()?;
            let lookups = args.u64()?;
            self.tree.forget(node, lookups);
        }
        Ok(())
    }

    fn dispatch(
        &self,
        header: &InHeader,
        request: &mut dyn RequestBody,
        reply: &mut dyn ReplyBody,
    ) -> Result<(), Errno> {
        if header.opcode == opcode::INIT {
            return self.init(request, reply);
        }
        if !self.is_initialized.load(Ordering::Acquire) {
            return Err(Errno::EIO);
        }
        if !matches!(
            header.opcode,
            opcode::RELEASE | opcode::RELEASEDIR | opcode::DESTROY
        ) {
            self.tree.require_shown(header.node)?;
        }
        match header.opcode {
            // The only request whose body is not copied: the data goes straight to the file.
            opcode::WRITE => self.write(header, request, reply),
            opcode::READ => self.read(header, &read_arguments(request)?, reply),
            opcode::DESTROY => self.destroy(),
            _ => self.dispatch_buffered(header, &read_arguments(request)?, reply),
        }
    }

    fn destroy(&self) -> Result<(), Errno> {
        self.tree.reset();
        self.is_initialized.store(false, Ordering::Release);
        Ok(())
    }
}

fn read_arguments(request: &mut dyn RequestBody) -> Result<Vec<u8>, Errno> {
    let mut bytes = vec![0; request.remaining()];
    request.read_exact(&mut bytes).map_err(|error| {
        tracing::debug!(%error, "reading fuse request");
        Errno::EIO
    })?;
    Ok(bytes)
}

/// Writes `bytes` as the reply's payload, or fails without writing any of it.
fn write_payload(reply: &mut dyn ReplyBody, bytes: &[u8]) -> Result<(), Errno> {
    if reply.written() + bytes.len() > reply.capacity() {
        return Err(Errno::EIO);
    }
    reply.write_all(bytes).map_err(|error| {
        tracing::debug!(%error, "writing fuse reply");
        Errno::EIO
    })
}

/// Fills in the reserved header. On an error the reply is the header alone, whatever was written.
fn finish_reply(reply: &mut dyn ReplyBody, unique: u64, result: Result<(), Errno>) {
    let (length, error) = match result {
        Ok(()) => (reply.written(), 0),
        Err(error) => (OUT_HEADER_BYTES, -errno::to_linux(error)),
    };
    let mut header = [0; OUT_HEADER_BYTES];
    header[..4].copy_from_slice(&(length as u32).to_le_bytes());
    header[4..8].copy_from_slice(&error.to_le_bytes());
    header[8..].copy_from_slice(&unique.to_le_bytes());
    let written = if reply.written() >= OUT_HEADER_BYTES {
        reply.write_at(0, &header)
    } else {
        reply.write_all(&header)
    };
    if let Err(error) = written {
        tracing::debug!(%error, "writing fuse reply header");
    }
}
