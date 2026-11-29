This is an explicitly invoked CM image-transport acceptance test using a fresh private Mac VM. It does not read the physical clipboard, start a model, use an installed account, or install an App. The ignored runner only connects to an already prepared private daemon and refuses to start an account. Preparation and VM shutdown belong to the operator.

The combined creator case, `fresh_vz_fixture_runs_real_image_transport_and_shuts_down`, performs preparation and the same acceptance in one owned scope, and shuts down only its new daemon and VM in all normal/error paths. It remains ignored and must be explicitly selected. No code in these fixtures is executed merely by building the test.

The native test is `real_cm_image_paste_keeps_two_images_and_resume_after_cleanup` in `cm-daemon/tests/real_image_paste.rs`. Build with `--features fake`; that feature bypasses membership for this fixture, while the runner explicitly requires the real runtime. The creator uses `RuntimeChoice::Virtualization` and a reviewed signed private helper via `CM_VMHELPER`, so normal bundled-package discovery runs. `RuntimeChoice::Hypervisor` deliberately supplies no offline packages and is unsuitable for this offline creator. Never use `FakeHypervisor`. Preserve the helper signature, actual VM process and boot evidence separately. This acceptance is labeled `macos-vz-linux-arm64`; it is not Windows runtime acceptance.

For the combined creator, review and write a private seed file using the actual public asset paths. `fixtureRoot` must not exist. The creator requires at least 84 GiB free before allocating the 16 GiB VM disk, preserving at least 64 GiB of headroom. It validates every offline package against the compiled arm64 lock, the public CLI against its official hash/size, the existing helper against the reviewed hash and `codesign --verify --strict`, and the public Debian 20261001-2618 raw disk against its pinned SHA-512 before cloning. The public source disk is checked again after the private clone; no existing image or VM disk is modified.

```json
{
  "fixtureRoot": "/Volumes/Data/Developer/rust/claude-manager/target/mcp-native-fixtures/cm-real-image-REPLACE_WITH_32_LOWERCASE_HEX.noindex",
  "nonce": "REPLACE_WITH_32_LOWERCASE_HEX",
  "baseComponents": "/Volumes/Data/Developer/rust/claude-manager/target/spike/instance/components/linux",
  "helper": "/Volumes/Data/Developer/rust/claude-manager/target/release/cm-vmhelper",
  "helperSha256": "REPLACE_WITH_REVIEWED_HELPER_SHA256",
  "publicCli": "/Volumes/Data/Developer/rust/claude-manager/target/mcp-native-fixtures/image-cli-arm64-4c4dadb321e14ab9825e048f00fcf8e7/claude",
  "offlinePackages": "/Volumes/Data/Developer/rust/claude-manager/target/linux-packages/arm64"
}
```

The single command for the combined case is:

```sh
CM_IMAGE_PASTE_CREATOR_CONFIG=/absolute/owned/creator-seed.json \
CARGO_TARGET_DIR=target/agent-mac-mcp-fix \
cargo test -p cm-daemon --features fake --test real_image_paste \
  fresh_vz_fixture_runs_real_image_transport_and_shuts_down -- \
  --ignored --exact --nocapture
```

For the actual reviewed binary, build with `--no-run`, copy that test executable into a new immutable location and sign it with the existing approved identity before invoking the exact ignored filter. The VM helper itself must already have its valid virtualization entitlement; the fixture neither changes entitlements nor installs another helper. A fixture App may place the test executable under its own `Contents/MacOS` and supply its own signed resources for later independent acceptance; this test does not launch an installed App.

The creator uses only a loopback `MockSocks` that answers fixed DNS/metadata probes and refuses every other CONNECT without forwarding it. It creates a private Dev database, a memory secret store, a fresh host-home/shortcut directory, a sole 2 CPU/2 GiB/16 GiB account with conversation sharing off, and an empty shared project. It starts the real VZ VM. `image_public_cli.py` receives the exact pinned public binary over the ordinary CM shell stream, hashes it while writing, installs only its new guest-user version file and symlink, and verifies `--bare --version` with its own empty config. It never resets `HOME`. The unchanged product installer recognizes that working executable and the unchanged provisioning pipeline verifies it and writes its normal success marker. No marker is fabricated, no network installer succeeds, and the existing offline package path remains unchanged. The creator then runs the same real CM image acceptance and stops its owned daemon/VM, preserving all artifacts and the new fixture disk for review.

Prepare a new private directory named exactly `cm-real-image-<32 lowercase hexadecimal nonce>.noindex`, mode `0700`. Use only new `Options.home`, `ShortcutOptions.home`, `Paths::with_root(Profile::Dev, ...)`, and an in-memory secret store. Its sole account must have a name starting with `Owned image fixture`, conversation sharing and host synchronization disabled, no MCP grants, and zero sessions. The sole shared project is a new empty directory inside this fixture. The VM must already be running with genuine provisioning complete. Do not fabricate setup markers, point at a production daemon, reuse a user VM disk, or allow external model requests.

The public Linux arm64 Claude Code executable is pinned to 2.1.316, size `328459544`, SHA-256 `55cdb8e162d190432696ea54010e0fca2e18d06fa7a7127fd563b9ffd4f22624`. Obtain it from the [official manifest](https://storage.googleapis.com/claude-code-dist-86c565f3-f756-42ad-8dfa-d59b1c096819/claude-code-releases/2.1.316/manifest.json) and its `linux-arm64/claude` artifact. Prepare the official executable and the normal `.local/bin/claude` symlink inside this new VM. The controller requires that symlink to resolve exactly to the supplied public executable.

Write `fixture.json` inside the new fixture root:

```json
{"nonce":"REPLACE_WITH_32_LOWERCASE_HEX","scope":"isolated-cm-image-real-vm"}
```

Write a private config using these fields. Replace every example path and UUID with this fixture's actual values; `project` must be shared at the identical guest path.

```json
{
  "fixtureRoot": "/Volumes/Data/Developer/rust/claude-manager/target/mcp-native-fixtures/cm-real-image-REPLACE_WITH_32_LOWERCASE_HEX.noindex",
  "nonce": "REPLACE_WITH_32_LOWERCASE_HEX",
  "daemonDataDir": "/Volumes/Data/Developer/rust/claude-manager/target/mcp-native-fixtures/cm-real-image-REPLACE_WITH_32_LOWERCASE_HEX.noindex/data",
  "instance": "REPLACE_WITH_NEW_FIXTURE_ACCOUNT_UUID",
  "project": "/Volumes/Data/Developer/rust/claude-manager/target/mcp-native-fixtures/cm-real-image-REPLACE_WITH_32_LOWERCASE_HEX.noindex/project",
  "cliPath": "/home/REPLACE_WITH_FIXTURE_USER/.local/share/claude/versions/2.1.316",
  "cliSha256": "55cdb8e162d190432696ea54010e0fca2e18d06fa7a7127fd563b9ffd4f22624",
  "runtimePlatform": "macos-vz-linux-arm64"
}
```

After reviewing the fixture and obtaining authorization to run that new VM, execute only the ignored case:

```sh
CM_IMAGE_PASTE_ACCEPTANCE_CONFIG=/absolute/owned/config.json \
CARGO_TARGET_DIR=target/agent-mac-mcp-fix \
cargo test -p cm-daemon --features fake --test real_image_paste \
  real_cm_image_paste_keeps_two_images_and_resume_after_cleanup -- \
  --ignored --exact --nocapture
```

The runner opens its own non-TTY CM shell stream and stages only the public Python fixture modules into a new random guest directory. That controller temporarily preserves and replaces only this fresh VM's public `claude` symlink with a launcher. The launcher executes the unchanged official binary with a new environment: private `CLAUDE_CONFIG_DIR`, a dummy key, local fixed SSE API/proxy, no `HOME` override, hooks disabled, empty setting sources, strict empty MCP, and only the Read tool. No global clipboard helper or system package is installed. The original symlink is restored in `finally`; an unexpected replacement is preserved and reported as a failure.

The actual Claude stream uses `Program::Claude`, and PNGs travel through `SessionControl::paste_image`, the daemon decoder, the captured account SSH client, its private guest files, and its PTY. The first image must receive its matching `ImagePasted` acknowledgment and become `[Image #1]` before any Enter or API request. The second image is followed by text and Enter immediately after its transport acknowledgment; one API request must contain both distinct synthetic pixel hashes. This deliberately checks that ordinary input stays ordered behind the image operation. A helper acknowledgment or textual path alone cannot pass.

Both image files must have private modes while the session runs. After normal Claude exit and complete stream EOF, only its own upload directory must disappear. Both images must remain embedded in the fixture transcript and in a real `--resume` request to the same fixed local API after that cleanup. The controller must then restore its symlink and exit with complete EOF. The runner does not stop the daemon or VM.

Artifacts go to a new `acceptance/` directory inside the private fixture root: original synthetic PNGs, raw PTY output, controller output, and a receipt with runtime platform, guest boot ID, public CLI hash, source hashes, test-executable hash before and after, API pixel receipts, cleanup, and EOF results. Failed artifacts remain for diagnosis. `cmImageTransport=true` is only a passed real run's evidence; the physical clipboard and external model flags remain false. A build, parser unit test, or CLI-only probe is not this acceptance result.

## Native macOS CLI Control+V

The separate ignored case `fresh_vz_fixture_runs_host_cli_control_v_and_shuts_down`
reads the current macOS image pasteboard without writing to it. Add `hostCli` and
`hostCliSha256` to the creator seed, pointing to the reviewed standalone macOS
`cm` executable outside an App bundle. Use a new fixture root for each run.

This case sends byte `0x16` to a real macOS PTY running `cm claude` against the
private daemon and real VZ guest. The unchanged official Linux Claude must show
`[Image #1]`; its sole private upload must match the native capture's PNG hash,
size and dimensions. The test never submits the image prompt. It checks zero
model requests, normal CLI exit/EOF, controller EOF and launcher restoration;
the creator stops its own daemon and VM. No existing account or production
daemon is used. Missing or changed clipboard data fails rather than replacing
the pasteboard.

Results are in `cli-acceptance/receipt.json` and `creator-receipt.json`. Only
image hashes and dimensions are logged, not clipboard image bytes. These results
cover the host CLI path, not a WKWebView or desktop shortcut.
