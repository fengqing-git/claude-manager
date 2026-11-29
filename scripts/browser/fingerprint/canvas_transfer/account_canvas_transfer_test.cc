// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "third_party/blink/renderer/platform/graphics/account_canvas_transfer.h"

#include <algorithm>
#include <array>
#include <bit>
#include <cstdlib>
#include <vector>

#include "testing/gtest/include/gtest/gtest.h"
#include "third_party/blink/public/platform/web_account_fingerprint.h"
#include "third_party/blink/renderer/platform/account_fingerprint.h"
#include "third_party/blink/renderer/platform/graphics/account_fingerprint_image.h"
#include "third_party/blink/renderer/platform/graphics/static_bitmap_image_transform.h"
#include "third_party/blink/renderer/platform/graphics/unaccelerated_static_bitmap_image.h"
#include "third_party/skia/include/core/SkColorSpace.h"
#include "third_party/skia/include/core/SkData.h"
namespace blink {
namespace {
class AccountCanvasTransferTest : public testing::Test {
 public:
  static void SetUpTestSuite() {
    if (!CurrentAccountFingerprintIfConfigured()) {
      std::array<uint8_t, 32> seed;
      seed.fill(42);
      WebAccountFingerprint::Configure(seed);
    }
  }
};
scoped_refptr<StaticBitmapImage> Image(
    const SkImageInfo& info,
    base::span<const uint8_t> bytes,
    ImageOrientation orientation = ImageOrientationEnum::kDefault,
    const gfx::HDRMetadata& hdr = {}) {
  return UnacceleratedStaticBitmapImage::Create(
      SkImages::RasterFromData(info,
                               SkData::MakeWithCopy(bytes.data(), bytes.size()),
                               info.minRowBytes()),
      orientation, hdr);
}
std::vector<uint8_t> Pixels(StaticBitmapImage* image) {
  const auto paint = image->PaintImageForCurrentFrame();
  const auto info = paint.GetSkImageInfo();
  std::vector<uint8_t> pixels(info.computeMinByteSize());
  EXPECT_TRUE(paint.readPixels(info, pixels.data(), info.minRowBytes(), 0, 0));
  return pixels;
}
TEST_F(AccountCanvasTransferTest,
       OpaqueCopiesAreOwnedStableAndNeverMutateTheBacking) {
  std::vector<uint8_t> bytes(16 * 4 * 4);
  for (size_t index = 0; index < bytes.size(); index += 4) {
    auto pixel = base::span(bytes).subspan(index, 4u);
    pixel.copy_from(std::array<uint8_t, 4>{120, 134, 200, 255});
  }
  auto info = SkImageInfo::Make(16, 4, kRGBA_8888_SkColorType,
                                kOpaque_SkAlphaType, SkColorSpace::MakeSRGB());
  auto original = Image(info, bytes);
  auto first = AccountCanvasExportSnapshot(original);
  auto repeated = AccountCanvasExportSnapshot(original);
  ASSERT_TRUE(first);
  ASSERT_TRUE(repeated);
  EXPECT_NE(first.get(), original.get());
  EXPECT_EQ(Pixels(original.get()), bytes);
  EXPECT_NE(Pixels(first.get()), bytes);
  EXPECT_EQ(Pixels(first.get()), Pixels(repeated.get()));
  auto projected_twice = AccountCanvasExportSnapshot(first);
  ASSERT_TRUE(projected_twice);
  EXPECT_EQ(Pixels(first.get()), Pixels(projected_twice.get()));
}
TEST_F(AccountCanvasTransferTest,
       PremultipliedStorageAndEveryAlphaArePreserved) {
  std::vector<uint8_t> bytes;
  for (unsigned alpha = 0; alpha < 256; ++alpha) {
    bytes.insert(
        bytes.end(),
        {static_cast<uint8_t>(alpha / 2), static_cast<uint8_t>(alpha / 3),
         static_cast<uint8_t>(alpha / 4), static_cast<uint8_t>(alpha)});
  }
  auto info = SkImageInfo::Make(256, 1, kRGBA_8888_SkColorType,
                                kPremul_SkAlphaType, SkColorSpace::MakeSRGB());
  auto original = Image(info, bytes);
  auto exported = AccountCanvasExportSnapshot(original);
  ASSERT_TRUE(exported);
  EXPECT_EQ(exported->GetAlphaType(), kPremul_SkAlphaType);
  auto result = Pixels(exported.get());
  ASSERT_EQ(result.size(), bytes.size());
  for (size_t offset = 0; offset < result.size(); offset += 4) {
    auto pixel = base::span(result).subspan(offset, 4u);
    auto before = base::span(bytes).subspan(offset, 4u);
    EXPECT_EQ(pixel[3], before[3]);
    for (size_t channel = 0; channel < 3; ++channel) {
      EXPECT_LE(pixel[channel], pixel[3]);
      EXPECT_LE(std::abs(int{pixel[channel]} - int{before[channel]}), 1);
    }
  }
  EXPECT_EQ(Pixels(original.get()), bytes);
}
TEST_F(AccountCanvasTransferTest,
       Float16HdrColorAlphaAndOrientationAreNotToneMapped) {
  std::array<uint16_t, 8> components{0x4000, 0x3800, 0x3a00, 0x3c00,
                                     0x4200, 0x3a00, 0x3800, 0x3a00};
  const auto bytes =
      std::bit_cast<std::array<uint8_t, sizeof(components)>>(components);
  gfx::HDRMetadata hdr;
  hdr.SetNDWL(203.f);
  hdr.extended_range = gfx::HdrMetadataExtendedRange(4.f, 4.f);
  auto info =
      SkImageInfo::Make(2, 1, kRGBA_F16_SkColorType, kUnpremul_SkAlphaType,
                        SkColorSpace::MakeSRGBLinear());
  auto original =
      Image(info, bytes, ImageOrientationEnum::kOriginRightTop, hdr);
  auto exported = AccountCanvasExportSnapshot(original);
  ASSERT_TRUE(exported);
  EXPECT_EQ(exported->PaintImageForCurrentFrame().GetSkImageInfo(), info);
  EXPECT_EQ(exported->GetHdrMetadata(), hdr);
  EXPECT_EQ(exported->Orientation(), original->Orientation());
  auto result = Pixels(exported.get());
  ASSERT_EQ(result.size(), bytes.size());
  EXPECT_EQ(result[6], bytes[6]);
  EXPECT_EQ(result[7], bytes[7]);
  EXPECT_EQ(result[14], bytes[14]);
  EXPECT_EQ(result[15], bytes[15]);
  EXPECT_EQ(result[1] & 0x7c, 0x40);
  EXPECT_EQ(Pixels(original.get()),
            std::vector<uint8_t>(bytes.begin(), bytes.end()));
}
TEST_F(AccountCanvasTransferTest, Float32KeepsFullPrecisionAndAlpha) {
  std::array<float, 8> components{2.f, 0.5f,  0.75f, 1.f,
                                  3.f, 0.75f, 0.5f,  0.75f};
  const auto bytes =
      std::bit_cast<std::array<uint8_t, sizeof(components)>>(components);
  auto info =
      SkImageInfo::Make(2, 1, kRGBA_F32_SkColorType, kUnpremul_SkAlphaType,
                        SkColorSpace::MakeSRGBLinear());
  auto original = Image(info, bytes);
  auto exported = AccountCanvasExportSnapshot(original);
  ASSERT_TRUE(exported);
  EXPECT_EQ(exported->PaintImageForCurrentFrame().GetSkImageInfo(), info);
  auto result = Pixels(exported.get());
  ASSERT_EQ(result.size(), bytes.size());
  for (size_t pixel = 0; pixel < 2; ++pixel) {
    EXPECT_TRUE(std::equal(result.begin() + pixel * 16 + 12,
                           result.begin() + pixel * 16 + 16,
                           bytes.begin() + pixel * 16 + 12));
  }
}
TEST_F(AccountCanvasTransferTest, TaintedOriginAndDisplayP3AreRetained) {
  const std::array<uint8_t, 8> bytes{100, 90, 80, 255, 120, 110, 100, 255};
  auto space =
      SkColorSpace::MakeRGB(SkNamedTransferFn::kSRGB, SkNamedGamut::kDisplayP3);
  auto info = SkImageInfo::Make(2, 1, kRGBA_8888_SkColorType,
                                kOpaque_SkAlphaType, space);
  auto original = Image(info, bytes);
  original->SetOriginClean(false);
  auto exported = AccountCanvasExportSnapshot(original);
  ASSERT_TRUE(exported);
  EXPECT_FALSE(exported->OriginClean());
  EXPECT_EQ(exported->GetColorSpace(), original->GetColorSpace());
  EXPECT_EQ(exported->PaintImageForCurrentFrame().GetSkImageInfo(), info);
}
TEST_F(AccountCanvasTransferTest,
       UnsupportedStorageCannotSilentlyReturnAnUnprotectedExport) {
  const std::array<uint8_t, 2> bytes{120, 134};
  auto original = Image(
      SkImageInfo::Make(2, 1, kGray_8_SkColorType, kOpaque_SkAlphaType), bytes);
  ASSERT_TRUE(original);
  EXPECT_FALSE(AccountCanvasExportSnapshot(original));
  EXPECT_FALSE(AccountCanvasExportSnapshot(nullptr));
}
TEST_F(AccountCanvasTransferTest,
       FrameSnapshotMaterializesStraightAlphaAndKeepsProvenance) {
  const std::array<uint8_t, 8> bytes{64, 32, 16, 128, 80, 40, 20, 160};
  auto original =
      Image(SkImageInfo::Make(2, 1, kRGBA_8888_SkColorType, kPremul_SkAlphaType,
                              SkColorSpace::MakeSRGB()),
            bytes);
  original->SetAccountCanvasOrigin(gfx::Point(4, 2));
  auto exported = AccountCanvasFrameSnapshot(original);
  ASSERT_TRUE(exported);
  EXPECT_EQ(exported->GetAlphaType(), kUnpremul_SkAlphaType);
  EXPECT_EQ(exported->AccountCanvasOrigin(), original->AccountCanvasOrigin());
  auto result = Pixels(exported.get());
  EXPECT_EQ(result[3], 128);
  EXPECT_EQ(result[7], 160);
  EXPECT_GE(result[0], 127);
  EXPECT_LE(result[0], 128);
  EXPECT_EQ(Pixels(original.get()),
            std::vector<uint8_t>(bytes.begin(), bytes.end()));
}
TEST_F(AccountCanvasTransferTest, UnmarkedUserReadbacksRemainBitExact) {
  std::array<uint8_t, 32> bytes;
  for (size_t index = 0; index < bytes.size(); ++index) {
    bytes[index] = static_cast<uint8_t>(index * 37);
  }
  auto original = bytes;
  SkPixmap pixels(
      SkImageInfo::Make(4, 2, kRGBA_8888_SkColorType, kUnpremul_SkAlphaType),
      bytes.data(), 16);
  EXPECT_TRUE(AccountCanvasExportReadback(pixels, bytes.size(), std::nullopt));
  EXPECT_EQ(bytes, original);
}
TEST_F(AccountCanvasTransferTest,
       OpaqueXReadbacksPreserveXAndProtectEvenZeroXBytes) {
  std::array<uint8_t, 32> bytes{120, 134, 200, 0,  120, 134, 200, 128,
                                120, 134, 200, 17, 120, 134, 200, 255,
                                120, 134, 200, 0,  120, 134, 200, 128,
                                120, 134, 200, 17, 120, 134, 200, 255};
  auto original = bytes;
  SkPixmap pixels(
      SkImageInfo::Make(4, 2, kRGBA_8888_SkColorType, kOpaque_SkAlphaType),
      bytes.data(), 16);
  ASSERT_TRUE(
      AccountCanvasExportReadback(pixels, bytes.size(), gfx::Point(), true));
  EXPECT_NE(bytes, original);
  for (size_t index = 3; index < bytes.size(); index += 4) {
    EXPECT_EQ(bytes[index], original[index]);
  }
}
TEST_F(AccountCanvasTransferTest,
       FinalReadbackUsesSourceCropCoordinatesAndPreservesStridePadding) {
  std::vector<uint8_t> full(16 * 8 * 4);
  for (size_t offset = 0; offset < full.size(); offset += 4) {
    base::span(full)
        .subspan(offset, 4u)
        .copy_from(std::array<uint8_t, 4>{120, 134, 200, 255});
  }
  const auto original = full;
  SkPixmap full_pixels(
      SkImageInfo::Make(16, 8, kRGBA_8888_SkColorType, kOpaque_SkAlphaType),
      full.data(), 64);
  ASSERT_TRUE(
      AccountCanvasExportReadback(full_pixels, full.size(), gfx::Point()));
  std::vector<uint8_t> cropped(44 * 4, 0xe3);
  for (size_t y = 0; y < 4; ++y) {
    base::span(cropped)
        .subspan(y * 44, 32u)
        .copy_from(base::span(original).subspan((y + 2) * 64 + 4 * 4, 32u));
  }
  SkPixmap crop_pixels(
      SkImageInfo::Make(8, 4, kRGBA_8888_SkColorType, kOpaque_SkAlphaType),
      cropped.data(), 44);
  ASSERT_TRUE(AccountCanvasExportReadback(crop_pixels, cropped.size(),
                                          gfx::Point(4, 2)));
  for (size_t y = 0; y < 4; ++y) {
    EXPECT_EQ(base::span(cropped).subspan(y * 44, 32u),
              base::span(full).subspan((y + 2) * 64 + 4 * 4, 32u));
    for (uint8_t byte : base::span(cropped).subspan(y * 44 + 32, 12u)) {
      EXPECT_EQ(byte, 0xe3);
    }
  }
}
TEST_F(AccountCanvasTransferTest,
       FinalReadbackRejectsMalformedBoundsAndCoordinates) {
  std::array<uint8_t, 128> bytes{};
  const auto info =
      SkImageInfo::Make(8, 4, kRGBA_8888_SkColorType, kUnpremul_SkAlphaType);
  EXPECT_FALSE(AccountCanvasExportReadback(SkPixmap(info, bytes.data(), 32),
                                           127, gfx::Point()));
  EXPECT_FALSE(AccountCanvasExportReadback(SkPixmap(info, bytes.data(), 16),
                                           bytes.size(), gfx::Point()));
  EXPECT_FALSE(AccountCanvasExportReadback(SkPixmap(info, bytes.data(), 32),
                                           bytes.size(), gfx::Point(65537, 0)));
}
TEST_F(AccountCanvasTransferTest,
       CropRetainsCoordinatesAndComplexTransformsKeepCanonicalProvenance) {
  std::array<uint8_t, 8 * 4 * 4> bytes{};
  auto original = Image(
      SkImageInfo::Make(8, 4, kRGBA_8888_SkColorType, kOpaque_SkAlphaType),
      bytes);
  original->SetAccountCanvasOrigin(gfx::Point(4, 2));
  StaticBitmapImageTransform::Params options;
  options.source_rect = gfx::Rect(2, 1, 4, 2);
  options.dest_size = gfx::Size(4, 2);
  auto crop = StaticBitmapImageTransform::Apply(original, options);
  ASSERT_TRUE(crop);
  EXPECT_EQ(crop->AccountCanvasOrigin(), gfx::Point(6, 3));
  options.flip_y = true;
  auto flipped = StaticBitmapImageTransform::Apply(original, options);
  ASSERT_TRUE(flipped);
  EXPECT_EQ(flipped->AccountCanvasOrigin(), gfx::Point());
}

void VerifyVersionTwoTransfers() {
  std::array<uint8_t, 32> seed;
  seed.fill(42);
  WebAccountFingerprint::Configure(seed, 2);
  EXPECT_TRUE(CurrentAccountFingerprint()->UsesNativeReadbacks());
  for (const auto type :
       {kRGBA_8888_SkColorType, kBGRA_8888_SkColorType, kRGBA_F16_SkColorType,
        kRGBA_F16Norm_SkColorType, kRGBA_F32_SkColorType}) {
    auto info = SkImageInfo::Make(3, 2, type, kPremul_SkAlphaType);
    std::vector<uint8_t> bytes(info.computeMinByteSize(), 0);
    auto original = Image(info, bytes);
    EXPECT_TRUE(original);
    if (!original)
      continue;
    original->SetOriginClean(false);
    original->SetAccountCanvasOrigin(gfx::Point(4, 2));
    auto exported = AccountCanvasExportSnapshot(original);
    auto frame = AccountCanvasFrameSnapshot(original);
    EXPECT_EQ(exported.get(), original.get());
    EXPECT_EQ(frame.get(), original.get());
    EXPECT_EQ(exported->GetAlphaType(), kPremul_SkAlphaType);
    EXPECT_FALSE(exported->OriginClean());
    EXPECT_EQ(exported->AccountCanvasOrigin(), gfx::Point(4, 2));
    sk_sp<SkImage> copy;
    EXPECT_TRUE(CopyPixelsForAccountFingerprint(
        SkPixmap(info, bytes.data(), info.minRowBytes()), &copy));
    EXPECT_FALSE(copy);

    info = info.makeAlphaType(kUnpremul_SkAlphaType);
    const size_t row_bytes = info.minRowBytes() + 7;
    bytes.resize(row_bytes * 2);
    for (size_t index = 0; index < bytes.size(); ++index) {
      bytes[index] = static_cast<uint8_t>(index * 37);
    }
    const auto before = bytes;
    const SkPixmap pixels(info, bytes.data(), row_bytes);
    EXPECT_TRUE(
        AccountCanvasExportReadback(pixels, bytes.size(), gfx::Point(4, 2)));
    EXPECT_FALSE(AccountCanvasExportReadback(pixels, info.minRowBytes(),
                                             gfx::Point(4, 2)));
    EXPECT_FALSE(AccountCanvasExportReadback(pixels, bytes.size(),
                                             gfx::Point(65537, 0)));
    if (type == kRGBA_8888_SkColorType || type == kBGRA_8888_SkColorType) {
      const SkPixmap opaque(info.makeAlphaType(kOpaque_SkAlphaType),
                            bytes.data(), row_bytes);
      EXPECT_TRUE(AccountCanvasExportReadback(opaque, bytes.size(),
                                              gfx::Point(4, 2), true));
    }
    EXPECT_EQ(bytes, before);
  }
}

TEST(AccountCanvasTransferVersionTwoDeathTest,
     SnapshotAndReadbackKeepNativeStorageAndPixels) {
  EXPECT_EXIT(
      {
        VerifyVersionTwoTransfers();
        std::_Exit(::testing::Test::HasFailure() ? 1 : 0);
      },
      ::testing::ExitedWithCode(0), "");
}
}  // namespace
}  // namespace blink
