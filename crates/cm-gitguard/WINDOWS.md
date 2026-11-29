# Windows implementation and validation

The Windows backend uses `ReadDirectoryChangesW` with recursive overlapped I/O. The
worker owns the pending buffer, OVERLAPPED and event handles, and cancels and drains
its read before exiting. Overflow, malformed notifications, root replacement and
read failure trigger full rescans. Failed watches are reopened while periodic
rescans continue; they do not silently become inactive. `settle` flushes pending
events and checks root identity, without manufacturing a new event on every call.

The filesystem backend opens every ancestor without delete sharing and rejects
ancestor reparse points. It reads the final object through an open handle, and
renames or deletes that same handle. Writes use a complete sibling file and an
atomic, no-replace or replace rename. It does not traverse alternate data streams,
DOS device names, network share roots, or directory junctions while scanning.
Windows state directories use the existing user-only DACL in `cm-platform`.

Supported symlink and junction targets are stored in a bounded, versioned byte
record that retains the exact reparse data and directory/file distinction. This
uses the existing opaque `Bytes` fields; it does not change the saved JSON schema.
Reading a link does not follow it. Network targets are classified lexically rather
than issuing a remote canonicalization request. Restoring a symbolic link needs
Windows Developer Mode or the OS symbolic-link privilege, just as creating the
original does; failure is reported and never treated as a successful restore.
Unknown reparse tags, non-Unicode link targets and non-local guarded roots are not
silently reinterpreted. The current platform implementation targets Windows 11
and local NTFS directories.

## Verification

On macOS, the existing FSEvents/Unix backend remains selected. Run:

```sh
CARGO_TARGET_DIR=target/windows-gitguard cargo test --frozen -p cm-gitguard --all-targets
CARGO_TARGET_DIR=target/windows-gitguard cargo clippy --frozen -p cm-gitguard --all-targets -- -D warnings
cargo fmt -p cm-gitguard -- --check
```

Cross-compilation checks Windows types and all Windows-only tests but does **not**
execute Windows kernel APIs:

```sh
CARGO_TARGET_DIR=target/windows-gitguard cargo xwin check --frozen --target x86_64-pc-windows-msvc -p cm-gitguard --all-targets
CARGO_TARGET_DIR=target/windows-gitguard cargo xwin clippy --frozen --target x86_64-pc-windows-msvc -p cm-gitguard --all-targets -- -D warnings
```

Before shipping, run on Windows 11 x64 (an ordinary user; local NTFS temp directory):

```powershell
$env:CARGO_TARGET_DIR = 'target/windows-gitguard'
cargo test --frozen -p cm-gitguard --test windows -- --test-threads=1
cargo test --frozen -p cm-gitguard --lib fsops::windows::tests -- --test-threads=1
```

These real-API tests cover configuration/hook quarantine and restore, restart
persistence, user baseline preservation, changed roots, junction capture/restore,
ancestor rename exclusion, no-overwrite writes and device/stream rejection. Pure
reparse/notification parser tests also run on macOS and reject truncated, malformed
and path-escaping records. Original Unix/Git executable integration tests remain
Unix-only; Windows kernel test results must not be inferred from those passes.

## API references

- [ReadDirectoryChangesW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-readdirectorychangesw): recursive notifications, overflow and asynchronous buffers.
- [FILE_RENAME_INFO](https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-file_rename_info): handle-relative destination and no-replace behavior.
- [FILE_RENAME_INFORMATION](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntifs/ns-ntifs-_file_rename_information): Windows 11 replace/POSIX/ignore-readonly flags, which still require filesystem access rights.
