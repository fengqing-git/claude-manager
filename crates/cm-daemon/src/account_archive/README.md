# Account environment archives

`account.archive.create`, `account.archive.inspect`, and `account.archive.import`
copy one stopped account. The source account remains in place and can be used
again after export. Its browser must also be closed. This is independent of the
settings-only `.cmbackup` format.

Supported pairs are macOS/aarch64 to macOS/aarch64 and Windows/x86_64 to
Windows/x86_64. The App accepts archive schemas 1, 2, 3 and 4 made by an App of the same
major and minor version at most ten releases older or newer (0.1.18 to 0.1.38 for
0.1.28). A change that an older App cannot import bumps the schema or the minor
version. Schema 4 is schema 3 whose proxy is not SOCKS5 (see "Proxies that are not
SOCKS5"); copies with a SOCKS5 proxy or none stay schema 2 or 3. A prepared Linux account already contains its complete
raw disk and does not need its original base-image download to be present during
import.

## Included scope

- The full account configuration and its proxy credentials, or the proxy's Xray node.
  A hidden proxy, or any proxy of a company-managed account (see below), travels with its
  real address and credentials (or node), read from the secret store, and `"hidden": true`
  on the archived proxy; older archives leave the flag out.
- `instance.json`, SSH keys, Linux disk and seed, EFI variables and machine id.
- The password of Claude Desktop's keyring in that Linux, when it was ever opened (see
  "Claude Desktop sign-in").
- The time zone, locale and proxy location correction.
- App state and other persistent data inside those virtual disks, excluding the
  Linux Claude Code conversation stores described below.
- Schema 3 on supported Mac and Windows hosts includes the managed Chromium
  profile and its original fingerprint seed.

New archives keep `external_folders: []` for reader compatibility and omit all
external host-folder references and contents. Older archives
with `external_folders` remain readable, but those references are not displayed
or restored. Import starts without the source's project associations or Claude workspace
tabs; files and software already inside the Linux disk are retained. Source
folder permissions and files are not changed. Conversation sharing and host
synchronization do not prevent export. Their settings are retained on import, so the imported
account may see conversations already shared on the destination computer.
Source host conversations, shared pools and per-account host synchronization
caches are never included or modified.

The host-control and built-in Chrome DevTools MCP grants belong to the destination
computer. They are not included in the archive and must be enabled again for the
imported account. Local website permissions also start empty. This does not turn
off every MCP server inside Linux or replace the destination computer's existing
MCP configuration.

LAN access (`lanAccess`, Linux reaching private addresses directly from the
computer) is recorded with the account like its service ports, but an imported
account always starts with it off; the user turns it on again on the destination
computer.

Claude launch options (`claudeOptions`, flags such as `--chrome` added to the
account's new `claude` sessions) travel with the account and stay as they were.
Archives from before they existed import with none.

## Account picture

The account's avatar (`instances/<id>/avatar.png`, see `docs/protocol.md`, 「帳號頭像」)
travels as `avatarImage`, base64 of the PNG, inside the archived account record next to its
`avatar` version. It is not a file entry and not a top-level manifest field: the manifest
denies unknown fields and the entry list accepts only the persistent paths above, so either
would make an older App refuse the copy. Every App reads the account record leniently, so
Apps without pictures (within the version window) import such a copy and simply leave the
picture out; the schema does not change. Export reads the file the version names and leaves
the picture out (with a log line) when it is missing or unreadable. Import never trusts the
archived version: it decodes the carried picture with the same limits as
`instance.setAvatar`, writes it again as a 512-pixel PNG into the extracted account folder
before it is published, and records the new version in the same transaction as the account;
a picture that can't be used is left out and the account arrives with its initial. Copies
without a picture import as before. Company deliveries are account copies, so they carry it
too.

Schemas 2 and 3 declare the `excluded` conversation scope. A private maintenance VM
boots a verified base image without a network gateway. Its only host shares
are a read-only private copy of the source disk and a private output directory
containing a new sparse disk. The host creates that disk exclusively and retains
its file identity; the worker opens only that prepared file, and the host rejects
replacement, links or unexpected size after completion. This also prevents Windows
SFTP from allocating the entire logical disk before copying begins.
On Windows, input and output copies use a newly created private workspace on the
selected archive's local fixed volume, if the destination is outside folders
that account VMs may share; the worker's boot disk stays in App data. Shareable,
network and removable destinations keep the unencrypted workspace in local App
data. Workspace parents are created with a private DACL atomically and refuse an
existing path. Read-only ancestor and root handles prevent path replacement while
remaining compatible with the guest's directory pins. Cleanup retains unexpected
inner directories, reopens the root with delete access, checks its original identity
and deletes only the empty directory by that handle. Worker shutdown waits for the
QEMU runner and held files; private worker cleanup retries briefly while service
handles are released, and refuses a replaced directory.
It reconstructs GPT and fresh supported ext4/FAT/swap filesystems,
preserving file data, owners, modes, ACLs, extended attributes and filesystem
identities while omitting the Linux Claude Code conversation stores. It never
copies source filesystem journals, free blocks or file slack. Socket files are
left out: they hold no data, their servers make them again, and a forced stop
leaves some behind (e.g. the MCP hub's `~/.cache/cm-mcp/hub.sock`). The application
uses UEFI; a legacy BIOS partition entry is retained with zeroed contents.
Unsupported filesystems, inconsistent metadata, unresolved conversation-store
links or failed verification abort export rather than falling back to the
original disk. The original disk is checked again before publishing the archive.

A Linux that was forced off (the stop budget ran out, or it crashed) leaves its
root ext4 marked `needs_recovery` and often `orphan_present`: its journal and
orphan list still hold changes. Export makes no one start that Linux. The worker
reads the root as Linux would find it at its next boot: it lays a transient
device-mapper snapshot over the read-only source partition, with the changes in
a sparse file on the worker's own disk, mounts it once
(`errors=remount-ro`) so the kernel replays the journal and orphan list, and
unmounts it. The copy then requires a clean superblock and a clean
`e2fsck -f -n` before reading from that view. The sign-in check, a separate
worker run before the copy, replays the source the same way into its own view
and reads that, without the e2fsck pass.

Before replaying, the worker refuses a file system with mount options stored in
its superblock (they could switch the replay off), a journal that is not the
internal one, or a store with less free room than twice the journal plus
64 MiB. `dmsetup` and the `dm-snapshot` module come with the base image on
both architectures (`grub-common` needs `libdevmapper1.02.1`, which needs `dmsetup`;
the worker runs it as root from `/usr/sbin`, which an account user's PATH lacks);
without them the export refuses with `source_recovery_unavailable`. Neither the
source disk nor its private clone is ever written, and the proof's
`sourceReadOnly` still holds; it adds `journalReplayed`, which the daemon logs.

Only proof of damage reads as damage: a file system that records errors
(`source_filesystem_errors`) or one in which e2fsck finds errors (exit 4,
`source_filesystem_damaged`) aborts export as `account_archive_unsupported` with
`reason: linux_disk_damaged`. A replay that ran out of room
(`source_recovery_no_room`), failed for another reason, or an e2fsck that could
not run, is refused without that reason. A disk that was stopped cleanly takes
the same path as before. Every source ext4 mount carries `errors=remount-ro`, and
a folder the walk cannot list refuses the copy (`filesystem_read_failed`) rather
than dropping out of both the exclusions and the listing. With `dir_index`,
which the base images use, a directory block that fails its checksum fails the
listing (checked); in a directory without an index the kernel may skip such a
block without telling the reader.

The host logs the copier's refusal code and the tool whose failure it is only
when they are in the copier's own lists (`archive_export/vocabulary.rs`, kept
equal to the script's `CODES` and `TOOLS` by a test), and `other` otherwise;
nothing else the worker prints is logged. `examples/e2e export` in cm-instance
checks all of this on a real VM.

The exclusions cover recognized Claude configuration roots, their `projects`,
prompt history, debug output and related conversation artifacts. Other
application data remains part of the environment. A working Linux component
installation is needed for the temporary maintenance VM; the original account is
not started by export.

Schema 1 archives remain readable and retain their original `guest-disk-only`
scope: they may contain native guest conversations. The import preview labels
this legacy scope explicitly. Host WebKit browser data is not included, and
source conversation stores are never moved or deleted.
Only the files listed above are included; anything else in the account folder,
such as runtime sockets, locks and logs, is omitted.

## Claude sign-in

A copy records who Claude Code in the copied Linux was signed in as, so the computer that
imports it can refuse a company-managed seat its user may not copy (`docs/monitoring.md`,
「帳號副本」). Like the picture, the address travels inside the archived account record, as
`claudeEmail` (normalized); the manifest and the schema do not change, and Apps within the
version window that don't know the field read the record leniently and import the copy as
before. Only the isolated worker's reading of the Linux disk is recorded: before it copies
anything it mounts the source's Linux file system read-only and reads `oauthAccount.emailAddress`
from `~/.claude.json` the way the running account's reader does (no link followed, at most
32 MiB, anything unusual reads as nobody). A copy without a Linux disk, or of a Linux signed in
to nobody, leaves the field out.

The worker asks the daemon before copying; a seat this user may not copy ends the export with
`account_copy_restricted`, cleaned up as for a cancel. Export also refuses before starting when
the account's live or last-seen sign-in is such a seat; once Linux reads as signed in to nobody,
the last-seen sign-in no longer counts. Import and inspect refuse a copy whose `claudeEmail` is
such a seat as soon as the password opens the manifest, before any file is read or extracted.

That is all the field can do: anyone with the password can decrypt the manifest and write
another address, so it never lets a copy through or lifts anything. Every copy imported from a
file, with or without the field (copies from before 0.1.38 and of Linux signed in to nobody
have none), is recorded as watched in the same transaction and stays watched for as long as the
account exists. Whenever its Linux is read to be signed in to a restricted seat, or a new list
restricts the seat it was last seen with, it is blocked from starting and stopped; it is
unblocked only once a list no longer restricts that seat. A company delivery is never watched.
Accounts imported before 0.1.38 have no record and are not watched. A value that isn't a
plausible address reads as absent.

## Claude Desktop sign-in

桌面版 (Claude Desktop inside the account's Linux, `docs/claude-desktop.md`) keeps its sign-in
in Linux's login keyring, which travels inside the Linux disk like any other file. The keyring
is unlocked with a per-account random password (64 lowercase hex digits) that only the source
computer's Keychain or Credential Manager holds (`desktop:<account id>`), so a copy carries that
password too: as `desktopKeyring` inside the archived account record, like the picture, so the
manifest and the schema do not change. Apps within the version window that don't know the
field read the record leniently, import the copy, and Claude Desktop asks the person to sign in
again, as every copy did before 0.1.45. An account whose Claude Desktop was never opened has no
password and leaves the field out; so does a stored value that is not 64 lowercase hex digits
(logged without the value), and an import reads any such value as absent.

Export reads the password from the secret store with the rest of the account's configuration; a
store that refuses fails the export like unreadable proxy credentials. The password is only
inside the password-encrypted manifest, never in logs, errors or the import journal. Import
stores it under the account's final id (the fresh one for schema 3 and 4) after the journal is
durable and before the directory is published. An id that already has a password refuses the
import as a conflict and keeps that password. The journal records only a domain-tagged SHA-256
digest (`desktop_keyring`) and, once stored, `desktop_keyring_created`; both are left out when
the copy has no password, so older journals read as before. A failed import, and startup
recovery of an uncommitted one, delete the password only when `desktop_keyring_created` is set
and the stored value still matches the digest; a changed value is kept and recovery refuses,
leaving the journal; an unconfirmed one is kept rather than guessing ownership. A committed
import keeps it. Deleting the account later forgets it, as for any account.

The owner chose (2026-11-26) to carry it whoever is signed in, imports from a file and company
deliveries alike: the seat-copy checks above read only Claude Code's sign-in, and nothing
public tells who Claude Desktop is signed in as (`docs/monitoring.md`, 「帳號副本」).

## Browser copies on macOS and Windows

Schema 3 records the source account UUID and preserves the fingerprint algorithm
and seed. Each import creates a new account UUID and new forwarding-rule IDs, so
renaming or deleting one copy does not affect the other's membership record.
The new account consumes its own plan slot; browser fingerprint input remains
unchanged. The destination rejects a fingerprint seed already present in its
own database; the intended transfer uses another computer's separate database.
Legacy schema 1 and 2 imports retain their existing UUID behavior.
The copied Linux record keeps its original network identity independently of
the new CM UUID. Existing seed, NIC address and virtual machine identifier files
are retained; a subsequent copy inherits that same network identity.
The browser
profile is copied into a private workspace before any transformation. Its source
file identities, timestamps and content hashes are checked again before the
encrypted archive is published. Mac files are opened relative to held directory descriptors; Windows paths
are pinned by directory handles that deny deletion and replacement; symbolic links, hard links, special files and replaced paths are
refused. Browser filenames may use Unicode, while import refuses filesystem
aliases by creating every extracted directory and file exclusively.

On Windows the conversion runs in `<data>\\bc\\<random>\\<id>\\browser`, a private folder no
deeper than the account's own profile: Chromium cannot open a path over 260 characters, so
anything the profile could hold still fits. These folders are discarded at the next daemon
start, because an import moves its copy back before its journal exists. After the move back,
the imported profile's files inherit the profile folder's access again, as Chromium's network
sandbox needs.

The browser core converts the private copy to a fresh per-account encryption key.
The shared Chromium Safe Storage key is never exported or replaced. Only the copy
key is included inside the password-encrypted manifest; import reencrypts its
private staging copy with another fresh key and stores that key in the destination
Mac's Keychain or Windows Credential Manager (DPAPI) under a new opaque key reference. Repeated imports do not share a
key, key reference or account UUID. A missing key or inconsistent marker prevents browser
startup. Import preserves the original fingerprint only for a newly inserted
account, never by overwriting an existing account's identity. Browser keys and
account rows participate in the import journal and rollback. A key is marked as
owned only after its exclusive creation succeeds; recovery retains an unconfirmed
key rather than guessing ownership, and never deletes a reference used by another
account. Rollback compares a key with the journal and deletes it as one store
operation, under the per-user, per-key lock on Windows, so a key created in between
survives.

Known disposable browser caches and live process locks are omitted. Persistent
website data, extension state and browser sessions remain in the copy. Host
project references and Claude workspace tabs are excluded; local development services
need new permissions. A copied fingerprint seed does not copy physical Mac
hardware, and servers may still require authentication.
Physical transfer to a second Mac or Windows computer is a separate runtime
acceptance step; one-host fixtures do not prove it.

Windows conversion reads the legacy key from the copied Local State using DPAPI;
the source Local State and credentials are never changed. Unknown formats fail
without using a browser elevation service. Sign-ins bound to the source device
(device-bound sessions, passkey enclave state, bound Chrome sign-in tokens and
app-bound cookies) cannot move, so the copy leaves them out and the export result
names their sites (`AccountArchiveCreated.leftOut`); the daemon never logs those sites. The core
runs only on an existing private copy, must finish with `encryption_ready`,
`rekey_complete`, end of stream and exit code 0, and may not write one byte to its
placeholder network channel. A cancelled or dropped conversion ends the core and its
whole job; native refusals reach the log only as fixed diagnostic codes.
The new `cm1` ciphertext uses AES-256-GCM authentication. Legacy Chromium `v10`
records use CBC and cannot provide cryptographic integrity for every possible
validly padded modification; the converter also validates the known record
formats and cookie-domain hashes. Unsupported formats fail the operation rather
than being silently omitted; device-bound sign-ins are left out openly.

Retaining disk bytes does not guarantee that third-party servers
will accept every existing login, or that hardware-bound keys remain usable.
Schema 2 validation includes isolated Mac hypervisor fixtures with a SOCKS
proxy that refuses all outbound connections. The full daemon API test exports an
account with sharing and host synchronization enabled, authenticates the encrypted
archive with inspect, imports it into another private data root, and boots it
through the daemon API. Before that boot, a full raw scan of the imported disk
finds no native or custom-Claude history markers. Guest checks preserve ordinary
App data, including unrelated UUID-named JSONL files and tasks, settings, test
sign-in data, numeric owners, modes, hardlinks and xattrs; SSH keys and both
sharing settings also survive. The source disk's whole-file SHA-256 is unchanged.
Separate disk-level fixtures cover history hardlink aliases, deleted-history
remnants and sparse files. These Mac checks do not establish
Windows runtime execution, native Claude resume UI behavior, cross-machine
transfer or third-party login continuation.

## Stream and limits

The container remains an age v1 scrypt stream (default work factor 18, maximum accepted
20). Decrypted content is `CMACCT1\0`, a big-endian u32 manifest length, bounded
JSON, then the stored extents of each file in manifest order. Final authenticated
EOF is required; trailing data is refused. No compression is used.

The limits are a 16 MiB manifest, 100,000 entries, 1,000,000 extents, 512 GiB total
logical data and 256 GiB stored data. An extent is one aligned nonzero 1 MiB
block, except the final block of a file. Missing blocks represent zeros. The
file checksum is explicitly a sparse structural checksum, not a conventional
whole-file SHA-256:

`SHA256("cm-account-sparse-v1\0" || size_be_u64 || (offset_be_u64 || length_be_u32 || bytes)...)`

Payloads use bounded buffers. Export scans first and verifies each source
identity, size, modification time and checksum again while streaming. The original Linux
disk is hashed once while the isolated worker copies its clone, checked for identity, size
and modification time before the scan, and hashed again after the file is written, before it
is published; the copy is only published when both hashes match.

Reading, hashing, encryption and writing run on separate threads joined by bounded channels
of 1 MiB blocks (a few MiB in flight), so a copy costs about one pass of the slowest of them;
age's encryption itself stays on one thread. On Apple Silicon the build turns on ChaCha20's
NEON code (`.cargo/config.toml`); `cipher_tests` checks it against OpenSSL, so copies are the
same bytes either way. On a synthetic 8 GiB disk holding 3 GiB of data (warm cache, M-series
Mac), the daemon's part of an export went from about 15.7 s to 6.8 s, and inspection from 8.8 s
to 5.6 s; the isolated worker's copy is not part of that measurement. `speed_tests` measures
it again on demand. Import
validates every entry before creating files; inspect authenticates and hashes
all payloads without extracting. Legacy internal archive names are portable ASCII;
schema 3 additionally permits validated Unicode paths under `browser/`. Names are
relative, case-insensitively unique and cannot be DOS device names. Symlinks,
hardlinks, reparse points and special files are refused.

## Proxies on import

Only the monitoring list makes a proxy the company's (`docs/monitoring.md`, 「公司管理的代
理」). An import, by hand or from a company delivery, brings the copy's proxy as an ordinary
one of the user's: a fresh UUID, the archived name (renumbered when taken), its address,
protocol and detail, and its SOCKS5 credentials (`proxy:<uuid>`) or node
(`proxy-core:<uuid>`); `account.archive.import` publishes `proxy.changed` for it.

A proxy archived with `"hidden": true` (hidden where the copy was made, or the account was
company-managed there) stays hidden: the row gets a fresh UUID, the neutral name
`managed-<hex>` and the placeholder address `hidden.invalid:1`, and the real address and
credentials (or node) go to the secret store as `hidden-proxy:<uuid>` (`docs/data-model.md`).
The account can't change, remove or lend it, and it never appears in proxy lists, events,
backups, logs or errors. An import for a delivery also records the delivery id in
`managed_accounts` inside the same transaction. The journal marks a hidden proxy and a node,
so rollback and recovery delete those secrets too; older journals without the marks still
recover. Exporting a company-managed account (or one with a hidden proxy) writes the real
address into the new copy, marked hidden, encrypted with whatever password the exporter
chose.

## Proxies that are not SOCKS5

A proxy that runs in the bundled Xray-core (`protocol` other than `socks5`) has no SOCKS5
credentials; its node, the compact Xray JSON with its passwords and keys, travels as
`core`, a string inside the archived proxy record next to `protocol` and `detail`, and is
encrypted with the rest of the manifest. Only schema 4 carries one, and schema 4 always does.
Apps before schema 4 read the proxy record leniently, skip `core`, reach the schema check and
refuse the copy as unsupported; they never run the node as SOCKS5. Import checks the node
again, and its protocol must match the record. An ordinary proxy keeps the node in
`proxy-core:<uuid>`, with the server, protocol and detail the node names. A hidden one keeps it
in the `hidden-proxy:<uuid>` secret (`{"version": 2, "host", "port", "core"}`, whose address
the node names itself), and the row stays `socks5` without a detail. Exporting it again
writes schema 4 with the real protocol and node.

## Progress, cancelling and failures

A client that names an operation gets `account.archive.progress` for it and can stop it with
`account.archive.cancel` (`docs/protocol.md`, 「帳號副本」). The worker prints
`cm-progress <copy|check> <done> <total>` on its stderr for the Linux file system, at most once
a second and a few hundred lines in all; the host reads only lines of that exact shape and
shows the numbers, nothing more. A cancelled export stops the worker, ends the browser core,
and removes its workspace and the unfinished file; an import can be cancelled until it starts
adding the account.

Failures name what was being worked on (destination, account files, Linux disk, browser
profile, workspace, archive file) and map common system refusals to their own codes: no space
(with the needed and available bytes when the shortage is known before writing), access
denied, a file another program holds, a name or path the disk refuses, a file too large for
the disk's format, and account files that changed while they were copied. Paths stay out of
messages. On Windows, opening an account file that another program holds is retried for a few
seconds, and putting the finished file in place for up to two minutes while a virus scanner
holds it. A missing or damaged browser core is `browser_core_damaged`: every browser profile
goes through the core to get the copy's own key, so the export does not leave the profile out
on its own; the person can choose `withoutBrowser`, which archives the account like one whose
browser was never opened (`profile_present: false`) and keeps its fingerprint seed.

## Commit and recovery

Archive operations are serialized. A lifecycle write barrier remains held by an
owned task even when its caller disconnects. Only the account being exported must
be stopped. Other accounts may keep running; import appends configuration in one
serialized database transaction. Source account updates are locked during export.

Import extracts into a private directory on the data volume. A durable journal
records the new account UUID, new proxy UUID, and directory identity, without
passwords. A no-replace rename publishes the directory and one SQLite transaction
commits configuration; credential failure rolls back. Existing UUIDs are always
rejected. Conflicting names receive a suffix, and shortcut slots are allocated
without reuse. Proxy credentials get a fresh UUID and cannot replace an existing
proxy's password. External folder permissions are never restored automatically.

Startup recovery retains committed account data, rolls back only an uncommitted
published directory whose filesystem identity matches the journal, and refuses
ambiguous state. Existing or unrelated directories are never cleared.
