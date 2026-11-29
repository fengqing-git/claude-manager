// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/renderer/platform/graphics/account_webgpu_policy.h"

#include "testing/gtest/include/gtest/gtest.h"

namespace blink {
namespace {

struct Limits {
#define X(name, baseline) uint64_t name = std::numeric_limits<uint64_t>::max();
  CM_ACCOUNT_WEBGPU_MAX_LIMITS(X)
  CM_ACCOUNT_WEBGPU_ALIGNMENT_LIMITS(X)
#undef X
};

struct PublishedLimits {
  Limits limits;
#define X(name, baseline) \
  uint64_t name() const { \
    return limits.name;   \
  }
  CM_ACCOUNT_WEBGPU_MAX_LIMITS(X)
  CM_ACCOUNT_WEBGPU_ALIGNMENT_LIMITS(X)
#undef X
};

Limits NativeLimits() {
  Limits limits;
#define X(name, baseline) limits.name = uint64_t{baseline} * 2;
  CM_ACCOUNT_WEBGPU_MAX_LIMITS(X)
#undef X
#define X(name, baseline) limits.name = 16;
  CM_ACCOUNT_WEBGPU_ALIGNMENT_LIMITS(X)
#undef X
  return limits;
}

TEST(AccountGpuCapabilitiesTest, BaselinesAreNeverMoreCapableThanTheBackend) {
  auto limits = NativeLimits();
  ApplyAccountWebGpuLimits(limits);
#define X(name, baseline) EXPECT_EQ(limits.name, uint64_t{baseline});
  CM_ACCOUNT_WEBGPU_MAX_LIMITS(X)
  CM_ACCOUNT_WEBGPU_ALIGNMENT_LIMITS(X)
#undef X
  limits.maxTextureDimension2D = 4096;
  limits.minStorageBufferOffsetAlignment = 512;
  ApplyAccountWebGpuLimits(limits);
  EXPECT_EQ(limits.maxTextureDimension2D, 4096u);
  EXPECT_EQ(limits.minStorageBufferOffsetAlignment, 512u);
}

TEST(AccountGpuCapabilitiesTest, UndefinedBackendValuesAreNeverInvented) {
  Limits limits;
  ApplyAccountWebGpuLimits(limits);
#define X(name, baseline) \
  EXPECT_EQ(limits.name, std::numeric_limits<uint64_t>::max());
  CM_ACCOUNT_WEBGPU_MAX_LIMITS(X)
  CM_ACCOUNT_WEBGPU_ALIGNMENT_LIMITS(X)
#undef X
}

TEST(AccountGpuCapabilitiesTest, RequestsCannotRecoverHiddenBackendLimits) {
  PublishedLimits published{NativeLimits()};
  ApplyAccountWebGpuLimits(published.limits);
  Limits requested;
  EXPECT_TRUE(AccountWebGpuRequestWithinLimits(requested, published));
  requested.maxTextureDimension2D = published.maxTextureDimension2D();
  requested.maxBufferSize = published.maxBufferSize();
  requested.minStorageBufferOffsetAlignment =
      published.minStorageBufferOffsetAlignment();
  EXPECT_TRUE(AccountWebGpuRequestWithinLimits(requested, published));
  requested.maxBufferSize++;
  EXPECT_FALSE(AccountWebGpuRequestWithinLimits(requested, published));
  requested.maxBufferSize--;
  requested.minStorageBufferOffsetAlignment = 128;
  EXPECT_FALSE(AccountWebGpuRequestWithinLimits(requested, published));
}

TEST(AccountGpuCapabilitiesTest, StandardOptionalFeaturesRemainUsable) {
  for (const auto name :
       {"shader-f16", "subgroups", "timestamp-query", "texture-compression-bc",
        "core-features-and-limits"}) {
    EXPECT_TRUE(AccountWebGpuFeatureAllowed(name));
  }
  EXPECT_FALSE(
      AccountWebGpuFeatureAllowed("chromium-experimental-subgroup-matrix"));
  EXPECT_FALSE(AccountWebGpuFeatureAllowed(
      "chromium-experimental-timestamp-query-inside-passes"));
  EXPECT_FALSE(AccountWebGpuFeatureAllowed("texture-compression-unaligned"));
}

TEST(AccountGpuCapabilitiesTest,
     WebGlValidationMaximumCannotExceedNativeSupport) {
  EXPECT_EQ(AccountWebGlDimensionMaximum(16384, 8192), 8192);
  EXPECT_EQ(AccountWebGlDimensionMaximum(4096, 8192), 4096);
  EXPECT_EQ(AccountWebGlDimensionMaximum(0, 8192), 0);
}

}  // namespace
}  // namespace blink
