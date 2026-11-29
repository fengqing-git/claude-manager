# Account device and graphics projection

`patch.py` contains checked edits for the pinned Chromium source. `PATHS` names
existing source files and `ADDITIONS` maps new Chromium paths to these files.
It never edits a checkout, starts a browser, compiles, or changes user data.

The root integrator must register the six supplied headers in Blink platform's
source inventory, and the three supplied test sources in the standalone account
fingerprint unit-test target. The profile domains remain `CPU1` (`0x43505531`)
and `GPU1` (`0x47505531`). Existing Canvas/Audio v1 and RGBA8/FLOAT GPU v1
masks are unchanged.

## Readback and identity behavior

- CPU concurrency uses a stable common desktop count no greater than the real
  available count. The shared Navigator mixin serves Window and Workers.
- WebGL debug renderer labels retain the broad real vendor while hiding exact
  model/driver details. Unknown vendor strings become empty. WebGPU adapter info
  hides architecture, device, description, driver/backend/type/power preference,
  driver versions, memory heaps, and experimental subgroup-matrix details.
- Native normalized RED/RG/RGB/RGBA/LUMINANCE/LUMINANCE_ALPHA readbacks support
  signed and unsigned 8/16/32-bit components, float16/32, RGB10_A2, and RGB9_E5
  when the native implementation accepts that format/type pair. The RGB
  projection changes only the low color bits; alpha, signs, floating
  zero/subnormals/non-finite values, and completely empty pixels are preserved.
  RGB9_E5 preserves its shared exponent and zero component mantissas.
- RGBA/UNSIGNED_BYTE and RGBA/FLOAT use the original GPU1 implementation.
  The new normalized integer formats change at most one encoded bit;
  float16/32 change at most two low mantissa bits. Coarse RGB565, RGBA4,
  RGB5_A1, and R11G11B10F remain exact, shared standard quantizations.
- Integer framebuffer formats (`*_INTEGER`), depth, alpha-only readbacks,
  arbitrary WebGPU compute/storage buffers, and shader calculations remain
  exact. They are not made artificially unique. This recipe does not intercept
  `GPUBuffer.getMappedRange` or alter native GPU computation.
- WebGL 1/2 typed-array readback respects destination offsets and pack state.
  WebGL 2 PBO readback snapshots only the validated destination range, reads into
  private CPU memory with the PBO temporarily unbound, applies the same
  projection, restores the binding, and writes only that original range back.
  Prefix, padding, skip regions, and suffix retain their bytes. Allocation
  failure reports GL_OUT_OF_MEMORY; invalid reads preserve data and GL errors.
  This adds a synchronous copy cost.

## Consistent real-supported capabilities

Managed WebGL contexts share conservative dimension maxima: texture/cube-map/
renderbuffer 8192, 3D texture 2048, array layers 256, each bounded by the true
native maximum. The cached members are changed before mip levels are derived;
both public getters and existing texture/renderbuffer validation use those
same members. Vertex attributes, sampler counts, shader precision, and standard
extensions remain genuinely supported values; these require deeper compiler
and validation changes before they could safely use different limits.

Managed WebGPU exposes the pinned Dawn core tier-0 defaults for all 34 maximum
limits and two alignment limits in `account_webgpu_policy.h`, bounded by actual
support and retaining native Undefined sentinels. Examples are 8192 for 2D
textures, 256 MiB for buffer size, 128 MiB for storage bindings, and 256-byte
minimum buffer offsets. Adapter `requestDevice.requiredLimits` is checked
against the same published values before calling Dawn; valid requests still
reach native Dawn device creation, whose real requested/default limits enforce
resource and pipeline creation. Device getters keep those actual native limits.
The offline test compares every baseline against the pinned Dawn source.

The public feature set and required-feature validation share one policy. It
hides the four `chromium-experimental-*` names and the IDL's nonstandard
`texture-compression-unaligned`; all 24 standard feature names keep their native
support, including `shader-f16`, compression formats, `subgroups`, timestamp
queries, and standard format tiers. No unsupported capability is invented.

These shared standard capabilities and exact calculations can match across
accounts. Broad GPU vendors can also differ across machines. This is not a
claim that every possible GPU measurement has become unique. Unmanaged Chromium
keeps its original behavior. No JavaScript injection, network allowance, GPU
process seed channel, software-renderer switch, or sandbox exception is added.
Screen/DPR stays with the normal host display; integration owns device memory.

## Verification

```sh
python3 -B scripts/browser/fingerprint/device/test_patch.py
python3 -B scripts/browser/fingerprint/device/test_gpu_helpers.py
node --check scripts/browser/fingerprint/device/probe.js
```

The first checks source anchors; the second compiles only the pure helper
headers and checks pinned numeric definitions. Neither launches Chromium.
The supplied native gtests must also be compiled and run by the root.

`probe.js` installs `cmAccountDeviceProbe()` without network requests. The real
browser gate must exercise main/iframe and every applicable Worker path for
three dedicated accounts and repeat after clean restart. Require original
RGBA8/float32 PBO equality/canaries/pack/error checks; additional accepted
format/type pairs require the same checks plus invalid-offset preservation.
Coarse packed formats require exact uploaded values when their native read
pair is supported. Unsupported optional native pairs are reported explicitly
and must not be counted as executed coverage.

Require integer framebuffer exactness, WebGL texture maximum enforcement,
WebGPU request-limit rejection, actual device resource-limit enforcement, and
the exact `[7, 10, 13, 16]` compute result. Check metadata redaction and retained
standard features separately from per-account graphic hash stability and
differences. Source tests and pure helper tests do not establish this runtime
acceptance.
