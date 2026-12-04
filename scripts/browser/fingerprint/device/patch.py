"""Checked renderer edits for account hardware and GPU readback privacy."""

from pathlib import Path

if __package__:
    from . import capability_patch
else:
    import capability_patch

HERE = Path(__file__).resolve().parent
PLATFORM = "third_party/blink/renderer/platform/"
CORE = "third_party/blink/renderer/core/frame/"
MODULES = "third_party/blink/renderer/modules/"

ADDITIONS = {
    PLATFORM + "account_device_profile.h": HERE / "account_device_profile.h",
    PLATFORM + "graphics/account_gpu_profile.h": HERE / "account_gpu_profile.h",
    PLATFORM + "graphics/account_gpu_labels.h": HERE / "account_gpu_labels.h",
    PLATFORM + "graphics/account_webgpu_policy.h": HERE / "account_webgpu_policy.h",
    PLATFORM + "graphics/account_gpu_color_format.h": HERE / "account_gpu_color_format.h",
    PLATFORM + "graphics/account_gpu_readback.h": HERE / "account_gpu_readback.h",
    PLATFORM + "account_device_profile_test.cc": HERE / "account_device_profile_test.cc",
    PLATFORM + "account_gpu_capabilities_test.cc": HERE / "account_gpu_capabilities_test.cc",
    PLATFORM + "account_gpu_format_test.cc": HERE / "account_gpu_format_test.cc",
}

PATHS = (
    CORE + "navigator_concurrent_hardware.cc",
    MODULES + "webgl/webgl_rendering_context_base.cc",
    MODULES + "webgpu/gpu_adapter_info.cc",
    MODULES + "webgl/webgl2_rendering_context_base.cc",
    MODULES + "webgpu/gpu_adapter.cc",
    MODULES + "webgpu/gpu_supported_features.cc",
)


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Account device patch anchor is missing or ambiguous")
    return source.replace(before, after, 1)


def include(source, anchor, headers):
    if any('#include "' + header + '"' in source for header in headers):
        raise ValueError("Account device includes are already present")
    return once(source, anchor, anchor + "\n" + "\n".join(
        '#include "' + header + '"' for header in headers))


def apply(path, source):
    if path == PATHS[0]:
        source = include(source, '#include "base/system/sys_info.h"',
                         [PLATFORM + "account_device_profile.h"])
        return once(source,
                    "  return static_cast<unsigned>(base::SysInfo::NumberOfProcessors());",
                    """  const unsigned available =
      static_cast<unsigned>(base::SysInfo::NumberOfProcessors());
  if (const auto* account = CurrentAccountFingerprint()) {
    return AccountHardwareConcurrency(*account, available);
  }
  return available;""")
    if path == PATHS[1]:
        source = include(source,
                         '#include "third_party/blink/renderer/modules/webgl/webgl_rendering_context_base.h"',
                         [PLATFORM + "graphics/account_gpu_readback.h",
                          PLATFORM + "graphics/account_gpu_labels.h"])
        source = once(source, """        return WebGLAny(script_state,
                        String(ContextGL()->GetString(GL_RENDERER)));""", """        String renderer(ContextGL()->GetString(GL_RENDERER));
        if (const auto* account = CurrentAccountFingerprint();
            account && !account->UsesNativeReadbacks()) {
          renderer = AccountGpuRenderer(renderer);
        }
        return WebGLAny(script_state, renderer);""")
        source = once(source, """        return WebGLAny(script_state,
                        String(ContextGL()->GetString(GL_VENDOR)));""", """        String vendor(ContextGL()->GetString(GL_VENDOR));
        if (const auto* account = CurrentAccountFingerprint();
            account && !account->UsesNativeReadbacks()) {
          vendor = AccountGpuVendor(vendor);
        }
        return WebGLAny(script_state, vendor);""")
        source = once(source, """  ClearIfComposited(kClearCallerOther);

  uint8_t* data =
      UNSAFE_TODO(static_cast<uint8_t*>(pixels->BaseAddressMaybeShared()) +""", """  ClearIfComposited(kClearCallerOther);

  const auto* account = CurrentAccountFingerprint();
  const auto account_format = AccountGpuReadbackColorFormat(format, type);
  const bool account_readback = account && !account->UsesNativeReadbacks() &&
      width > 0 && height > 0 && account_format;
  auto preserve_account_errors = [&]() {
    bool failed = false;
    GLenum error;
    while ((error = ContextGL()->GetError()) != GL_NO_ERROR) {
      failed = true;
      if (!synthetic_errors_.Contains(error)) {
        synthetic_errors_.push_back(error);
      }
    }
    return failed;
  };
  bool readback_failed = false;

  uint8_t* data =
      UNSAFE_TODO(static_cast<uint8_t*>(pixels->BaseAddressMaybeShared()) +""")
        source = once(source, """    ContextGL()->ReadPixels(x, y, width, height, format, type, data);
  }
}

void WebGLRenderingContextBase::RenderbufferStorageImpl(""", """    if (account_readback) {
      preserve_account_errors();
    }
    ContextGL()->ReadPixels(x, y, width, height, format, type, data);
    if (account_readback) {
      readback_failed = preserve_account_errors();
    }
  }
  if (account_readback && !readback_failed) {
    const auto params = GetPackPixelStoreParams();
    unsigned required = 0;
    unsigned padding = 0;
    unsigned skipped = 0;
    CHECK_EQ(static_cast<GLenum>(GL_NO_ERROR), WebGLImageConversion::ComputeImageSizeInBytes(
        format, type, width, height, 1, params, &required, &padding, &skipped));
    const size_t pixel_bytes = account_format.pixel_bytes;
    const auto row_bytes = base::CheckAdd(
        base::CheckMul(static_cast<size_t>(params.row_length > 0
                                              ? params.row_length : width),
                       pixel_bytes),
        padding);
    CHECK(row_bytes.IsValid());
    auto written = pixels->ByteSpanMaybeShared()
        .subspan(offset_in_bytes.ValueOrDie());
    CHECK(ApplyAccountGpuReadbackFormat(
        *account, written, width, height, row_bytes.ValueOrDie(), skipped,
        x, y, format, type));
  }
}

void WebGLRenderingContextBase::RenderbufferStorageImpl(""")
        return capability_patch.webgl(source, once, include)
    if path == PATHS[2]:
        source = include(source,
                         '#include "third_party/blink/renderer/modules/webgpu/gpu_adapter_info.h"',
                         [PLATFORM + "account_fingerprint.h",
                          PLATFORM + "graphics/account_gpu_labels.h"])
        source = once(source, "      power_preference_(power_preference) {}", """      power_preference_(power_preference) {
  if (const auto* account = CurrentAccountFingerprint()) {
    if (!account->UsesNativeReadbacks()) {
      vendor_ = AccountGpuVendor(vendor_);
    }
    architecture_ = String();
    device_ = String();
    description_ = String();
    driver_ = String();
    backend_ = String();
    type_ = String();
    power_preference_ = String();
    d3d_shader_model_ = std::nullopt;
    vk_driver_version_ = std::nullopt;
  }
}""")
        source = once(source, """void GPUAdapterInfo::AppendMemoryHeapInfo(GPUMemoryHeapInfo* info) {
  memory_heaps_.push_back(info);""", """void GPUAdapterInfo::AppendMemoryHeapInfo(GPUMemoryHeapInfo* info) {
  if (CurrentAccountFingerprint()) {
    return;
  }
  memory_heaps_.push_back(info);""")
        return once(source, """void GPUAdapterInfo::AppendSubgroupMatrixConfig(
    GPUSubgroupMatrixConfig* config) {
  subgroup_matrix_configs_.push_back(config);""", """void GPUAdapterInfo::AppendSubgroupMatrixConfig(
    GPUSubgroupMatrixConfig* config) {
  if (CurrentAccountFingerprint()) {
    return;
  }
  subgroup_matrix_configs_.push_back(config);""")
    if path == PATHS[3]:
        source = include(source,
                         '#include "third_party/blink/renderer/modules/webgl/webgl2_rendering_context_base.h"',
                         ["base/process/memory.h",
                          PLATFORM + "graphics/account_gpu_readback.h"])
        return once(source, """    ContextGL()->ReadPixels(x, y, width, height, format, type,
                            reinterpret_cast<void*>(offset));
  }
}

void WebGL2RenderingContextBase::RenderbufferStorageHelper(""", """    const auto* account = CurrentAccountFingerprint();
    const auto account_format = AccountGpuReadbackColorFormat(format, type);
    const auto pack_format = AccountGpuPboReadbackColorFormat(format, type);
    if (account && !account->UsesNativeReadbacks() &&
        width > 0 && height > 0 && pack_format) {
      if (offset % static_cast<int64_t>(pack_format.component_bytes) != 0) {
        SynthesizeGLError(GL_INVALID_OPERATION, "readPixels",
                          "unaligned pixel pack offset");
        return;
      }
      const auto params = GetPackPixelStoreParams();
      unsigned required = 0;
      unsigned padding = 0;
      unsigned skipped = 0;
      CHECK_EQ(static_cast<GLenum>(GL_NO_ERROR), WebGLImageConversion::ComputeImageSizeInBytes(
          format, type, width, height, 1, params,
          &required, &padding, &skipped));
      const auto total = base::CheckAdd(static_cast<size_t>(required), skipped);
      CHECK(total.IsValid());
      CHECK(static_cast<size_t>(total.ValueOrDie()) <= static_cast<uint64_t>(size));
      void* allocation = nullptr;
      if (!base::UncheckedMalloc(total.ValueOrDie(), &allocation)) {
        SynthesizeGLError(GL_OUT_OF_MEMORY, "readPixels",
                          "pixel pack privacy storage unavailable");
        return;
      }
      std::unique_ptr<void, base::UncheckedFreeDeleter> storage(allocation);
      // SAFETY: UncheckedMalloc allocated the validated complete pack range.
      auto packed = UNSAFE_BUFFERS(base::span(
          static_cast<uint8_t*>(allocation), total.ValueOrDie()));
      auto preserve_account_errors = [&]() {
        bool failed = false;
        GLenum error;
        while ((error = ContextGL()->GetError()) != GL_NO_ERROR) {
          failed = true;
          if (!synthetic_errors_.Contains(error)) {
            synthetic_errors_.push_back(error);
          }
        }
        return failed;
      };
      preserve_account_errors();
      ContextGL()->GetBufferSubDataCHROMIUM(
          GL_PIXEL_PACK_BUFFER, static_cast<GLintptr>(offset),
          static_cast<GLsizeiptr>(packed.size()), packed.data());
      if (preserve_account_errors()) {
        return;
      }
      ContextGL()->BindBuffer(GL_PIXEL_PACK_BUFFER, 0);
      ContextGL()->ReadPixels(x, y, width, height, format, type, packed.data());
      const bool readback_failed = preserve_account_errors();
      ContextGL()->BindBuffer(GL_PIXEL_PACK_BUFFER, buffer->Object());
      if (readback_failed || isContextLost()) {
        return;
      }
      const size_t pixel_bytes = pack_format.pixel_bytes;
      const auto row_bytes = base::CheckAdd(
          base::CheckMul(static_cast<size_t>(params.row_length > 0
                                                ? params.row_length : width),
                         pixel_bytes),
          padding);
      CHECK(row_bytes.IsValid());
      if (account_format) {
        CHECK(ApplyAccountGpuReadbackFormat(
            *account, packed, width, height, row_bytes.ValueOrDie(), skipped,
            x, y, format, type));
      }
      ContextGL()->BufferSubData(
          GL_PIXEL_PACK_BUFFER, static_cast<GLintptr>(offset),
          static_cast<GLsizeiptr>(packed.size()), packed.data());
      return;
    }
    ContextGL()->ReadPixels(x, y, width, height, format, type,
                            reinterpret_cast<void*>(offset));
  }
}

void WebGL2RenderingContextBase::RenderbufferStorageHelper(""")
    if path == PATHS[4]:
        return capability_patch.adapter(source, once, include)
    if path == PATHS[5]:
        return capability_patch.features(source, once, include)
    raise ValueError("Unknown account device patch target")
