// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "third_party/blink/renderer/core/messaging/account_canvas_bitmap_ipc.h"

#include <cstring>
#include <limits>

#include "base/compiler_specific.h"
#include "mojo/public/cpp/base/big_buffer.h"
#include "mojo/public/cpp/test_support/test_utils.h"
#include "testing/gtest/include/gtest/gtest.h"
#include "third_party/blink/renderer/platform/graphics/unaccelerated_static_bitmap_image.h"
#include "third_party/skia/include/core/SkBitmap.h"
#include "third_party/skia/include/core/SkColorSpace.h"
namespace blink {
namespace {
scoped_refptr<StaticBitmapImage> Tagged(SkColorType type, bool shared = false) {
  SkBitmap pixels;
  if (!pixels.tryAllocPixels(SkImageInfo::Make(
          shared ? 192 : 4, shared ? 96 : 2, type, kUnpremul_SkAlphaType,
          SkColorSpace::MakeSRGBLinear()))) {
    return nullptr;
  }
  pixels.eraseColor(SK_ColorRED);
  if (type == kRGBA_F16_SkColorType || type == kRGBA_F16Norm_SkColorType) {
    const uint16_t hdr[] = {
        static_cast<uint16_t>(type == kRGBA_F16_SkColorType ? 0x4000 : 0x3a00),
        static_cast<uint16_t>(type == kRGBA_F16_SkColorType ? 0xb400 : 0x3400),
        0x3800, 0x3c00};
    UNSAFE_TODO(std::memcpy(pixels.getPixels(), hdr, sizeof(hdr)));
  } else if (type == kRGBA_F32_SkColorType) {
    const float hdr[] = {2.f, -.25f, .5f, 1.f};
    UNSAFE_TODO(std::memcpy(pixels.getPixels(), hdr, sizeof(hdr)));
  }
  pixels.setImmutable();
  gfx::HDRMetadata hdr;
  hdr.SetNDWL(203.f);
  hdr.extended_range = gfx::HdrMetadataExtendedRange(4.f, 4.f);
  auto image = UnacceleratedStaticBitmapImage::Create(
      pixels.asImage(), ImageOrientationEnum::kOriginRightTop, hdr);
  image->SetAccountCanvasOrigin(gfx::Point(-2, 3));
  return image;
}
TEST(AccountCanvasBitmapIpcTest,
     NativeFloat16ColorAlphaHdrAndOriginSurviveMojoRoundTrip) {
  for (bool shared : {false, true}) {
    SCOPED_TRACE(shared);
    for (SkColorType type :
         {kRGBA_8888_SkColorType, kBGRA_8888_SkColorType, kRGBA_F16_SkColorType,
          kRGBA_F16Norm_SkColorType, kRGBA_F32_SkColorType}) {
      SCOPED_TRACE(type);
      auto original = Tagged(type, shared);
      ASSERT_TRUE(original);
      auto wire = SerializeAccountCanvasBitmap(original);
      ASSERT_TRUE(wire);
      EXPECT_EQ(wire->get_account_canvas_bitmap()->color_type,
                static_cast<uint32_t>(type));
      const auto storage =
          shared ? mojo_base::BigBuffer::StorageType::kSharedMemory
                 : mojo_base::BigBuffer::StorageType::kBytes;
      EXPECT_EQ(wire->get_account_canvas_bitmap()->pixel_data.storage_type(),
                storage);
      mojom::blink::SerializedStaticBitmapImagePtr received;
      ASSERT_TRUE(mojo::test::SerializeAndDeserialize<
                  mojom::blink::SerializedStaticBitmapImage>(wire, received));
      ASSERT_TRUE(received->is_account_canvas_bitmap());
      EXPECT_EQ(
          received->get_account_canvas_bitmap()->pixel_data.storage_type(),
          storage);
      auto decoded = DeserializeAccountCanvasBitmap(
          *received->get_account_canvas_bitmap());
      ASSERT_TRUE(decoded);
      EXPECT_EQ(decoded->AccountCanvasOrigin(),
                original->AccountCanvasOrigin());
      EXPECT_EQ(decoded->GetAlphaType(), original->GetAlphaType());
      EXPECT_EQ(decoded->PaintImageForCurrentFrame().GetSkImageInfo(),
                original->PaintImageForCurrentFrame().GetSkImageInfo());
      EXPECT_EQ(decoded->GetHdrMetadata(), original->GetHdrMetadata());
      EXPECT_EQ(decoded->Orientation(), original->Orientation());
      SkBitmap before, after;
      const auto info = original->PaintImageForCurrentFrame().GetSkImageInfo();
      ASSERT_TRUE(before.tryAllocPixels(info));
      ASSERT_TRUE(after.tryAllocPixels(info));
      ASSERT_TRUE(original->PaintImageForCurrentFrame().readPixels(
          info, before.getPixels(), before.rowBytes(), 0, 0));
      ASSERT_TRUE(decoded->PaintImageForCurrentFrame().readPixels(
          info, after.getPixels(), after.rowBytes(), 0, 0));
      EXPECT_EQ(UNSAFE_TODO(std::memcmp(before.getPixels(), after.getPixels(),
                                        before.computeByteSize())),
                0);
      auto& payload = received->get_account_canvas_bitmap()->pixel_data;
      ASSERT_GT(payload.size(), 0u);
      *payload.begin() ^= 0xff;
      ASSERT_TRUE(decoded->PaintImageForCurrentFrame().readPixels(
          info, after.getPixels(), after.rowBytes(), 0, 0));
      EXPECT_EQ(UNSAFE_TODO(std::memcmp(before.getPixels(), after.getPixels(),
                                        before.computeByteSize())),
                0);
    }
  }
}
TEST(AccountCanvasBitmapIpcTest,
     InvalidOriginOrientationAndTaintedSourcesAreRejected) {
  auto original = Tagged(kRGBA_8888_SkColorType);
  auto wire = SerializeAccountCanvasBitmap(original);
  ASSERT_TRUE(wire);
  auto& image = *wire->get_account_canvas_bitmap();
  image.origin = gfx::Point(std::numeric_limits<int>::max(), 0);
  EXPECT_FALSE(DeserializeAccountCanvasBitmap(image));
  image.origin = gfx::Point();
  const auto color_type = image.color_type;
  image.color_type = std::numeric_limits<uint32_t>::max();
  EXPECT_FALSE(DeserializeAccountCanvasBitmap(image));
  image.color_type = color_type;
  const auto alpha_type = image.alpha_type;
  image.alpha_type = std::numeric_limits<uint32_t>::max();
  EXPECT_FALSE(DeserializeAccountCanvasBitmap(image));
  image.alpha_type = alpha_type;
  image.width = std::numeric_limits<uint32_t>::max();
  EXPECT_FALSE(DeserializeAccountCanvasBitmap(image));
  image.width = 4;
  image.width = 32768;
  image.height = 32768;
  EXPECT_FALSE(DeserializeAccountCanvasBitmap(image));
  image.width = 4;
  image.height = 2;
  auto pixel_data = std::move(image.pixel_data);
  image.pixel_data = mojo_base::BigBuffer(1);
  EXPECT_FALSE(DeserializeAccountCanvasBitmap(image));
  image.pixel_data = std::move(pixel_data);
  const auto color_space = image.color_space;
  image.color_space.push_back(0);
  EXPECT_FALSE(DeserializeAccountCanvasBitmap(image));
  image.color_space = color_space;
  image.color_space[0] = 0xff;
  EXPECT_FALSE(DeserializeAccountCanvasBitmap(image));
  image.color_space = color_space;
  ASSERT_GE(image.color_space.size(), 36u);
  const float non_finite = std::numeric_limits<float>::quiet_NaN();
  UNSAFE_TODO(std::memcpy(image.color_space.data() + 32, &non_finite,
                          sizeof(non_finite)));
  EXPECT_FALSE(DeserializeAccountCanvasBitmap(image));
  image.color_space = color_space;
  image.orientation = 0;
  EXPECT_FALSE(DeserializeAccountCanvasBitmap(image));
  original->SetOriginClean(false);
  EXPECT_FALSE(SerializeAccountCanvasBitmap(original));
}
TEST(AccountCanvasBitmapIpcTest,
     UnmarkedUserImagesCannotAcquireAProvenancePayload) {
  auto original = Tagged(kRGBA_8888_SkColorType);
  original->SetAccountCanvasOrigin(std::nullopt);
  EXPECT_FALSE(SerializeAccountCanvasBitmap(original));
}
}  // namespace
}  // namespace blink
