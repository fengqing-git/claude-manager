# Windows Chromium build preparation

This isolated preparation uses the existing Windows SSH runner. It never installs
system Python/Visual Studio/SDK components, changes registry or script policy,
starts a service, or opens a browser. Source preparation, SDK compilation,
Chromium compilation, native tests and visible-browser acceptance are separate.
The initial copied native patch recipes are provenance snapshots only. Do not
apply their bootstrap snapshot to Windows: the first Mac browser run exposed an
early-GURL startup ordering error, and Windows must take the subsequently
confirmed bootstrap correction before native patch application.

## Current flow: Windows uses the Mac pin (Chromium 156)

Milestone 3's **recorded acceptance criteria passed** (2026-11-01); the user has
not yet chosen the next milestone-4 task. Following the authorized update of
only the two E610 ports' Windows driver to `1.9.74.0` and one normal reboot, the
`15:26:13.5Z` boot passed pre-App WFP current-six/stale-zero, real-daemon open/close,
both Chrome smokes, valid captures, renderer tokens and cleanup. Valid System
event observation extended through `15:40:51.7730761Z` found no new 41/1001/6008. This is a
single reboot and bounded test interval, not proof of a permanent fix, long-term
stability or the originating kernel cause. Earlier failures remain below.

The previous `921fd5a7…` snapshot built
production `chrome` and all three dedicated gtest targets on Windows. All 85 tests
passed, the stage's guard/receipt completed and `tool_entry_exit=0`. The final
file-URL candidate below also completed its one-file delta, production build and
all 85 gtests in a separate successful run. The 790-file core and
485,174,003-byte test installer were packaged, verified and installed with explicit
user approval; installation exited 0. That first installation's files/ACLs/SCM,
real-daemon `PrepareBrowser`, both final smoke tests and renderer tokens have
real-machine evidence. The subsequently authorized standard BFE stop was denied by Windows,
and the first normal reboot exposed a real AppID mismatch: the original six
persistent rule objects survived at `HarddiskVolume5`, while the API identity at
that boot was `HarddiskVolume7`. That reboot coverage failed. The user has now
chosen service-start rebinding and stale owned-rule removal, authorized the
service update and another reboot, and logged in; the original App/account state
was restored before the update. The correction is now built, natively tested and
installed as `cm-windows-0.1.13-m3-rebind-20261101`; all 994 installed member
sizes/hashes and the retried complete ACL/control/SCM evidence pass. The subsequent
external-user boot (`cold1`) and controlled reboot (`reb1`) both pass pre-App WFP
checks with six current rules and stale zero. **Normal-reboot system stability
failed:** a new Event 1001 after `reb1` reports `0x3D` and a new dump. The cause is
unknown and is not attributed to rebinding or sleep. The corrected real-daemon
flow and both new smoke/capture runs now pass, with the original App/account
state retained. Those captures ran after an additional `14:51:20.5Z` boot, not
the controlled `14:45:25.5Z` boot implied by their `-reb1` directory suffix.
Another new dump is reported for that additional boot. At that earlier stage,
product/WFP success did not complete milestone 3 while system stability failed.
The subsequent driver-update `nic1` acceptance is recorded separately below.

Keep the already-compiled snapshot separate from the final source candidate:

| Artifact | SHA-256 |
|---|---|
| Previous Windows combined patch | `2aa87c46e7c146799fb5c49631e7996a4b76eda393c329ac6df35631e84ae147` |
| Compiled Windows combined patch, before the subsequent full file-URL decision | `921fd5a7a0349dfea91d7794b2e12c36f7f8004966d4c426fc3659fe269b2863` |
| Delta from the previous Windows tree | `2450ede6672077c08f80eed02b8ede7b6e59c1e3fc92d30ed30332d34edc378e` |
| Final Windows source candidate, including full file-URL refusal | `6b088c33c9a1c5ac3974b944210842fc538c5beab49c864a319b757ddc0d7987` |
| Cumulative delta from original `2aa87c46…` to the candidate | `d3b8562614551371a63c3e43778d2e193d6cbfe5cebe2165a6718eb380cdeb4f` |
| One-file delta from `921fd5a7…` to the candidate | `f94f3ba08c3db4e55a1974682967ef4b1656d3bfb26d5965492d56347e6d948b` |
| Mac combined patch, rechecked unchanged this run | `313fa82a6353623c77a70f4bcc6b296fb185e96dd3a686c16fbefc17eeec776f` |
| Installed core manifest | `4493d041da176a5a0d57c451b1fc5de77d68db695bdc4f9091032ade7a2dd8ed` |
| First installed test installer, before service-start rebind, 485,174,003 bytes | `ad16f3a6b7c4c1a82d46d443376f27cf97a571e0abf4652ef5fa4d35dcd31de8` |
| Installed rebind test installer, 485,121,809 bytes | `413aaad7dcfba2538779e56027f47c412e9b979b22867288762f05636f9dcf7e` |
| Rebind production runtime service | `2c5ad8d035c82e9aac755f0fb028751add83e8800da91cfeb6cb081cc4bfe98a` |
| Final fixture4 native test binary, separate from the production service | `65c1d01d53375bd54207e12faec70147f1efdf592be0fcb7586b15d20d63993d` |

These rows record the earlier milestone. The core used by the 2026-11-04 Windows parity
acceptance has combined patch `089a71e34c3fb31083a9a3a3b26a09656feb797ab6a8d7639edd6e2dd50ee2af`
and manifest `6b349ad993c22957465906bec169176dc7d2db289eb59497a8efcd37f8b98c8a`; see
`docs/browser-windows.md`.

The final candidate passed strict pristine-forward/reverse checks for 263 files.
Its 113,625-byte cumulative delta touches only 37 `.cc` files, applies to the
original tree and reproduces the new tree file-for-file; the old verification tree
was restored afterward. The one-file delta also passed strict roundtrip checks.
The Mac recheck passed the 189-file product layer and 33-file spawn layer checks,
then re-exported and reverse-checked the identical 256-file combined patch; these
are source-reproducibility checks, not fresh Mac UI or hardware runtime evidence.
Mac Rust tests passed 1,838 with 25 ignored; Windows Rust browser
tests passed 38 with two real-core tests ignored in the unit suite. Those two
tests subsequently ran explicitly in the interactive desktop session, each with
one Rust pass, true exit 0, a successful driver and a valid capture, as recorded
below. After the full file-URL guard,
product-patch tests passed 33 and windows-build tests passed 78 (the successful
record is `windows-build-tests-78.log`; older failed attempts are preserved).
Fingerprint validation has 269 passing tests
out of 270 unique tests: one still fails because the verification-only checkout
lacks generated `media/media_buildflags.h`; this is not an all-pass result.
Private receipts and retained failures are in
`target/browser-src-156/evidence/m3-continuation-20261101/`.

### First installed package and core evidence before the first reboot

The user authorized stopping/updating the Windows App and daemon, data backup and
exclusive use of the existing `demo` account for this run. The old program backup
contains 1,682 files / 659,412,175 bytes with every hash verified. The separate
database/auth backup has four verified files, SQLite `quick_check=ok`, schema 12
and one instance; the backup operation preserved source contents and ACLs.
After installation the App started at `Limited` level (observed App PID 8996,
daemon PID 27496), with the original account, `hasProxy` and `authActive` retained,
and zero VMs/sessions.

`installed-program-verification.summary.json` verifies the Ed25519 release
signature and all 994 member sizes/hashes for build
`cm-windows-0.1.13-m3-6b088c33-20261101`. The browser role has 791 files: the exact
790-file core plus its manifest, with only `chrome.exe` executable,
`gate_build=false` and source revision
`d0c02bfad08ec92a6ffcf989e53cd995e6381a4c`. ACL checks passed for all 2,702 program
objects; all 791 browser files and seven browser directories grant both
`S-1-15-2-1` and `S-1-15-2-2` RX without write access. No untrusted owner/writer or
reparse point was observed. Read-only `--verify-installed-control` exited 0; SCM
reported Running / Auto / LocalSystem with the expected service image. Another
1,477 pre-existing files remain preserved outside the signed member set; their
paths/metadata/ACLs were inspected, not their contents. Exact whole-tree file-set
equality is asserted only for `browser/`.

The real daemon's `browser_probe` reached Running, then Stopped with cleanup and
zero remaining core processes. `real-daemon-wfp-proof.json` records zero owned
browser rules before that product flow and exactly six enabled persistent blocks
after it: the IPv4/IPv6 connect, accept and listen layers, with one exact core
AppID condition each. Windows-added `INDEXED` flags are retained; they are not
extra rules. This is separate product-entry evidence from the direct smoke path,
and is not a substitute for the later reboot finding below.

The final runs explicitly execute `opens_and_closes_the_real_core` and
`stays_offline_without_its_proxy`, respectively:

| Final evidence directory | Rust / driver | Capture / lifecycle | Renderer / cleanup |
|---|---|---|---|
| `runtime-open-6b088c33-r3` | Open/close smoke: one pass, true exit 0, driver passed | 17 complete Chrome lifecycles; `observation_valid=true`, `network_passed=true` | 11 renderers, all integrity RID 0 and restricted; Normal profile exit, cleanup verified |
| `runtime-offline-6b088c33` | Offline smoke: one pass, true exit 0, driver passed | 17 complete Chrome lifecycles; `observation_valid=true`, `network_passed=true` | 11 renderers, all integrity RID 0 and restricted; Normal profile exit, cleanup verified |

Both captures are stopped, have `EventsLost=0` and `BuffersLost=0`, and verify their
own DNS positive control. Core direct sends, receives, connection attempts,
DNS/delegated DNS, mDNS and WFP drops are all zero in each observation. BITS jobs
were zero before and after, with zero final core residuals. The renderer probe
records `is_app_container=false`; the sandbox result relies on observed integrity
and restricted tokens, not an inferred AppContainer token or ACL alone. These
tests use their own profiles, test proxy and pages, not a copied account profile
or a real Claude login.

The final screenshots cover the entire 1890x2024 HWND, saved with a maximum image
dimension of 1000. Open r3 shows the normal page and full right-side UI without
`Action required`; offline shows `ERR_NO_SUPPORTED_PROXIES`, also without that
warning. Both still have an extra New Tab, left for milestone 4. Earlier
`runtime-open-6b088c33` and `runtime-open-6b088c33-r2` remain failed driver runs:
the first lost the exit code (`null`) and cropped the window; the second obtained
true exit 0 but failed closed on a transient CIM row with no executable path.
Both had a Rust pass and clean valid captures; neither is reclassified as a
complete smoke pass.

### Authorized BFE attempt and reboot finding

The user explicitly authorized this standard BFE stop/start attempt without Force
and one normal reboot, accepting full reboot verification if OS protection denied
the standalone restart. Elevated `sc.exe stop BFE` returned 5 / Access denied;
BFE stayed Running and the standalone restart did not complete. All 11 dependent
service states and `CanStop` values were identical before and after, including
running `mpssvc` with `CanStop=false`. No separate dependent stop, permission,
service-protection or security-setting change was requested. The denial remains
in `bfe-standard-attempt.json`.

`shutdown.exe /r /t 0` returned 0 without forcing application closure. The new
boot is `2026-11-01T13:39:11.5000000Z`. Before the first WFP export, CM App,
daemon, Chrome and VM counts were all zero, with no App/browser launch requested.
BFE restarted at `13:39:26.1252893Z`, Running / Auto, PID 4188; the runtime service
was Running / Auto / LocalSystem, PID 5500. The first snapshot had
`desktop_user=null`; App/account restoration was pending at that snapshot. Later
restoration is recorded separately below without changing that historical receipt. See
`reboot-m3-request.json` and `persistence-after-reboot-m3.json`.

Independent comparison of the full WFP state with the original proof confirms
that all six exact filter keys/IDs, provider, sublayer, layers, block actions,
single equal-AppID conditions and persistent/enabled states survived. **Object
persistence passed; matching the current core failed.** Every retained rule still
targets `\device\harddiskvolume5\claude manager\browser\chrome.exe`, while a new
successful `FwpmGetAppIdFromFileName0` call returns
`\device\harddiskvolume7\claude manager\browser\chrome.exe`. Thus the initial
current-AppID-scoped query returned zero owned filters even though the complete
state contains all six old objects. Original XML is preserved; the full export's
`wfpstate` and appended `firewallState` are parsed under an in-memory wrapper.
See `persistence-proof-m3.json`, `wfp-full-state-after-reboot-m3.xml` and
`current-browser-appid-after-reboot-m3.json`; no `browser.open` was used to recreate
rules and conceal the result. No post-reboot network test ran,
`network_passed=null`, and no leaked connection was observed.

`installed-control-after-reboot-m3.json` separately verifies four pinned hashes
(release manifest, runtime service, core manifest and `chrome.exe`), read-only
`--verify-installed-control` exit 0 and the expected SCM configuration. This is
not a repeat of all 994 member hashes and does not repair the AppID mismatch.
The App/browser remained unlaunched and the desktop user was still null.

The normal daemon entry still calls `isolate`/verify for the current AppID on
every `availability()` check before starting the core. The user selected
service-start reconciliation of the verified core and removal of stale owned
rules, and authorized updating the service and repeating normal reboot acceptance.
The corrected code loads the signed assets with pinned ACL/file handles, verifies BFE
dependency, and atomically keeps/adds the current six blocks before deleting
verified stale owned rules. Ownership conflicts abort; unrelated providers remain
outside the operation. Only browser-containing releases require the new BFE
dependency, preserving existing dependencies. Startup checkpoints cover asset
validation and reconciliation; Running is reported afterward. The new
`m3-rebind-20261101` package is now built and installed, with acceptance boundaries
below. The Chromium core/manifest hashes stay unchanged.

The user subsequently logged in as `user1`; another boot during that login flow
was observed at `13:45:06Z`, separate from the `13:39` negative proof. The original
App was restored at Limited level, observed App PID 9616 and daemon PID 26996.
The original `demo`, `hasProxy` and auth-active state were retained, with zero
VMs/sessions and the browser Stopped. That earlier restoration precedes the
rebind installation and does not validate the replacement service.

### Rebind correction: native tests and new installation

Production changes are complete. Mac service-lib tests passed 68 and the
`windows_browser_rebind` suite passed nine; Mac/Windows clippy and fmt checks
passed. The real Windows normal suite passed 80 with two ignored; those two tests
ran separately under dedicated random TestOwners: live block one pass and
rollback/rebind one pass, each exit 0. The production provider was not targeted.
Receipts are `rebind-service-*-fixture4.*` and `rebind-source-validation/`; the
final native test binary hash is listed separately from the production service.

Keep the original failed baseline and fixture3 failure. Fixture3 directed the HTTP
body to NUL but compared stdout, so its failure was a test-tool error. Fixture4
corrected the test observation; production code did not change because of that
test-only fix. The independent block/rollback tests do not substitute for product
startup and reboot evidence.

`installer-m3-rebind-receipt.json` identifies
`cm-windows-0.1.13-m3-rebind-20261101`, 485,121,809 bytes with SHA-256
`413aaad7dcfba2538779e56027f47c412e9b979b22867288762f05636f9dcf7e`.
Payload Ed25519 verification covers 994 members; the installer has no Authenticode
signature. Installation exited 0. A fresh four-file database/auth backup passed
hash verification and SQLite quick_check, retaining schema 12 / one instance.
Another seven-file program backup covers 55,605,576 bytes, all hashes verified;
it supplements the earlier complete backup. See
`data-backup-pre-rebind-integrity-check.json` and
`program-backup-pre-rebind-receipt.json`.

`installed-rebind-m3-policy-summary.json` records six current-Volume7 rules,
stale zero and BFE dependency before any App/daemon/Chrome launch. This is
**fresh startup evidence**: the old installer's `--uninstall` path removed the
previous provider before the replacement started. It does not prove that this
startup rebound or removed the old objects, and
`reboot_acceptance_claimed=false` remains explicit.

`installed-rebind-verification/hashes.raw.json` verifies all 994 installed sizes
and hashes, with the exact 791-file browser set and only `chrome.exe` executable.
The initial `security.raw.json` stopped at roughly 2.8 MB during SSH transfer and
remains preserved as invalid truncated JSON. The retry successfully wrote a
complete protected Windows file, then copied it by SCP: `security-complete.raw.json`
is 3,114,267 bytes, SHA-256
`25cb7cc6aa546a0b4287b82818ef2118481583bfc9d4fb59e8ba39d31999171f`.
Length/hash verification and complete JSON checks pass: 2,702 ACL objects,
798 browser objects granting both AppContainer SIDs RX without write, control
verifier exit 0 and correct Running/Auto/LocalSystem SCM with BFE dependency.
`installed-rebind-verification/summary.json` records this new installation's own
verification; the first installation's receipt is not reused.

The earlier user report of power-off/black screen, failed SSH/ping and one
102-byte WOL at `14:17:35Z` remain historical evidence. WOL alone did not establish
wake-up. After the user's later power-on/wake, read-only inspection confirmed a
new boot at `14:36:40.5Z`, not same-boot sleep recovery. That `cold1` origin is
external user power-on/wake, with no agent shutdown command for that boot.

| WFP proof | Boot and origin | Pre-App evidence |
|---|---|---|
| `postboot-rebind-m3-cold1-verification.json` | `14:36:40.5Z`, external-user boot | App/daemon/Chrome empty before and after export, qemu zero; correct BFE/runtime SCM and BFE dependency; `boot_rebind_passed=true`, current six / stale zero |
| `postboot-rebind-m3-reb1-verification.json` | `14:45:25.5Z`, following an authorized controlled normal-reboot request | No App/daemon/Chrome, PrepareBrowser or manual rebind before capture; `policy_valid=true`, `observation_valid=true`, `boot_rebind_passed=true`, current six / stale zero |

Both proof sets bind full state, current API and metadata lengths/hashes, with the
exact six layers, persistent/enabled block actions, one matching equal-AppID
condition and correct provider/sublayer/service ownership. Both APIs are Volume7;
the old Volume5 keys are absent, without claiming another volume renumbering or
startup deletion of objects already removed by the installer. These are WFP
startup/matching passes; `network_passed=null` remains explicit for each. The
separate later product/network results are below.

### Historical rebind boots: system stability failed independently of WFP

These are the results before the E610 driver update. Keep their failures intact;
the later `nic1` experiment does not rewrite the earlier evidence.

`reboot-rebind-m3-request.json` records the authorized normal
`shutdown.exe /r /t 0` request at `14:45:01.4399851Z`, exit 0. Event 6006 logged
the stop at `14:45:04.7932368Z`, and the new boot is `14:45:25.5Z`. But the new
Event 1001 at `14:45:37.0446630Z` reports `0x0000003d` and
`110126-11609-01.dmp`. `system-normal-reboot-rebind-m3.json` records orderly
shutdown/startup yet has one `abnormal_events` entry. Therefore overall
normal-reboot stability fails even though WFP passes.

| Event 1001 report UTC | Dump | Scope |
|---|---|---|
| `13:39:25.9266342Z` | `110126-14500-01.dmp` | Older report, before the rebind installation |
| `13:45:17.8975975Z` | `110126-11468-01.dmp` | Another older report, before the rebind installation |
| `14:45:37.0446630Z` | `110126-11609-01.dmp` | New report after the controlled rebind-round reboot |
| `14:51:32.0267452Z` | `110126-11593-01.dmp` | Another new report for a later additional boot |

These are event-report times, not a located kernel fault time. `cold1` also has
unexpected-shutdown reports in `system-power-events-rebind-m3.json`. The cause is
unknown; identical bugcheck codes or event ordering do not attribute it to
rebinding, sleep or another component. `system-after-rebind-smokes-m3.json`
confirms a later boot at `14:51:20.5Z`, runtime service PID 4984/start
`14:51:32.4246837Z`, another Event 1001 and `110126-11593-01.dmp` (file timestamp
`14:51:29.9894450Z`), plus Events 41/6008. The additional boot's cause is not
established; it is not merged into the earlier controlled reboot. File timestamps
are not a located kernel fault time. Private offline KD analysis of `11609` and
`11593` is read-only; the findings below have not established a cause or changed
a driver. Preserve the old/new events and dumps. Milestone 3 was not complete at
this historical stage.

### Private NDIS findings and driver-source verification

Private evidence is under
`kernel-debugger-analysis-m3/3f98bbda9e5449fca188131ff84afcf6/offline-and-ndis/`.
`ndis-dia-validation.json` records the Microsoft-signed DIA
`loadAndValidateDataFromPdb` returning `S_OK` for the image's required GUID
`ABFCE318-F738-78A7-0162-8E26ED839EBC` and PE age 1, without ignoring a mismatch.
The NDIS PDB SHA-256 is
`3f71d295b88fb8c8a696f1ec4cf701e20958cd46dd90c3417341a73102892560`.
Both `analysis/kd-*-ndis-symbols-calls` records confirm the same initial frames:

```text
ndis!NdisRequestPoll+0x9
  -> ixw+0x428aa -> ixw+0x3f71e -> ixw+0x2b99
  -> ndis!ndisMiniportMessageIsr+0xa4
  -> nt!KiInterruptMessageDispatch+0x11
  -> nt!KiCallInterruptServiceRoutine+0xed
  -> nt!KiInterruptSubDispatch+0x73 -> nt!KiInterruptDispatch+0x3c
```

Both fault contexts have RCX/RDX zero and the instruction
`mov rax,[rcx+58h]`, with disassembly showing address `0x58`. The EXR separately
records `0xc0000005` and a read of `FFFFFFFFFFFFFFFF`. Preserve that discrepancy;
it has not been explained and is not a proven null-pointer root cause. The exact
NT PDB subsequently completed: GUID `29542158-DC36-B6D4-1D7F-2DD8CB7CE68A`, PE age
1, SHA-256 `c9521a2a2a98793e7165a053be53c3eb425d5379655b72146b24ab638fc5fa51`.
Cross-host sizes/hashes and Microsoft DIA `S_OK` match. Strict KD loaded NT/NDIS;
manual `.exr`/`.cxr`/`kv` confirms the same first nine ISR frames. The official
ixw public-symbol query still returns 404, so ixw uses only the matching old
`1.2.43.0` image's offsets; the new driver image was not used for old dumps.

The interrupted work differs: `11609` shows memory-page/cached-subsection cleanup,
while `11593` shows kernel-thread creation. A previous nearest-export label is
not evidence of sleep or hibernation. The existing SDK's `!analyze -v` produced no
automatic report; KD exit 0 is not counted as automatic-analysis success. The
final private `final-public-symbols/analysis-summary.json` SHA-256 is
`3923cb256361bda38b3cdc910107dc8cb77b50efab0bc3ffc1227d273044d205`.
Matching symbols establish the fault path, not whether rebinding, NDIS, the Intel
driver or another component originated the failure. Raw dumps remain unchanged
in the private Windows location, not transferred off the machine.

Intel 31.3 preparation receipts remain under `e610-driver-candidate-31.3/` and
describe the state before installation:

- `package-receipt-v2.json` records a verified official SHA-512. The ZIP is
  40,693,420 bytes, SHA-256
  `a37d947825012859eb30a8a2d9f5f9fd5e5fa3b1dbe2df75272af8aae44b8ccb`.
  The selected `PROXGB/Winx64/W11` INF/SYS/CAT/DLL files were copied by SCP to
  private Windows tools storage and all four hashes matched. SYS/CAT/DLL
  Authenticode signatures are Valid.
- The candidate ixw version is `1.9.74.0`, dated 2026-09-17; both installed
  E610-XT2 ports reported `1.2.43.0` in the preparation snapshot. The INF exactly matches
  `PCI\VEN_8086&DEV_57B0&SUBSYS_00028086` and the applicable OS section.
  A preinstalled, signature-verified Microsoft SDK SignTool checked the three
  INF/SYS/DLL catalog members using `/kp /c`: exit 0, zero warnings/errors. See
  `windows-signature-verification.json` and
  `signtool-catalog-verification.json`. The earlier `Test-FileCatalog` attempt
  could not open this catalog and is not counted as membership proof.
- `reviewable-driver-update-proposal.json` preserves the pre-installation,
  pre-authorization proposal. Four original-driver files are preserved with
  hashes verified. The user subsequently authorized only the two E610 ports'
  Windows driver update and one normal reboot; the actual `nic1` result follows
  below. The installed NVM version and OEM-approved driver/NVM pairing remain
  unknown; the update is not proven to be a permanent fix.

### Corrected service: real-daemon and Chrome acceptance before driver update

The Limited App was restored (observed PID 3352), with actual prod daemon PID
26964, `demo`, proxy and CM auth-active state retained. The real
`real-daemon-rebind-browser-probe.log` records open Running, close Stopped,
cleanup true and zero VMs/sessions before and after. `post-rebind-final-inspect.log`
confirms those retained states and browser Stopped without an unavailable error.
This is the new real product entry, separate from direct `launch_bundle` smokes.

The two new smoke directories retain a `-reb1` name, but the tests actually ran
after the later `14:51:20.5Z` boot confirmed by BITS-after and the system snapshot.
They are not evidence of uninterrupted execution on the controlled `14:45` boot;
the cold1/reb1 WFP snapshots retain their own earlier boot identities.

| Evidence directory | Capture UTC, 2026-11-01 | Execution and cleanup |
|---|---|---|
| `runtime-open-6b088c33-reb1` | `14:55:22.7999509Z`–`14:55:55.6149114Z` | Rust one pass, true exit 0/driver passed, Normal profile exit and cleanup, 17 complete ETW lifecycles |
| `runtime-offline-6b088c33-reb1` | `14:56:43.1128331Z`–`14:57:16.7626088Z` | Rust one pass, true exit 0/driver passed, Normal profile exit and cleanup, 17 complete ETW lifecycles |

Independent report recomputation exits 0 for each and matches every saved report
field: `observation_valid=true`, `network_passed=true`, zero EventsLost/BuffersLost
and a verified capture-specific DNS positive control. Core sends, receives,
connection attempts, mDNS, Chrome DNS/delegated DNS and WFP drops are zero, with no
observed WPAD. Unrelated host DNS is not required to be zero, and
`wire_transmission_verified=false` remains explicit. Each test has 11 renderers,
all integrity RID 0, low integrity and restricted, with `is_app_container=false`.
Renderer PIDs map to the ETW processes; native creation times match driver
CreationDate identities, and renderer/smoke times lie within their own captures.

| Acceptance archive in directory | Bytes | SHA-256 |
|---|---|---|
| `runtime-open-6b088c33-reb1` | 76,511,232 | `242b79f8bd1c4c6c82b2ad4ea99e889263e303ff4a67c6cf6cbbd333044f6bf6` |
| `runtime-offline-6b088c33-reb1` | 69,363,200 | `66e930c0a025cad16ef578adcf84fc1281b90c7498d87cb0746870dd253db19a` |

Archive size/hash values match the per-run result and aggregate receipt; the
archived smoke receipt, sandbox receipt, Rust log, window JPEG and capture receipt
also match the extracted evidence file-for-file. Both full owned 1890x2024 HWND
captures have been visually checked: the open page is normal, offline now shows
`DNS_PROBE_FINISHED_NO_INTERNET`, and neither shows `Action required`. The earlier
offline run showed `ERR_NO_SUPPORTED_PROXIES`; neither error-page text is used as
DNS-traffic evidence. The extra New Tab remains milestone-4 work. These smokes
use their own profiles/proxy/pages without copying an existing account profile
or performing a real Claude login.

BITS jobs were zero at `14:54:43.0329185Z` and `14:57:54.3161266Z`, encompassing
both captures, with no remaining core process. `browser-acceptance-after-rebind.json`
records completed product, network-observation, renderer and cleanup gates while
preserving `milestone_completed=false` and
`controlled_normal_reboot_stability_passed=false`. These successful gates do not
resolve the `0x3D`/additional-boot stability failure.

### E610 update: recorded milestone-3 acceptance passed (nic1)

The user separately authorized only the two E610 ports' Windows driver update
and one normal reboot. PnPUtil exited 0 and published `oem49.inf`. Preserve the
immediate old-version WMI result: only after reboot did both
`Win32_PnPSignedDriver` and `MSFT_NetAdapter` confirm ixw `1.9.74.0` on both ports.
There was no forced driver selection, NVM/BIOS update, manual NIC advanced/power
change or protection relaxation. Windows PnP manages its own driver-installation
configuration; a successful installer exit alone is not proof the new driver
became active.

The single authorized `shutdown.exe /r /t 0` request was
`15:25:50.6811459Z`, exit 0, without Force. The resulting boot is
`15:26:13.5Z`. `postboot-rebind-m3-nic1-{state.xml,appid.json,metadata.json,verification.json}`
was captured before any App/daemon/Chrome, with empty before/after process
snapshots and qemu zero. Independent recomputation with the unchanged verifier
exits 0 and exactly matches the saved result: six persistent/enabled block rules,
all required layers, the exact current Volume7 AppID blob, correct
provider/sublayer/service ownership, current six and stale zero. Original Volume5
keys are absent; SCM and the BFE dependency match. This WFP receipt retains
`network_passed=null`; the network captures are separate evidence.

`installed-control-after-e610-m3.json` confirms four pinned hashes and control
verifier exit 0, not another complete 994-file/ACL audit. Limited App PID 5860 and
actual prod daemon PID 15568 were restored with `demo`, proxy and CM auth active.
`real-daemon-e610-browser-probe.log` records Running to Stopped and cleanup true,
with zero VMs/sessions before and after. WFP, this real product flow and both
following smokes share the same `15:26:13.5Z` boot.

| nic1 evidence directory | Capture UTC, 2026-11-01 | Execution and sandbox |
|---|---|---|
| `runtime-open-6b088c33-nic1` | `15:30:30.2770916Z`–`15:31:03.7822547Z` | Rust one pass, true driver exit 0, Normal/cleanup passed; 17 complete ETW lifecycles and 11 renderers |
| `runtime-offline-6b088c33-nic1` | `15:31:37.5014018Z`–`15:32:10.9283231Z` | Rust one pass, true driver exit 0, Normal/cleanup passed; 17 complete ETW lifecycles and 11 renderers |

Both network reports were independently recomputed, exit 0, with every field
equal to the saved report: valid observation/network pass, zero
EventsLost/BuffersLost and each capture's DNS positive control verified. Managed
core sends, receives, connection attempts, mDNS, Chrome DNS/delegated DNS and WFP
drops are zero; `wire_transmission_verified=false` remains explicit. All 11
renderers in each run match ETW and driver PID/creation identities, are low
integrity, restricted and RID 0, with `is_app_container=false`. All core
lifecycles and smoke/renderer times fit their capture interval.

**Host WPAD is nonzero in OPEN:** six `wpad` and seven `wpad.lan` DNS-provider
records. They are not 13 independent API calls or 13 wire packets. Events
3006/3008 have header PID 19940; the other 11 events have header PID 2340 and
ClientPID 19940. Both boundary snapshots identify PID 19940 as
`D:\Thunder\Program\Thunder.exe`, created `15:28:05.0183640Z`, and PID 2340 as
`svchost.exe`, created `15:26:22.8062390Z`. Each creation identity is identical at
both boundaries, and the entire ETW trace contains no start/stop or observed
reuse of either PID. They differ from App 5860, daemon 15568, broker 5040 and all
the test Chrome identities.

The WPAD records run from `15:31:01.2325677Z` to `15:31:01.2335292Z`: about 8.22
seconds after the last Chrome exit at `15:30:53.0106104Z` and 7.92 seconds after
smoke completion. Their immediate DNS caller/delegated ClientPID belongs to
Thunder. Preserve the host counts separately from Chrome/delegated-DNS zero;
this trace does not reconstruct every possible cross-process IPC cause. OFFLINE
has no observed WPAD.

| Acceptance archive in directory | Bytes | SHA-256 |
|---|---|---|
| `runtime-open-6b088c33-nic1` | 74,490,368 | `19cd1d74cb24fea1b7250a6c0b74c6fc9ac1b1212ef18ee05b7c0b55e52ca66c` |
| `runtime-offline-6b088c33-nic1` | 69,816,832 | `72a1acc38076de4c36981de289f3fc2f4c20b0984f4552cc45b976d6c6859f74` |

Archive sizes/hashes match, and all 27 regular files in each archive match local
evidence, including the five key smoke/sandbox/Rust-log/window/capture files.
Both screenshots retain the complete owned window: source HWND 1890x2024,
saved JPEG 933x1000. Visual review finds no `Action required`; open shows the
`cm-smoke-two.example` test page and offline shows
`DNS_PROBE_FINISHED_NO_INTERNET`. The extra New Tab remains milestone-4 work.
The private independent review is
`network-wpad-attribution-nic1-independent.json`, 22,693 bytes, SHA-256
`95ad62c56a540873f124d27add91332cf800e5af9b9d26d99e19e06087abc31a`;
it retains per-event WPAD attribution, process identities and 22 source hashes.

BITS jobs are zero at `15:29:53.1405369Z` and `15:32:55.5803013Z`; no core
process remains and both captures are stopped.
`system-after-e610-smokes-events-v2.json` scans 2048 System records back to
October 26, covering `15:22:00Z` through `15:34:14.8117367Z`. It includes the
current boot's Event 12 positive control and the ordered
1074/6006/13/12/6005 sequence, with no new 41/1001/6008 in that interval and no
new dump observed. The earlier server-side StartTime query returned no records
despite the known boot and is not used as event-absence evidence; it is preserved
and superseded by v2.

`e610-final-health.json` extends valid observation on the same boot through
`15:40:51.7730761Z`, again with 2048 records covering the interval, the same boot
RecordId positive control and the complete normal stop/start sequence. There
are still no new 41/1001/6008 or dumps. Both ports remain `1.9.74.0`/`oem49.inf`,
service PID 5040 is Running/Auto/LocalSystem, and Chrome/capture/BITS/qemu are
zero. The owned driver-update task has been removed; evidence files and driver
packages remain. `post-e610-final-inspect.log` confirms App 5860/prod daemon
15568, retained `demo`/proxy/auth-active state, zero VMs/sessions and browser
Stopped. This inspect did not request another browser open.

Installation/ACL, startup WFP, the authorized normal-reboot interval, real-daemon
flow, both smokes/captures, renderer and cleanup criteria now pass. See
`e610-acceptance-results.json` and the public hardening receipt. This is the
recorded milestone-3 acceptance, not proof that `0x3D` is permanently resolved,
nor long-term stability or originating-cause proof. Earlier negative receipts
retain their original values. The user has not yet chosen the next milestone-4
task; real Claude login, account fingerprint/UI integration and the extra New
Tab remain separate work.

The Windows-only recipes now cover host proxy/external extensions, registry/GPO
and cloud enrollment, SSPI/SSO, WebAuthn/passkey management, notifications, host
installation/restart integration, browser-profile import, and early Crashpad/WER
handling. The user has since chosen to block **all managed Windows `file://`
loads**, including local files, after reviewing mapped-drive/reparse bypasses.
Both file-URL helpers now reject before their filesystem/file-access operations.
Recipe/source checks, final patch export and the candidate's own native compile
and 85-test run are complete; the guards still need browser runtime verification.
Unmanaged browsing and Mac are unchanged. Upload/download file dialogs retain their existing entry points and
are outside these URL guards, as are printing, download isolation, fixed settings
and device APIs. None of this establishes that all host interactions passed
runtime validation.
The guarded entries are `FileURLLoaderFactory::CreateLoaderAndStartInternal` and
`CreateFileURLLoaderBypassingSecurityChecks`; both refuse before resolving paths
or consulting `file_access` inside these helpers. Disk-backed extension resources
loaded through them are also refused. An extension route can still `stat` before
calling the helper; this is not a proof that every filesystem/reparse operation
outside these entry points is isolated.
See `docs/browser-windows.md` for exact scope and outstanding runtime gates.

`pins.py` reads the Windows version, revision and source-lock digest from
`../source-lock.json` and the approved official archive from `../archive-lock.json`;
no tool hard-codes a Chromium version. Upstream text files (`setup_toolchain.py`,
`.gn`, `rc.exe.sha1`) are compared with the pinned Git objects. Downloaded binaries
that Git cannot describe (`python3.exe`, `gn.exe`) are observed values recorded per
revision in `source-artifacts.json`.

The checkout lives in the short owner-only root `D:\cmcg-<first 16 id characters>`,
paired with the existing toolchain root `D:\cm-browser-core-gate\<id>` (private
Python, SDK, packaged toolchain, Kernel Job launcher). Both roots, plus registered
runtime roots, count against the same 70 GiB / 37 GiB policy.

```sh
python3 scripts/browser/windows-build/deploy_source.py create RUN_ID
python3 scripts/browser/windows-build/deploy_source.py start RUN_ID source
python3 scripts/browser/windows-build/deploy_source.py update RUN_ID   # only when no owned process runs
python3 scripts/browser/windows-build/deploy_source.py start RUN_ID TOOL [arguments]
```

`create` copies the shared preparation scripts, both locks and this directory into
`<short>\r\scripts\browser`. `start` launches `tool_entry.py` detached (hidden,
session 0) with a log in `<short>\logs`; the entry re-verifies every package hash
and drops the toolchain root's older copies from `sys.path`. Tools, in order:
`source` (add `--resume` for later attempts), `webrtc-archive`, `webrtc-extract`,
`webrtc-import` (only when the WebRTC Git fetch fails), `hooks` (`gclient runhooks`),
`sdk --reuse-extracted --toolchain-root D:\cm-browser-core-gate\<id>`, `toolchain`
(rehash the packaged toolchain and run the pinned `setup_toolchain.py` for x64/x86),
`activate`, `dispatcher` (native GN dispatcher for this checkout), `smoke`
(unpatched `gn gen` into `out\CmSmokeWindows`). The patched build continues with
`deploy_native.py RUN_ID`, then `native-apply --recipes <bundle>`, `native-run`,
`native-export`.

## 2026-10-25 spike flow (Chromium 157, superseded)

```sh
python3 scripts/browser/windows-build/deploy.py
python3 scripts/browser/windows-build/deploy.py --start RUN_ID
python3 scripts/browser/windows-build/deploy.py --sdk RUN_ID
```

The first command creates a new owner-only
`D:\cm-browser-core-gate\<random-id>` and records SHA-256 for byte-identical copies
of the source preparation and native patch tools. It bootstraps the fixed,
official Python 3.13.17 embedded distribution in that root. Only this private
Python's `_pth` changes; site import, global Python and global PATH stay unchanged.
Run `--start` and `--sdk` in separate command sessions. Both retain the original
70 GiB budget, 32 GiB free-space headroom and fixed 5 GiB margin. The source
wrapper measures the entire owned root, including SDKs and Python.

`prepare_entry.py` runs the copied `prepare.py --stage source` unchanged. It adds
only local `core.longpaths=true` to the fresh, officially pinned source Git
repository. It does not enable Windows' registry long-path setting. The active
2026-10-25 run used the original 59-file package; its local-Git setting was applied
with the separately hashed `configure_longpaths.py`. Future packages include that
helper and apply it automatically once `.git/config` appears. Future wrappers
also use `windows_space.py` cached directory-entry types and **fresh `os.stat`
lengths for every regular file** for logical-byte accounting. Directory size
cache alone returns zero for some open Windows writers and is not a valid live
budget measurement. The original copied `space_guard.py` is unchanged, hardlinks count
once per entry as before. Canonical roots and unsupported reparse points are
refused; official leaf file symlinks with targets inside the same owned root are
not followed or counted twice. The same budget
limits remain in force; this does not alter the active original 59-file run.

The first real run reached Chromium 157's main checkout but gsutil's ZIP
extraction exceeded Windows' 260-character path limit. `LongPathsEnabled` stays
unchanged. The authorized shorter root is `D:\cmcg-<first-16-id-characters>`.
`shorten_workspace.py` requires stopped owned processes, no preparation lock,
unchanged Git pins/tracked files, ordinary paths and a new owner-only root. It
copies the original small tool bundle byte-for-byte, moves only this task's source
and tool cache, rechecks pins/tracked files, and preserves the original failure
receipt/logs plus SDK in the old root. No junction, SUBST or global setting is used.
Copy `short_entry.py` and the current `windows_space.py` (as
`windows_space_extended.py`) to the old root before running the migration command:

```sh
python3 scripts/browser/windows-build/shorten_workspace.py RUN_ID
```

Run the old root's private Python with the new short root's `short_entry.py`
through the normal SSH runner. This executes the unchanged source preparation
tool with `--work-dir <short-root>/r/target/browser-engine/w`. All its space checks
count **both complete owned roots together** against the same 70 GiB/37 GiB
policy. The old `--start RUN_ID` entry refuses a migrated workspace to prevent
accidentally creating a duplicate long-path checkout. Accounting uses supported
Win32 extended path syntax only for filesystem enumeration after root validation;
it does not relax canonical-root/reparse checks or change registry policy.
`stage_short_retry.py` stages new versioned retry wrappers only after owned
processes and locks have exited, preserves the previous manifest, and rechecks
every original byte hash. The actual run retained the first 61 files and added
two wrappers, for 63 checked files; earlier failures and their logs remain intact.
The subsequent fresh-size/archive adapter supplement retains all 63 files and
adds three versioned wrappers, for 66 checked files. Its Windows open-writer
fixture observes cached size zero, fresh size 18 and a correct measured 18 before
closing the writer. Earlier cached-size snapshots are retained as limitations.
The subsequent 68-file manifest preserves those files and adds the explicit
runtime-root whitelist reader and the versioned source wrapper. Each registered
GUI fixture root must be a direct child of `D:\cm-browser-runtime-gate`, carry
its exact owner/run marker, and match the registered marker hash. Every guard
uses fresh sizes from both build roots and these exact same-task runtime roots.
No other task directory is searched. New runtime roots require explicit
registration; they are not discovered from the parent directory.

`portable_sdk.py` downloads only the locked Microsoft NuGet packages, verifies
their official catalog SHA-512 values, rejects unsafe archive paths/links, and
materializes an isolated SDK layout. `--reuse-extracted` checks every existing
file against the trusted packages; it does not blindly trust an earlier tree.
The x64 package's `c/um`, `c/ucrt` and `c/ucrt_enclave` fragments map into the
versioned SDK `Lib` directory.

The SDK probe can be copied and executed with the existing runner:

```sh
python3 scripts/browser/windows-build/copy_owned.py RUN_ID \
  scripts/browser/windows-build/sdk_smoke.cpp sdk_smoke.cpp
python3 scripts/browser/windows-build/copy_owned.py RUN_ID \
  scripts/browser/windows-build/sdk_smoke.py sdk_smoke.py
```

Run the private `python.exe sdk_smoke.py` through the normal SSH command tool.
Its child `vcvars64.bat` environment uses only the isolated SDK headers/libraries
and existing MSVC. Compiler include logs must contain no `10.0.26100.0` fallback.
The probe requires the real SDK's `NTDDI_WIN11_BR`; it never defines a replacement.

## Debugger component without installation

The three NuGet packages omit `Debuggers/x64`, which pinned Chromium explicitly
requires. `sdk_iso.py` downloads the exact official 28000.2270 SDK ISO inside the
owned Windows root. It never mounts the image or executes an installer. The
observed image SHA-256 is a receipt, **not** an independently published Microsoft
checksum. HTTPS origin plus valid Microsoft MSI/DLL signatures and exact numeric
versions provide the additional provenance checks.

The 2026-10-25 host's existing `tar.exe` only reads the ISO-9660 UDF notice.
The existing Mac `7zz` 26.04 successfully reads UDF. With an identical ISO in
`windows-build/.build/RUN_ID`, this command extracts just the fixed x64 debugger
MSI and its one selected embedded cabinet:

```sh
python3 scripts/browser/windows-build/extract_debugger_archive.py RUN_ID
```

Use `copy_owned.py` to copy the MSI and cabinet into the Windows root's
`debugger-source-sftp/`, and copy `msi_readonly.py` plus `sdk_debuggers.py` into
the root. Large artifacts use the existing SSH connection's normal SFTP subsystem,
with a new temporary destination and SHA-256 before an atomic rename. No `.ps1`
execution, policy bypass or installer execution is involved.

Run the private Python with `msi_readonly.py` and `sdk_debuggers.py` through normal
SSH commands. The former uses only `MsiOpenDatabaseW(..., MSIDBOPEN_READONLY)` and
metadata queries. The latter requires the Microsoft-signed MSI, exact File/Media
mapping, correct x64 SDK directory, fixed cabinet hashes, Windows `expand.exe`,
x64 PE headers, valid Microsoft DLL signatures and numeric version 28000.2270.
It excludes similarly named DLLs in `srcsrv`/`symproxy` and writes only the owned
SDK's `Debuggers/x64`. Existing extraction outputs cause refusal and are preserved.

`probe_toolchain.py` additionally checks exact official copies of the pinned
`build/vs_toolchain.py` and `build/gn_helpers.py`, then runs their real
`get_toolchain_dir` and `copy_dlls <owned-output> Release x64` commands. This
verifies upstream discovery and runtime materialization with VS2022 and the
private SDK. It does not claim GN, Chromium compilation or browser execution.

Windows157 WebRTC Git fetch failed four times with a Schannel TLS handshake
error. `webrtc_archive.py`, `webrtc_extract.py`, `windows_webrtc.py` and
`webrtc_import.py` use only the exact authorized official Windows157 source
object. The archive's Google generation/size/MD5, observed SHA-256, exact Git
DEPS/VERSION controls and per-file WebRTC tree manifest remain separate receipts.
Only the WebRTC tree is installed; no Mac156 source or certificate bypass is used.
Archive executable mode is recorded in the manifest, while Windows verification
checks ordinary single-link files, no reparse points, exact lengths and SHA-256;
Windows does not implement the POSIX executable permission check. The explicit
`git_revision_verified=false` limitation remains throughout source preparation.
The completed import contains 7,618 ordinary files and 105,474,787 bytes. The
streaming extractor bounds member count without retaining all `TarInfo` records;
the initial one-million-member refusal is preserved separately.

## Native build stages

The product core uses one combined patch exported on the Mac (`build/export_bundle.py --platform windows-x64`
after `build/apply_patches.py` and `product_patch.py --apply` on a fresh tree):

```sh
scp <patch> <user>@<host>:D:/cmcg-<id>/native-input/<name>.patch
python3 scripts/browser/windows-build/deploy_source.py start RUN_ID native-apply \
  --combined-patch 'D:\cmcg-<id>\native-input\<name>.patch' --sha256 <sha256>
python3 scripts/browser/windows-build/deploy_source.py start RUN_ID dotfile
python3 scripts/browser/windows-build/deploy_source.py start RUN_ID native-run --stage gen --production
python3 scripts/browser/windows-build/deploy_source.py start RUN_ID native-run --stage compile --production \
  --jobs 16 --target chrome --target cm_browser_bootstrap_unittests \
  --target cm_account_fingerprint_unittests --target cm_browser_network_unittests
python3 scripts/browser/windows-build/deploy_source.py start RUN_ID native-run --stage test --production \
  --target cm_browser_bootstrap_unittests --target cm_account_fingerprint_unittests \
  --target cm_browser_network_unittests
```

For an already-built tree, `native-delta` changes only files touched by a verified
delta. Stage it under the same run's `native-input`, update the copied tools only
while owned processes are stopped, and use full hashes:

```sh
python3 scripts/browser/windows-build/deploy_source.py update RUN_ID
python3 scripts/browser/windows-build/deploy_source.py start RUN_ID native-delta \
  --patch 'D:\cmcg-<id>\native-input\<delta>.patch' --sha256 <delta-sha256> \
  --from-combined <current-combined-sha256> --to-combined <new-combined-sha256>
```

It checks the current combined identity, applies with strict whitespace checks
and appends before/after hashes to the native history. Do not replay an old delta
against an advanced tree. Repeat the production compile and native test stages
after every source change. Keep the original `2aa87c46…` 85-test pass and the
`921fd5a7…` snapshot's completed 85-test run separate from the final
file-URL candidate's own completed production build and 85-test run. After tests, `core-package --output <new-folder>` requires a
completed production `chrome` build and packages its runtime files with a receipt;
it does not validate installed isolation. The test installer helper takes
`build_windows_test.sh <new-name> <packaged-core/browser>` and requires the browser
argument. Packaging and signing do not authorize installation or publication.

A one-time larger budget is chosen explicitly and only with the user's approval.
Defaults stay 70 GiB with 32 GiB free plus the fixed 5 GiB margin; above 70 GiB the
guard requires at least 64 GiB free, and 128 GiB is the ceiling. Put the options
before the action so the host check and the tool use the same values:

```sh
python3 scripts/browser/windows-build/deploy_source.py --budget-gib 128 --headroom-gib 64 update RUN_ID
python3 scripts/browser/windows-build/deploy_source.py --budget-gib 128 --headroom-gib 64 start RUN_ID \
  native-run --stage compile --production --jobs 12 --target chrome
```

`native-apply`, `native-delta`, `native-run`, `native-export` and `core-package` take
the same options directly and record the policy in their receipts. Host checks refuse
at the reserve before a package update or tool start, native stages keep rechecking
while they run, and `core-package` also refuses a copy that would cross the reserve.
It packages directly under the owned root, so the budget counts the new core.

`--production` builds with `cm_browser_gate_build = false` in `out/CmProd`. Keep that name short: a generated
Blink file reaches the 260-character path limit otherwise. Run `dotfile` before `gen`: V8's metagen calls
`gn desc`, which needs the owned interpreter dispatcher to find the private toolchain.

After the complete source receipt succeeds, `deploy_native.py RUN_ID` snapshots
the current network, fingerprint and bootstrap recipes with per-file hashes.
It requires the Windows debug-pipe tests and the confirmed `mincore.lib` import
library correction. Initial recipe snapshots remain preserved and unused.
The legacy recipe mode in `native_apply.py` generated LF patches against the
Windows157 spike; the current 156 flow uses the verified combined patch above.
Both retain source identities and every changed file's before/after hash.
`native_run.py` executes only explicit local-generator, GN, ninja or dedicated
gtest stages, preserving logs, XML results and combined-budget receipts.
These tools do not start a browser or claim the product gate has passed.

`probe_setup.py` additionally runs the unchanged pinned
`build/toolchain/win/setup_toolchain.py` against the portable SDK. This is a
separate check from the SDK compiler smoke and upstream DLL copying: GN may
exercise Visual Studio's SDK discovery differently. Any discovery failure is
preserved without registry changes or system SDK installation.
The observed installed-toolchain failure is preserved. `pack_toolchain.py`
copies the real private SDK and required VS2022 STL/DIA files into an owned
physical layout, then runs the unchanged upstream packaged-SDK entry. Its JSON
and CMD environments must pass the upstream equality check; source and copied
file hashes must agree. `pack_smoke.py` additionally compiles the real SDK probe
using the pinned Clang's `/winsysroot` path and checks the actual include log.
Only after complete source preparation may `activate_toolchain.py` create the
checkout's generated `build/win_toolchain.json` descriptor. It describes these
actual inputs and system runtime directories without inventing a Google hash.
All environment changes remain in child processes and all copies count toward
the same aggregate disk limit.

```sh
python3 scripts/browser/windows-build/collect_evidence.py RUN_ID
PYTHONDONTWRITEBYTECODE=1 PYTHONPATH=scripts/browser:scripts/browser/windows-build \
  python3 -m unittest discover -s scripts/browser/windows-build -p 'test_*.py' -v
```

`collect_evidence.py` retains bounded receipts, rechecks the copied source hashes,
and records scoped process IDs/I/O plus system SDK version names. It excludes
credentials, account identities and full process command lines. `.build/` is
ignored; sanitized evidence stays in the private repository and is not published.

## Running PowerShell and desktop evidence tools

`remote_powershell.sh` reads command text from stdin and runs it over SSH on the test PC
named by `CM_WINDOWS_TEST_HOST` (`<user>@<host>`). Its fixed encoded bootstrap
decodes the UTF-8 payload and invokes a `ScriptBlock`; it does not execute a `.ps1`
file or change execution policy. The test host's default `Restricted` policy is
preserved: do not add `Set-ExecutionPolicy` or `-ExecutionPolicy Bypass` when a
file invocation fails. A copied script can be read as text and invoked as commands:

```powershell
$source = [ScriptBlock]::Create([IO.File]::ReadAllText('D:\tools\net_capture.ps1'))
& $source -Action start -Folder 'D:\cm-browser-win\capture-<new-id>'
# Run this capture's test and unique DNS control, preserving their PID and name.
& $source -Action stop -Folder 'D:\cm-browser-win\capture-<same-id>' `
    -DnsControlName 'cm-smoke-<unique-id>.invalid' -DnsControlPid <caller-pid>
```

Capture commands run elevated through SSH/session 0. Browser smoke tests run in
the authorized interactive desktop session. `remote_desktop.sh '<cmd text using
%OUT%>' [seconds] [limited|highest]` creates its own GUID task and private evidence
folder, running as the desktop user in `CM_WINDOWS_TEST_USER`. The default `Limited` task uses
`C:\Users\Public\cm-agent\<GUID>` and grants the desktop user Modify access.
Only explicitly approved app-stop/installer operations use `highest`: their
folders live under the protected `D:\cm-browser-m3-tools-20261101` root, without
an unelevated user writer. The SSH owner precreates their output file, retaining
its trusted owner and ACL. Browser probes and smoke tests keep the default
`Limited` level. It removes only its own scheduled
task, preserving `gui-out.txt` and `task.json`; command failure or timeout is an
error. The accepted timeout is 1–540 seconds; allow 360 seconds for smoke cleanup.
No helper changes global script policy, moves focus or sends mouse/keyboard input.

For command-text execution of the smoke driver, preload the sandbox functions in
the same PowerShell session, then invoke the driver scriptblock:

```powershell
. ([ScriptBlock]::Create([IO.File]::ReadAllText('D:\tools\sandbox_probe.ps1')))
& ([ScriptBlock]::Create([IO.File]::ReadAllText('D:\tools\smoke_driver.ps1'))) `
    -Test opens_and_closes_the_real_core -Folder 'D:\cm-browser-win\smoke-<new-id>'
```

Use a fresh prepared folder for **each** smoke test, containing `cm_daemon_test.exe`
and `smoke-core.txt` pointing to the exact installed or staged core. The driver
refuses prior evidence, pre-existing core processes and core processes outside
its test lineage. Descendants are tracked by PID plus creation time, not just
executable path. `smoke-evidence.json` records readiness, the test result, capture
and cleanup; failures or remaining descendants return nonzero. `finally` requests
`smoke-close` and cleans up only the owned test process.
Driver v3 retains `Process.Handle` immediately after launch, refreshes after its
bounded wait and rejects a missing exit code; it never infers zero from a log.
For a pathless `chrome.exe` CIM row it retries at most three times, 100 ms apart,
requiring the same PID and creation time. A successfully confirmed absent PID is
stale; a live unidentified process, exhausted query failures or a changed
identity remains a failure with PID diagnostics. Limited Windows tests exercised
real cmd exits 0/42 and 48 process-identification behavior checks. They used
private cmd copies named `chrome.exe`, not genuine Chrome or other accounts.

`sandbox_probe.ps1` opens only known processes with
`PROCESS_QUERY_LIMITED_INFORMATION` and tokens with `TOKEN_QUERY`, rechecking
native creation time and executable. `sandbox.json` must contain at least one
renderer, with every renderer low integrity or `IsTokenRestricted`; AppContainer
state is recorded separately. Window capture verifies the owned process and HWND
and uses only `PrintWindow`. Failure, black pixels or timeout fail the test;
there is no desktop screenshot fallback and no activation/input.
Probe v2 uses `SetThreadDpiAwarenessContext` only on the current thread for physical
window coordinates, restoring its previous value in `finally`. Windows native
`Add-Type` compilation and both complete-window captures passed; no global DPI
setting was changed. The observed renderer result does not cover GPU tokens or
every retained native API.

## Trace validity and acceptance limits

`net_capture.ps1` requires a new local non-reparse folder and refuses an existing
`cm-browser-net` session. It verifies its receipt and active output path before
stopping a trace. Every `logman`, `tracerpt` and `netsh` result is checked and kept;
provider-enable failures, conversion failures and partial captures remain failures.
Keep `capture.json`, `commands.jsonl`, both process snapshots, ETL/XML, WFP output,
`net-summary.txt`, `net-report.xml` and failure history together. Artifact lengths
and SHA-256 values identify the files described by a completed receipt.

`net_capture_report.py <folder>` attributes events using creation/exit times and
process sequence numbers, retains 100 ns timestamp precision, and handles
ProcessStop's basename-only image without losing the original path. It separates
network send events, receives and connection attempts; WFP drops are separate
blocked attempts with their own snapshot range. ETW stack send events are not
packets observed on the wire (`wire_transmission_verified=false`).
Keep the default `\browser\chrome.exe` suffix when analyzing these captures:
Kernel-Process may report an NT device path rather than a DOS drive letter.
A DOS path supplied through `--program` does not establish that device mapping;
no matching process remains an invalid observation. Match the resulting process
identities with the smoke driver's evidence for the exact tested core.

A complete report requires observed browser lifecycles, boundary snapshots,
successful capture commands and known-zero `EventsLost` **and** `BuffersLost` in
the trace header. Missing/unknown loss data cannot establish zero loss; tracerpt
summary/report files remain available for inspection. An empty trace or zero
matching processes cannot pass. `observation_valid=false` returns exit 2, with
`network_passed=null` when no negative observation can settle the result; observed
browser sends or DNS events set `network_passed=false` even in an incomplete run.

The 2026-11-01 tool preflight completed capture/conversion with `EventsLost=0` and
`BuffersLost=0`, verified the DNS positive control, and rejected both an existing
folder and an existing session while preserving the original trace. No browser
was opened: the sole limitation was `no_program_process_observed`, with
`observation_valid=false` and `network_passed=null`. The sanitized
`capture-tool-preflight.json` proves collector behavior, not browser isolation.

Each capture also needs its own unique `.invalid` DNS positive control, with the
caller PID and name passed to stop. The observed Windows schema uses header PID
for caller events 3006/3008 and payload `ClientPID` for delegated service events.
The report requires matching control evidence on both sides; zero browser DNS
with no working DNS provider is not a pass. Watched queries by other programs are
reported separately; unrelated host DNS is not required to be zero.

Re-reading the old baseline found 20 Chrome processes, 24 mDNS sends (12 IPv4,
12 IPv6) and 912 receives: the old 936 count combined sends and receives. Header
loss counters were zero, but this capture had no DNS-provider events or complete
new receipt/control, so it cannot establish DNS containment. The separate old
DNS-check trace validates the PID schema, not the new core's isolation. Raw traces
stay in ignored `.build/`; commit only small sanitized receipts.

Neither a source check, successful compile, packaging, old baseline nor a single
`network_passed` field completes milestone 3. Installation/ACL/service checks,
real-daemon `PrepareBrowser`, both final smoke tests and renderer evidence passed
before reboot. The authorized BFE stop was denied and a normal reboot completed
under the user's accepted substitute procedure. Reboot preserved the six objects
but changed the current AppID, leaving zero matching current-core rules before
any App/browser launch. Preserve that original failure and the BFE denial. The
correction now passes full new-install security checks and both `cold1`/`reb1`
pre-App WFP proofs; neither a browser open nor manual Prepare repaired those
snapshots. However the controlled reboot produced a new `0x3D` report, so system
stability failed and its cause remains unknown. The later additional boot and
new dump are recorded separately; the completed new product/capture gates do not
remove that failure. `boot_rebind_passed=true` proves the WFP scope only, not a
stable normal reboot or complete milestone 3.
The subsequent `nic1` acceptance above supplies the new same-boot product,
capture and valid normal-reboot event interval after the separately authorized
E610 driver update. It passes this run's complete milestone-3 criteria while
preserving all earlier failures and the unknown long-term/cause limits.
Real Claude login and the extra New Tab remain milestone-4 work. Native APIs,
SSO/WebAuthn/notification/import UI, file-URL behavior and crash/WER have not each
received runtime verification; retained API entry points are not a blanket pass.
Installed Windows release binaries ignore `CM_HOME`, `CM_USER_HOME`, `CM_RUNTIME`
and `CM_SECRETS`; do not try to make a second installed-daemon fixture with them.
The direct `launch_bundle` smoke path does not exercise `availability` or
`PrepareBrowser`, so that service proof must come from the real daemon.

### Read-only service-start rebind evidence checker

The private, local-only helper is
`target/browser-src-156/evidence/m3-continuation-20261101/verify_wfp_rebind_m3.py`:

```sh
python3 -B target/browser-src-156/evidence/m3-continuation-20261101/verify_wfp_rebind_m3.py \
  --state <full-netsh-show-state.xml> --appid <current-api-appid.json> \
  --metadata <postboot-metadata.json> --old-keys <original-six-rule-proof.json>
```

It reads saved artifacts only and prints JSON; it makes no Windows API, service,
RPC, browser or network call and never writes an input. The original full XML
remains byte-for-byte intact while `wfpstate` plus appended `firewallState` are
wrapped in memory for parsing. It requires exactly six browser-provider filters,
one per expected layer, persistent/enabled block action and exactly one equal
AppID blob matching the current successful API result. Provider service binding,
persistent provider/sublayer ownership and the BFE dependency must match. Weights
are retained in raw evidence but not compared against a fixed value. The report
lists stale/unverifiable targets and old keys present/absent; it does not require
old keys or filter IDs to stay unchanged.

Metadata must bind `wfp_full_state_sha256` and `appid_json_sha256` to the actual
inputs, require `previous_boot_utc < boot_utc`, and, if supplied,
`reboot_request_utc < boot_utc`. It also checks boot/BFE/capture timestamp order,
Running/Auto BFE and SYSTEM runtime service, the expected image, and
`runtime_service_dependencies` containing BFE. Require an empty
`processes_before_wfp_export`, zero `qemu_count`, and explicit false values for
`browser_open_requested_by_probe` and `application_launch_requested_after_reboot`.
Optional after-snapshot and manual Prepare/rebind fields are checked when present.
Missing or conflicting evidence fails; a correct rule set after an earlier
browser open does not establish service-start success.

`policy_valid`, `observation_valid` and `boot_rebind_passed` are separate;
`network_passed` is always null because this tool performs no network test.
It does not read System event logs or dumps: even a true `boot_rebind_passed`
must be assessed alongside reboot stability evidence. This run's separate system
receipt contains a new abnormal event and remains a stability failure.
Exit 0 means the supplied evidence checks pass; failures return 2. Metadata marked
`evidence_kind=synthetic_fixture` can pass algorithm checks while remaining
`boot_rebind_passed=false`. The checker relies on the trusted capture procedure
and operator launch declarations, not a continuous boot trace or source
authentication. It does not replace installed file/ACL verification, product
flows, traffic capture, renderer evidence or complete milestone acceptance.

Three small fixtures cover new valid keys with changed weights, six current
rules plus one stale rule, and a correct set captured after browser open. Their
expected 0/2/2 results, timestamp boundary checks and the preserved real negative
snapshot are recorded in
`verify-wfp-rebind-m3-fixtures/execution-summary-v2.json` under the private evidence
base. Earlier inputs, summaries and the original reboot failure remain preserved;
these fixtures are not new real-machine acceptance.
