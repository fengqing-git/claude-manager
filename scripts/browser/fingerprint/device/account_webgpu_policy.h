// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_RENDERER_PLATFORM_GRAPHICS_ACCOUNT_WEBGPU_POLICY_H_
#define THIRD_PARTY_BLINK_RENDERER_PLATFORM_GRAPHICS_ACCOUNT_WEBGPU_POLICY_H_

#include <algorithm>
#include <cstdint>
#include <limits>
#include <string_view>

// These are the pinned Dawn core tier-0 defaults, not invented capabilities.
#define CM_ACCOUNT_WEBGPU_MAX_LIMITS(X)           \
  X(maxTextureDimension1D, 8192)                  \
  X(maxTextureDimension2D, 8192)                  \
  X(maxTextureDimension3D, 2048)                  \
  X(maxTextureArrayLayers, 256)                   \
  X(maxBindGroups, 4)                             \
  X(maxBindGroupsPlusVertexBuffers, 24)           \
  X(maxBindingsPerBindGroup, 1000)                \
  X(maxDynamicUniformBuffersPerPipelineLayout, 8) \
  X(maxDynamicStorageBuffersPerPipelineLayout, 4) \
  X(maxSampledTexturesPerShaderStage, 16)         \
  X(maxSamplersPerShaderStage, 16)                \
  X(maxStorageBuffersPerShaderStage, 8)           \
  X(maxStorageTexturesPerShaderStage, 4)          \
  X(maxUniformBuffersPerShaderStage, 12)          \
  X(maxUniformBufferBindingSize, 65536)           \
  X(maxStorageBufferBindingSize, 134217728)       \
  X(maxVertexBuffers, 8)                          \
  X(maxBufferSize, 268435456)                     \
  X(maxVertexAttributes, 16)                      \
  X(maxVertexBufferArrayStride, 2048)             \
  X(maxInterStageShaderVariables, 16)             \
  X(maxColorAttachments, 8)                       \
  X(maxColorAttachmentBytesPerSample, 32)         \
  X(maxComputeWorkgroupStorageSize, 16384)        \
  X(maxComputeInvocationsPerWorkgroup, 256)       \
  X(maxComputeWorkgroupSizeX, 256)                \
  X(maxComputeWorkgroupSizeY, 256)                \
  X(maxComputeWorkgroupSizeZ, 64)                 \
  X(maxComputeWorkgroupsPerDimension, 65535)      \
  X(maxStorageBuffersInFragmentStage, 8)          \
  X(maxStorageTexturesInFragmentStage, 4)         \
  X(maxStorageBuffersInVertexStage, 8)            \
  X(maxStorageTexturesInVertexStage, 4)           \
  X(maxImmediateSize, 64)

#define CM_ACCOUNT_WEBGPU_ALIGNMENT_LIMITS(X) \
  X(minUniformBufferOffsetAlignment, 256)     \
  X(minStorageBufferOffsetAlignment, 256)

namespace blink {

template <typename Limits>
void ApplyAccountWebGpuLimits(Limits& limits) {
#define X(name, baseline)                                                    \
  if (limits.name != std::numeric_limits<decltype(limits.name)>::max()) {    \
    limits.name =                                                            \
        std::min(limits.name, static_cast<decltype(limits.name)>(baseline)); \
  }
  CM_ACCOUNT_WEBGPU_MAX_LIMITS(X)
#undef X
#define X(name, baseline)                                                    \
  if (limits.name != std::numeric_limits<decltype(limits.name)>::max()) {    \
    limits.name =                                                            \
        std::max(limits.name, static_cast<decltype(limits.name)>(baseline)); \
  }
  CM_ACCOUNT_WEBGPU_ALIGNMENT_LIMITS(X)
#undef X
}

template <typename Required, typename Published>
bool AccountWebGpuRequestWithinLimits(const Required& required,
                                      const Published& published) {
#define X(name, baseline)                                                     \
  if (required.name != std::numeric_limits<decltype(required.name)>::max() && \
      required.name > published.name()) {                                     \
    return false;                                                             \
  }
  CM_ACCOUNT_WEBGPU_MAX_LIMITS(X)
#undef X
#define X(name, baseline)                                                     \
  if (required.name != std::numeric_limits<decltype(required.name)>::max() && \
      required.name < published.name()) {                                     \
    return false;                                                             \
  }
  CM_ACCOUNT_WEBGPU_ALIGNMENT_LIMITS(X)
#undef X
  return true;
}

inline bool AccountWebGpuFeatureAllowed(std::string_view name) {
  return !name.starts_with("chromium-experimental-") &&
         name != "texture-compression-unaligned";
}

inline int AccountWebGlDimensionMaximum(int available, int baseline) {
  return std::min(available, baseline);
}

}  // namespace blink

#endif
