# Windows runtime broker

This crate is the local privileged broker for Windows x86_64 guests. It is not a
replacement for Windows runtime verification: the current build has been cross
compiled and its pure protocol/manifest tests run on macOS. S4U, WFP, WHPX and
fail-closed disconnect tests still require Windows.

## Installation contract

Install all files below one administrator-owned directory on a local fixed NTFS
volume (Program Files by default). The root must contain `runtime-release.json`,
its detached 64-byte Ed25519 signature `runtime-release.sig`, and the exact
members listed in that manifest. The embedded verification key is
`scripts/windows/release-public-key.bin`.

The installer runs its embedded helper with `--prepare-install <path>` before
copying files. It creates missing directories with a protected administrator ACL,
verifies every existing ancestor, and refuses suspicious or unrelated existing
paths. Only the physical volume root may grant non-administrators the rights a
data volume has by default; directory aliases are refused.

Two cases are repaired instead of refused. An existing folder of the path that
the installing account owns, with an ACL that is otherwise trusted, is handed to
Administrators as `--seal-install` does. When the chosen folder already exists,
is empty and isn't trusted, it is deleted with POSIX semantics and created again
protected, so a handle opened before can't reach the new folder; a folder that
holds anything is left alone. An intermediate ancestor that lets non-administrators
delete, rename or write it stays refused even when the chosen folder could be
created protected below it: once setup releases its handles, such an ancestor can
be renamed away and the service's registered path recreated with other programs,
which the Service Control Manager would start as LocalSystem.

A refusal exits with `reason * 100 + up` (`src/install_refusal.rs`), where `up`
counts the folders between the refused one and the chosen one; any other failure
exits with 1. The setup program names that folder, says why and suggests the
default folder or a new folder directly on the drive.
`--verify-installed-control <path>` checks only the old installation manifest and
control executables at that root and never reads guest image files. Both require
administrator rights.

Every installed path must be owned by SYSTEM, Administrators or TrustedInstaller.
Where the policy "Default owner for objects created by members of the
Administrators group" is "Object creator" (seen on machines that sign in as the
built-in Administrator), what the setup program writes is owned by that account
instead. `--seal-install <path>` hands everything below the root that the
installing account owns to Administrators; anything owned by anyone else is left
for the checks to refuse. The setup program runs it after the control files are
swapped in and again before installing the runtime service, and
`--prepare-install`, `--prepare-repair` and `--verify-installed-control` do the
same before verifying, so an installation an earlier release left owned by that
account can be updated.

After the new control files are swapped in, `--prune-install <path>` removes
everything in the release-owned folders (`browser`, `linux`, `mcp`, `xray-core`;
only releases up to 0.1.62 filled `browser` and `mcp`) that the installed signed
inventory doesn't list, comparing names without case.
The root and `installer\` are left alone. Links are removed as links, never
followed; a listed name that is a link stops the sweep. A file in use is retried
for two seconds, then scheduled for deletion at the next restart (exit code 2).
The uninstaller's `--remove-release-folders <path>` removes those folders whole.
Both verify the installation like `--verify-installed-control` first.

Run `cm-runtime-service.exe --install` elevated after copying the complete
verified release. Installation registers the `ClaudeManagerRuntime` Application
event log source, accepts only the exact fixed LocalSystem service
configuration and waits up to 180 seconds for it to become running. Repeating
installation only reuses that same configuration. Before starting it,
installation has the Service Control Manager start the service again when it
crashes or stops with an error code: after 5 seconds, 30 seconds, then every 5
minutes, starting over after a day without a failure (`service_policy.rs`). A
stop someone asks for stays a stop. If Windows refuses that setting, installation
prints why and goes on. `--verify` is read-only and requires no elevation. Run
`--uninstall` elevated before removing the install; it waits up to 180 seconds
for a start in progress (at boot, or after a failure) to finish, then stops
guests, removes this provider's WFP filters, the persistent ones releases up to
0.1.62 installed for their browser, and the service. It does not
remove account data. Updates run it too, so it keeps the Linux helper accounts
and the event log source; the uninstaller then runs `--remove-linux-helpers`,
which refuses while the service exists (a stopped one marked for deletion counts
as gone), removes only recorded helpers, prints and logs (event 1004) a fixed
reason code for each one it kept (exit code 2), and removes the event log source
last. `--service` is reserved for the Service Control Manager.

The `helper-test` feature is for Windows test PCs outside any domain only: started
with `--test-force-helper`, such a service sends local accounts through the helper
path too. Release builds never enable it, and `scripts/windows/package.py` refuses
a service that carries its marker (`docs/windows/BUILD.md` has the test steps).

`manifest::Release` is the exact schema. Paths are ASCII relative paths; no
streams, traversal, device names, duplicate case-folded names, links, or unknown
fields are accepted. The `browser` role is still accepted: only inventories of
releases up to 0.1.62 list it, and an update verifies the installed one.

## Runtime boundaries

The fixed local named pipe rejects remote peers. Each peer is checked against
its kernel PID, SID, start time, immutable installed code and parent. Requests
contain bounded typed settings, never arbitrary executable paths, arguments or
environment. The one path a request may name is the folder that holds an account's
disk outside the data folder (below).
Linux uses a fresh local S4U logon with service-defined account and asset SIDs.
A local requester is logged on itself (`Network`). MSV1_0 S4U can't log on an
Active Directory or Microsoft Entra ID account here, so such a requester runs as
a hidden local helper account of its own (`src/helper_account_policy`,
`src/windows/s4u/helper`), logged on as a batch job with NETWORK added so NETWORK
deny ACEs still apply: created on first use with a random password that is never
stored, only in Users among its own built-in groups, granted batch logon and
denied interactive, Remote Desktop, network and service logon, and bound to the
requester SID in a key only SYSTEM can change. An account is never
adopted by name; one whose creation was interrupted is adopted only by the nonce
recorded before it was created. No helper is made on a domain controller. Only
refusals by policy get the helper error codes. Account and asset SIDs, the legacy AppContainer name and the
process query grant always derive from the requester. The token user (the
requester or its helper) and unrelated groups are deny-only, privileges are
removed except change notification, and both normal and restricting SID sets
are verified.
The child is suspended until its token and job are checked. It never runs as
LocalSystem.

Linux process and thread objects are owned by LocalSystem. Only LocalSystem and
the fresh logon SID have full access; the authenticated daemon user's process
grant is query-only (`PROCESS_QUERY_LIMITED_INFORMATION`, `0x1000`) so it can
verify its VM's executable, creation time, and exit status. It cannot read or
write VM memory, duplicate handles, terminate the process, or change its ACL.
The token object is also owned by LocalSystem and accepts only LocalSystem and
the fresh logon SID, so process-query access cannot grant token access through
implicit owner rights. The broker verifies that token owner and protected DACL
before starting the child. Windows can recreate the primary token during
`CreateProcessAsUserW`; while the child remains suspended, the broker reapplies
only the actual token object's owner and private DACL, then verifies the full
token policy again. Token identity, groups, restrictions, and privileges are
never relaxed during this step. Any failure terminates the pending child.
The daemon's query grant is published only after this normalization and complete
verification; the initial suspended process permits only LocalSystem and its
fresh logon SID. The final process owner and exact ACL are read back before its
first thread is resumed.

Linux runs at low integrity in Session 0 on a private window station and desktop
whose DACL permits only LocalSystem and its fresh logon SID. Its kill-on-close
job permits one process and does not allow breakaway. The Windows public groups
Everyone, Users and Authenticated Users remain enabled in both SID sets for
system object, DLL and WHPX device access. This permits resources published to
those groups; it does not grant access to owner-only host files. Account files
receive only that account's service-defined SID, without inheritable grants to
other accounts.
For upgrades, the broker derives that Linux account's legacy AppContainer SID
without creating a profile. On the pinned, owner-verified VM directory and its
three storage files, one ACL update removes only that SID's allow ACEs and adds
the new account grant. Owner, SYSTEM, deny ACEs and other account SIDs are
retained; the updated ACL is checked again before launch.

An account's files normally are in the requester's data folder, which the service
finds by itself. `storage` in a start request names another place, a dedicated
folder such as `D:\Claude Manager Linux`, with the files in `<storage>\<account id>`.
The daemon's word for it counts for nothing (`src/linux_location_policy.rs`,
`src/windows/linux/location.rs`): impersonating the requester, the service accepts
only a plain path on a local fixed volume that keeps permissions, opens every folder
from the volume's root down by the volume path of the open one above it, refuses links
and names that lead elsewhere, and judges owner and DACL on those same handles. Nobody
but the requester, SYSTEM, Administrators and TrustedInstaller may own or be able to
replace a folder above the location; nobody but the requester, SYSTEM, Administrators
and this account's SID may have any access to the account's folder and files. The
location's own folder admits no account at all. The service then grants the account's
SID, reads the DACLs back, and holds every handle without delete sharing until Linux
exits; QEMU gets the volume paths of these handles. QEMU reads them in the computer's
ANSI code page, so a path with a character that page lacks is refused: Windows would
swap it for a similar one, and with it the folder. A refusal has the public code
`linux_storage_location`, or `linux_storage_characters` for such a character. When Windows
won't tell the requester what any drive letter stands for, the system drive's included, as
after another program opened the app with lowered rights, it is `linux_storage_drives`.
Requests without `storage` are byte for byte what they were, and get the same grants. The
threats, and what this can't stop, are in `docs/security.md`.

Wherever the files are, QEMU must open the very files the service holds
(`src/windows/linux/qemu_path.rs`). When the path of the data folder or of the
installation has a character the code page lacks, the service goes the way QEMU would
go, and accepts a link there that leads to the same file, if only the requester and
administrators can change it and what is on its way. It holds those until Linux exits.
Otherwise the public code is `linux_storage_characters` or `linux_install_characters`.

Linux uses a persistent provider bound to the automatic runtime service: default denies match the
immutable QEMU application ID in all six IPv4/IPv6 connect, accept and listen
layers. Dynamic allows additionally require the account SID and exact IPv4
loopback TCP endpoints. Removing or disabling a SID cannot remove the image's
default deny. Runtime
shutdown closes these permits and kills the job. Linux uses typed QMP commands
over stdio. No direct network fallback is implemented.

Public client reads retain partial frame state when an await is cancelled.
Authenticated Linux startup failures return only fixed public stage codes before
Started; raw privileged errors remain in the bounded service event log.

## Verification required before release

On Windows, verify positive boot, denied foreign pipe clients, wrong
manifest/code, Linux S4U token/file boundaries, exact
TCP peer ownership, direct TCP/DNS/UDP/IPv6 denial, proxy loss, service crash,
restart and uninstall cleanup, and, on domain-joined and Entra-joined PCs, the
helper account's creation, reuse, refusal of a pre-created name, policy denials
and removal. Compilation or a service process starting does
not establish these properties by itself.
