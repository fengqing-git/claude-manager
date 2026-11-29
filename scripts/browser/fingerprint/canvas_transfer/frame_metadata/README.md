# Private Canvas frame provenance

`patch.py` declares five native source targets and two additional unit-test files.
It never edits Chromium, changes account data, launches Core or opens hardware.
Root owns recipe registration, generated Mojo bindings, GN and final compilation.

`VideoFrameMetadata::account_canvas_origin` is an optional `gfx::Point`, null by
default. It records the Canvas projection coordinate of coded pixel `(0,0)`.
Native copy/move, `MergeMetadataFrom` and `WrapVideoFrame` retain it; applying a
visible crop does not add that crop to the coded origin a second time. Texture
metadata cleanup does not remove provenance. No JavaScript dictionary, CLI,
account seed or public capability is added.

`IsAccountCanvasOriginValid` permits signed coordinates within
`±(media::limits::kMaxDimension*2)`. `OffsetAccountCanvasOrigin` validates both
inputs, adds in `int64_t`, checks the result and returns null on invalid input
or overflow. A caller must retain provenance by choosing a canonical `(0,0)`
origin when an unsupported transform/crop needs a new projection domain.

The optional Mojo field is appended with `MinVersion=1`. Older frames remain
unmarked. Native deserialization rejects malformed points and out-of-range
coordinates before assignment. The field is private frame transport metadata,
not WebCodecs metadata or a web-provided flag.

Run `python3 -B scripts/browser/fingerprint/canvas_transfer/frame_metadata/test_patch.py`
for pinned source contracts and an isolated native arithmetic test against the
actual `gfx::Point` headers. It does not compile Chromium or validate IPC execution.
The additional native tests cover copy/move/merge, true frame wrapping, unmarked
controls, signed bounds, overflow and real Mojo wire roundtrips/truncation. Root
must compile and execute them after generating the updated bindings; source
checks and the arithmetic test do not establish that those integration tests pass.
