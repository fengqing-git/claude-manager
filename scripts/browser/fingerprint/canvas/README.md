# Native Canvas readback coverage

`account_canvas_readback.cc` extends the existing account fingerprint. Opaque
RGBA8/BGRA8 keeps the exact version-one coordinate mask. Nonzero-alpha unorm8
colors are projected on their representable premultiplied grid and converted
back to unpremultiplied colors. Alpha stays unchanged and visible premultiplied
color changes by at most one unorm8 step. Fully transparent pixels and row
padding stay unchanged. Crop origins use the existing global canvas coordinates.

Float16, normalized Float16 and Float32 keep their native storage format,
colorspace and dynamic range. A finite normal RGB component changes by at most
one representation ULP. Zero, subnormal, infinity and NaN components retain their
bits. Alpha is not projected. The normalized Float16 upper endpoint stays one.
Projection is idempotent within each format; cross-precision comparison must
account for normal representation/quantization, not demand identical byte arrays.

`ApplyAccountFingerprintToPixmap` is shared by getImageData and existing image
export hooks. Export makes a private unpremultiplied copy when the source is
premultiplied. It does not alter the drawing surface or downgrade HDR to unorm8.
Opaque image metadata is retained. The public ImageData formats in the pinned
IDL are rgba-unorm8, rgba-float16 and rgba-float32; other Skia image formats are
not claimed as additional protected Canvas formats by this recipe.

`canvas/patch.py` extends a previously prepared fingerprint baseline through
the product layer (`scripts/browser/product_layers.py`), where it runs before
`build_edits`. It registers the added source/test files, updates the prior
getImageData hook, and adds the audio analyser hook. The standalone base
fingerprint generator also includes these additions for fresh source checkouts.

`probe.js` is an async function expression. It uses owned 16x4 drawings and
returns actual byte arrays for repeated/cropped reads, PNG blob/data URL, and
PNG decode. Window probes cover HTML and OffscreenCanvas; Workers use
OffscreenCanvas. Unsupported storage formats and execution failures remain
explicit. Optional `{hdr:true}` requests a display-p3 float16 drawing surface
and reports the actual context attributes. When exposed, it draws a real F16
ImageData containing values above one and below zero, and reports that input
region separately. Readback and PNG decoding use the actual context colorspace.
Standard PNG encoding may clamp extended values; it is not an HDR-lossless
roundtrip claim. It never declares overall acceptance.

The six C++ tests cover opaque version-one compatibility, cross-account and
crop behavior, every alpha/color boundary, invalid layouts, float special values
and range/ULP preservation. The Python checks are source-contract tests only;
actual browser execution and PNG/HDR behavior remain root integration gates.
