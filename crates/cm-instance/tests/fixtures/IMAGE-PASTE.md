This fixture checks Claude Code image input and resume semantics inside an explicitly selected isolated Linux guest. It does not test CM's image transport or the physical Mac/Windows clipboard. Do not point it at an existing conversation directory or run it on the Mac host.

Copy `image_probe.py`, `image_api.py`, and `image_png.py` into one new private guest directory. The public executable identified on the Windows test guest is `/home/user1/.local/share/claude/versions/2.1.316`; the fixture verifies its version and records its SHA-256. It does not execute anything until explicitly invoked.

```sh
python3 -B image_probe.py \
  --claude /home/user1/.local/share/claude/versions/2.1.316 \
  --expected-version 2.1.316 \
  --output /tmp/cm-image-fixture-NEW-UNIQUE-ID
```

Use a new, nonexistent output directory for every attempt. The fixture creates an empty working directory, its own `CLAUDE_CONFIG_DIR`, a unique session ID, a legal PNG containing unique pixels, and settings disabling hooks. The only tool in the CLI inventory is `Read`, with an explicit permission for this fixture's generated PNG; the API never returns a tool call. Keeping `Read` present matters because removing every tool can disable file attachment parsing itself. This is an application-level fixture, not an OS filesystem sandbox. It does not set or modify `HOME`, `home`, `CODEX_HOME`, or the real user directory. `--bare`, empty setting sources, and an empty strict MCP configuration disable discovery. The environment is constructed from scratch, carries only a dummy key, and points the Anthropic API and HTTP/HTTPS proxy at a loopback server. Nonessential traffic, telemetry, error reporting, and updating are disabled. The server returns fixed local SSE text and never invokes a model. Maintain the guest's network restrictions; this script is not a packet-capture proof that every CLI transport honors proxy variables.

Isolation relies on the official documented contract: [the configuration directory](https://code.claude.com/docs/en/claude-directory) also relocates `.claude.json`; [credential management](https://code.claude.com/docs/en/authentication#credential-management) relocates `.credentials.json`; [bare mode](https://code.claude.com/docs/en/headless#start-faster-with-bare-mode) does not read OAuth credentials, the system keychain, global hooks or auto-discovered MCP; and [Anthropic profiles](https://code.claude.com/docs/en/authentication#anthropic-profiles-and-federation-credentials) are skipped in bare mode. The interactive bare-mode MCP restrictions are complete from v2.1.286 onward. The exact 2.1.316 npm artifact contains only a native wrapper, so this preparation does not claim a native binary syscall audit. Review before running; use an existing guest sandbox or a private mount namespace if kernel-enforced denial of real user files is required.

It opens only its own PTY, pastes the PNG path using the same bracketed-paste bytes as CM, and requires a new `[Image #1]` chip before pressing Enter. The dummy API must then receive real image content with the matching pixel SHA-256; a textual path never passes. It requires embedded image content in the new session's transcript, removes only its own unchanged PNG, resumes that specific session with a synthetic prompt, and requires the same image pixels in the second local API request. Image byte hashes and pixel hashes are both recorded because Claude may re-encode the PNG.

Do not replace `--tools Read` with `--disallowedTools '*'`: removing the Read capability can also disable attachment parsing and invalidate this test. The Read-only fixture has passed against the official Linux 2.1.316 executable: a bracketed image path became a chip, the API received its pixels, and resume retained those pixels after removal of the original PNG. A private clipboard-helper experiment was retained outside the source fixtures and is not needed by this path.

All logs and the final `receipt.json` stay inside the new output directory. The fixture stops only the CLI process group it created. Onboarding or unexpected prompts fail instead of accepting permissions, logging into an account, or changing existing settings. A failed or unexecuted fixture must not be reported as a pass, and successful PNGs in CM must remain retained until the transcript/resume checks actually pass. After this semantics check, run a separate CM integration check using a fresh account/profile and `SessionControl::paste_image`; this fixture's `cmImageTransport` and `physicalClipboard` flags remain false.

The preparation tests use only generated PNGs and a local fixed API and do not run Claude:

```sh
python3 -B -m unittest -v test_image_probe
```

CLI flags and image input are documented in the official [CLI reference](https://code.claude.com/docs/en/cli-reference) and [image workflow](https://code.claude.com/docs/en/common-workflows#work-with-images).

`image_draft_probe.py` is a separate, explicitly invoked diagnostic for unsent drafts. Copy it beside the same three fixture modules and use the same arguments with a new output path. It first creates its own text-only conversation using the fixed local API, attaches an image without submitting it, then sends SIGHUP only to the owned Claude process group to model a PTY disconnect. It checks whether that draft returns while the original is still intact. If it does, it preserves the original under a different owned filename and checks restoration plus actual API pixels with the original path absent. `cleanupSafeOnSessionEnd` is a version-specific observation, separate from `passed`; false means production must retain the draft's source. It never reads or changes the physical clipboard and does not run unless explicitly selected.
