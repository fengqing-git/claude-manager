# Native font, speech and media privacy

`patch.py` describes checked edits against the prepared, pinned Chromium source.
It does not edit that source or run a build. `ADDITIONS` maps Chromium-relative
destinations to the new files here; `PATHS` and `apply(path, source)` describe
existing-source edits. Reapplication, missing anchors and ambiguous anchors
are rejected.

The profile domains are Font `0x464e5431`, Voice `0x564f4931` and Media
`0x4d454431`, using `AccountFingerprint::ProfileWord`. Existing Canvas and
OfflineAudio algorithms are unchanged.

## Font sources and real layout

The macOS `CTFont` to `SkTypeface` factory validates the actual source used,
including direct CSS family matching, `local()`/PostScript matching and glyph
fallback. Ordinary system fonts remain available. A fixed per-account subset
of 25 optional, common families is chosen without modifying font measurements.
The family array is append-only for the existing algorithm version.

Direct font matching and Font Access enumeration permit only protected
`/System/Library/Fonts/` sources. Actual glyph fallback also permits strictly
structured OS Font assets under
`/System/Library/AssetsV2/com_apple_MobileAsset_FontN/`. This distinction prevents
downloaded system font packs from becoming an additional enumerable set while
preserving non-Latin fallback.

`system-ui` CJK fallback also permits only the OS-reserved `PingFangUI.ttc`
in `FontServices.framework`. CoreText returns its `Resources/Reserved/` alias;
that one exact alias must resolve to the known `Versions/A/Resources/Reserved/`
file before the normal protected-source checks. Other private-framework files
are rejected, and this font is not exposed through direct matching or Font Access.

Validated files and every canonical ancestor must be ordinary directories/files,
not symlinks,
and cannot be group/world writable. The Font asset namespace and its ancestors
must be root-owned. Each `.asset`, its `AssetData` directory and font file must
have one consistent owner different from the App user. This preserves the OS
asset service's protected ownership without hard-coding its UID or asking the
renderer sandbox to access the user database. Failure to validate a source
rejects it. Accessibility inside the unchanged native sandbox still requires
runtime validation.

The internal `CTFont` factory may run during platform initialization, before a
renderer requires configuration; `CurrentAccountFingerprintIfConfigured()` is
then null and now behaves exactly like `CurrentAccountFingerprint()`. Once a
renderer requires configuration (it applies the account seed in the same
startup step), both platform-font and font-data cache lookups revalidate the
actual source, including cache hits, with the account profile or, if the seed
never arrived, the fixed neutral profile. The CSS and Offscreen font selectors
no longer abort as configuration guards. Integration invalidates the renderer
font cache once after seed configuration and outside the seed lock.

`queryLocalFonts()` retains the normal permission check, filters through the
same actual unique-name lookup and obtains English NameID 1, 2 and 4 from the
font's existing HarfBuzz face. Names are limited to 512 UTF-8 bytes and the name
table to 1 MiB; missing/invalid English records are omitted. Full names retain
their OpenType meaning. The existing `FontMetadata.blob()` also uses the same
filtered FontCache lookup.

Remote `@font-face` data remains normal. DOMRect, SVG and Canvas TextMetrics
continue to reflect actual shared font shaping/layout. They are not given
independent getter noise. Shared engine geometry constants and common system
font/emoji metrics are intentionally allowed to match across accounts.

The sections above describe macOS. `windows_patch.py` is a separate recipe that
only the Windows product layer selects, so the Mac recipe, its 25-family array and
its rendered output stay byte-identical.

## Windows fonts

Every managed Windows account masks about half of a separate, append-only optional
list (`account_windows_fonts.cc`): one `ProfileWord` bit in domain `0x464e5457` per
family. Names are compared after removing case, spaces, `-`, `_` and trailing style
words, so `Candara Light` and `candara-light` share `Candara`'s decision and every
Sitka optical size shares one bit. Families that a script depends on or that Blink
needs as a last resort are never listed, such as Arial, Segoe UI, Microsoft
JhengHei/YaHei, Malgun Gothic, MS Gothic, SimSun, Nirmala UI and Myanmar Text.

On this Chromium, renderers on Windows reach fonts through `FontDataServiceImpl`,
not `DWriteFontProxyImpl`: `IsFontDataServiceEnabled()` is always true there. So
the browser enforces the policy in the font data service and, for `local()`, in
`MatchUniqueFont`. The other `DWriteFontProxy` methods have no managed caller and
return nothing. Font Access enumeration applies the same filter in the browser, and
Blink's `FontCache::GetFontPlatformData` adds a fail-closed family check that also
covers cache hits. The browser receives the seed from the private control frame;
an unmanaged browser never configures it, and all these checks then pass.

| Lookup | Mask | System-folder source |
|---|---|---|
| CSS `font-family` (`MatchFamilyName`) | yes | yes |
| `local()` (`MatchUniqueFont`) | yes | yes |
| `queryLocalFonts()` and its blob | yes | yes |
| Glyph fallback (`MatchFamilyNameCharacter`) | no | yes |
| Default typeface (`LegacyMakeTypeface`) | yes for a named family | yes |

Glyph fallback is not masked, so text with only one covering system font stays
readable. A masked family used as the fallback's base is removed first; otherwise
it would answer for its own glyphs and defeat the mask. When the browser's fallback
face belongs to a masked family, Blink builds it directly instead of looking it up
by name. Measurements are never altered.

A font file must be a direct child of `GetSystemWindowsDirectoryW()\Fonts`.
Fonts under `%LOCALAPPDATA%\Microsoft\Windows\Fonts`, cloud fonts and fonts from any
other folder are refused. The path is normalized first; UNC and device prefixes,
NTFS streams, 8.3 aliases, dot segments, trailing dots or spaces, and subfolders
are refused. The real file must then not be a folder, a reparse point (WOF-compressed
system files are the one exception, as they redirect nothing by name) or a cloud
placeholder, and its final path must equal the checked path. Hard links are allowed
because system fonts are commonly hard-linked to WinSxS.

The renderer sandbox cannot read font paths, so source limits exist only in the
browser. The account mask exists in both places.

## Speech

Each available local language retains one real voice, chosen
deterministically without relying on enumeration order. Names and URIs visible
to websites are fixed account aliases. Original backend names remain private
native data and are used by `setVoice` and actual speech requests. No
nonexistent voice is added.

Remote voices are not enumerated or permitted for managed speech. The account's
application language chooses the default voice. Exact locale
matches take precedence over another locale of the same language. An
unsupported language does not cause the host's default voice to be advertised
as the account default. A request with no explicit voice/language also uses
the account language. Other actual available local languages remain usable.
If there is no available local voice for the requested language, the request
produces a speaking error rather than falling back to an OS or remote default.

## Media devices

Only nonempty, authorized device labels are replaced with account/device
aliases. Empty labels stay empty. Device IDs, group IDs, device count,
permissions, actual capabilities and `getUserMedia` constraints are unchanged.
`MediaStreamTrack.label` uses the same settings device ID to preserve the
explicit-device pairing. User-generated sources without a device ID retain
their original labels.

## Integration and tests

Add font policy/name `.cc` and `.h` files to Blink platform sources and add the
font-source `.mm`/`.h` files only in its macOS source list. Add speech helper
sources to `modules/speech/BUILD.gn` and media helper sources to
`modules/mediastream/BUILD.gn`.

Windows replaces the macOS font-policy tests with
`fonts/win/account_font_policy_win_test.cc` in `cm_account_fingerprint_unittests`. It
checks seeds, normalization, required families and rejected paths, and runs the real
`FontDataServiceImpl` against the host's DirectWrite fonts.

There are 22 native gtests on macOS: seven font-policy tests, four real OpenType name
tests, seven voice-selection tests and four media-alias tests. Font-policy tests
can join the existing account-fingerprint unit target. Name/speech/media tests
require Blink platform/module, HarfBuzz/WTF and normal Blink test initialization
as appropriate. These test files have not been compiled or executed by this
subtask.

The macOS font-policy regression also asks CoreText for real `system-ui` CJK
fallback, requires nonzero glyphs and validates its actual source against the
fallback policy. It does not replace the renderer-sandbox DOM/SVG/Canvas checks
or screenshots proving readable CJK with `system-ui` at runtime.

```sh
python3 -B scripts/browser/fingerprint/rendering/test_patch.py
```

The offline tests check application anchors, source boundaries, same
lookup paths, backend voice routing, permission/ID preservation, parser
limits and the Windows recipe boundaries. They do not prove browser behavior.

Runtime acceptance must check real main/iframe/worker font results, non-Latin
layout, local-font permission/metadata/blob consistency, remote web fonts,
actual speech start/end or explicit error, and device-ID to capture pairing.
Use owned fake media devices for automatic capture tests unless the user
specifically authorizes real camera/microphone access. Passive enumeration
must not request those permissions.

`probe.js` is an async function expression to evaluate only in an owned
diagnostic fixture. It supports documents, iframes and workers. Its passive
default checks multilingual Canvas metrics, DOM/SVG geometry consistency,
optional-font measurements, Speech aliases/default language and media labels.
Optional `fontUrl` must be a same-origin HTTPS path below
`/__cm_fingerprint/` and can be fulfilled with one local diagnostic fixture.
`localFonts`/`localFontBlob` explicitly opt into preauthorized fixture font
enumeration and a bounded common-font blob. `speak` also requires
`dedicatedFixture`; it uses volume zero and records start/end/error/timeout.
Capture runs only with all of `dedicatedFixture`, `fakeMedia` and
`fakeMediaAttested` true. The harness must verify actual fake-device startup
before passing that attestation; the JavaScript cannot prove a native flag.
Every obtained stream is stopped, including a late result after timeout.

Native CoreText and speech APIs also interact with OS services. A capture
limited to Core/helper PIDs cannot prove that system services performed no
font download or remote TTS traffic. Preserve that limit until separately
validated; this patch itself does not initiate downloads or add network APIs.
