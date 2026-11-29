# Canvas native transfer protection

This recipe covers direct HTML/Offscreen Canvas to VideoFrame, Canvas-derived
ImageBitmap creation and Offscreen transfer, immutable bitmap transforms and
structured clones, private ImageBitmap IPC, and Canvas capture snapshots. Native
Canvas rendering remains accelerated; managed readback/export obtains owned
pixels instead of using the unprotected one-copy capture optimization.

A private nullable origin marks Canvas provenance. Simple image crops translate
that origin; resize/flip/orientation changes retain provenance in a canonical
origin domain. VideoFrame visibleRect retains coded origin until copyTo adds the
selected rectangle. Native frame copy/wrap/merge/IPC preserves the nullable origin.
It is absent for user-buffer/ImageData, camera, ordinary video and remote frames.
The existing origin-clean checks remain before protected exports. The private
ImageBitmap tag rejects duplicate/out-of-range origins; ImageData rejects it.

Snapshots retain color type, premultiplication, color space, HDR metadata and
orientation. Canvas-derived VideoFrame storage is materialized with straight
alpha through Skia. Final native copyTo color/format conversion is followed by the
same account projection, including the shared-buffer asynchronous completion.
8-bit RGB/RGBA, BGRA and RGBX/BGRX (with X bytes preserved) and enabled RGBAF16 are
covered. Unknown tagged readback formats reject rather than pass unprotected
pixels. F32 snapshots are preserved where Skia supports them; this does not assert
that WebCodecs exposes a native F32 format. Capture/codec/asset lossy transforms
are not an unstrippable identity guarantee.

Private tagged bitmap IPC uses checked BitmapWithArbitraryBpp, origin, orientation
and HDR metadata to avoid stock N32 transport truncation. Unmarked IPC retains its
original N32/accelerated union tags and paths. Dimensions, byte sizes, formats,
origin and orientation are validated. A receiver makes its own pixel copy.

Integration registers account_canvas_transfer.{h,cc} in platform graphics,
account_canvas_video_readback.{h,cc} in modules/webcodecs and
account_canvas_bitmap_ipc.{h,cc} in core/messaging. Tests are 12 snapshot/projection,
3 bitmap IPC and 7 metadata/Mojo cases (22 total). Bitmap/Mojo tests require the
matching regenerated bindings and same-build Blink/media libraries. The isolated
helper can exercise pure SkPixmap cases against old libraries; mixed old/new SBI
ABIs are explicitly not a full native acceptance result.

probe.js is a separate bounded async expression. It returns real native/RGBA/P3
copyTo buffers, layouts, crops, source references, true F16 contexts/extended
ImageData inputs, clones and Worker transfers, Canvas capture and exact user-data
controls. It never opens hardware or Claude. Optional cross-origin security uses
only an exact example.com/org fixture path supplied by the driver. It reports
missing/rejected APIs rather than claiming success. validate.py independently
checks raw contents and coverage; actual multi-account Core acceptance remains
required after integration.
