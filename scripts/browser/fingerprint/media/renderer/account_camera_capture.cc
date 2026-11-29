// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "third_party/blink/renderer/modules/mediastream/account_camera_capture.h"

#include <algorithm>

#include "base/functional/bind.h"
#include "base/numerics/safe_conversions.h"
#include "media/base/video_util.h"
#include "media/gfx/paint_canvas_video_renderer.h"
#include "third_party/blink/public/common/fingerprinting/account_media_profile.h"
#include "third_party/libyuv/include/libyuv/planar_functions.h"
#include "third_party/libyuv/include/libyuv/rotate_argb.h"
#include "third_party/skia/include/core/SkColorSpace.h"
#include "third_party/skia/include/core/SkImageInfo.h"
#include "third_party/skia/include/core/SkPixmap.h"
namespace blink {
AccountCameraCapture::AccountCameraCapture(Output output)
    : output_(std::move(output)) {}
AccountCameraCapture::~AccountCameraCapture() = default;
scoped_refptr<media::VideoFrame> AccountCameraCapture::Convert(
    scoped_refptr<media::VideoFrame> frame,
    media::VideoFramePool& pool,
    media::VideoFrameConverter& converter) {
  if (!frame || frame->visible_rect().IsEmpty()) {
    return nullptr;
  }
  if (frame->HasMappableSharedImage()) {
    frame = media::ConvertToMemoryMappedFrame(std::move(frame));
  }
  if (!frame || !frame->HasDirectCpuAccess()) {
    return nullptr;
  }
  const gfx::Size target(kAccountVideoWidth, kAccountVideoHeight);
  const auto transformation =
      frame->metadata().transformation.value_or(media::kNoTransformation);
  if (transformation.rotation != media::VIDEO_ROTATION_0 &&
      transformation.rotation != media::VIDEO_ROTATION_90 &&
      transformation.rotation != media::VIDEO_ROTATION_180 &&
      transformation.rotation != media::VIDEO_ROTATION_270) {
    return nullptr;
  }
  const gfx::Size before_rotation =
      transformation.IsOrthogonal() ? gfx::Size(target.height(), target.width())
                                    : target;
  const auto visible = frame->visible_rect();
  const int left = (visible.x() + 1) & ~1, top = (visible.y() + 1) & ~1;
  const gfx::Rect aligned(left, top, (visible.right() & ~1) - left,
                          (visible.bottom() & ~1) - top);
  if (aligned.IsEmpty()) {
    return nullptr;
  }
  const gfx::Rect crop =
      media::ComputeLetterboxRegionForI420(aligned, before_rotation);
  auto cropped = media::VideoFrame::WrapVideoFrame(frame, frame->format(), crop,
                                                   before_rotation);
  if (!cropped) {
    return nullptr;
  }
  auto scaled = pool.CreateFrame(media::PIXEL_FORMAT_I420, before_rotation,
                                 gfx::Rect(before_rotation), before_rotation,
                                 frame->timestamp());
  if (!scaled || !converter.ConvertAndScale(*cropped, *scaled).is_ok()) {
    return nullptr;
  }
  auto source_space = scaled->ColorSpace().GetAsFullRangeRGB().ToSkColorSpace();
  if (!source_space) {
    return nullptr;
  }
  constexpr auto rgb_format = [] {
    if constexpr (kN32_SkColorType == kRGBA_8888_SkColorType) {
      return media::PIXEL_FORMAT_ABGR;
    } else {
      return media::PIXEL_FORMAT_ARGB;
    }
  }();
  auto native_rgb =
      pool.CreateFrame(rgb_format, before_rotation, gfx::Rect(before_rotation),
                       before_rotation, frame->timestamp());
  auto srgb =
      pool.CreateFrame(rgb_format, before_rotation, gfx::Rect(before_rotation),
                       before_rotation, frame->timestamp());
  if (!native_rgb || !srgb) {
    return nullptr;
  }
  media::PaintCanvasVideoRenderer::ConvertVideoFrameToRGBPixels(
      scaled.get(), native_rgb->writable_span(0), native_rgb->stride(0),
      kN32_SkColorType, false, media::PaintCanvasVideoRenderer::kFilterBilinear,
      true);
  SkPixmap source_pixels(
      SkImageInfo::Make(before_rotation.width(), before_rotation.height(),
                        kN32_SkColorType, kOpaque_SkAlphaType,
                        std::move(source_space)),
      native_rgb->data(0), native_rgb->stride(0));
  const auto srgb_info = SkImageInfo::Make(
      before_rotation.width(), before_rotation.height(), kN32_SkColorType,
      kOpaque_SkAlphaType, SkColorSpace::MakeSRGB());
  if (!source_pixels.readPixels(srgb_info, srgb->writable_data(0),
                                srgb->stride(0))) {
    return nullptr;
  }
  if (transformation.rotation != media::VIDEO_ROTATION_0) {
    auto rotated = pool.CreateFrame(rgb_format, target, gfx::Rect(target),
                                    target, frame->timestamp());
    if (!rotated ||
        libyuv::ARGBRotate(
            srgb->data(0), base::checked_cast<int>(srgb->stride(0)),
            rotated->writable_data(0),
            base::checked_cast<int>(rotated->stride(0)),
            before_rotation.width(), before_rotation.height(),
            static_cast<libyuv::RotationMode>(transformation.rotation)) != 0) {
      return nullptr;
    }
    srgb = std::move(rotated);
  }
  if (transformation.mirrored) {
    auto mirrored = pool.CreateFrame(rgb_format, target, gfx::Rect(target),
                                     target, frame->timestamp());
    if (!mirrored ||
        libyuv::ARGBMirror(srgb->data(0),
                           base::checked_cast<int>(srgb->stride(0)),
                           mirrored->writable_data(0),
                           base::checked_cast<int>(mirrored->stride(0)),
                           target.width(), target.height()) != 0) {
      return nullptr;
    }
    srgb = std::move(mirrored);
  }
  srgb->set_color_space(gfx::ColorSpace::CreateSRGB());
  auto output = pool.CreateFrame(media::PIXEL_FORMAT_I420, target,
                                 gfx::Rect(target), target, frame->timestamp());
  if (!output || !converter.ConvertAndScale(*srgb, *output).is_ok()) {
    return nullptr;
  }
  output->metadata() = media::VideoFrameMetadata();
  output->metadata().frame_rate = kAccountVideoFrameRate;
  return output;
}
bool AccountCameraCapture::Push(scoped_refptr<media::VideoFrame> frame) {
  auto converted = Convert(std::move(frame), pool_, converter_);
  if (!converted) {
    return false;
  }
  latest_ = std::move(converted);
  arrival_time_ = base::TimeTicks::Now();
  if (!timer_.IsRunning()) {
    origin_time_ = arrival_time_;
    origin_timestamp_ = latest_->timestamp();
    next_index_ = 0;
    Tick();
    timer_.Start(FROM_HERE, base::Seconds(1.0 / kAccountVideoFrameRate),
                 base::BindRepeating(&AccountCameraCapture::Tick,
                                     base::Unretained(this)));
  }
  return true;
}
void AccountCameraCapture::Tick() {
  const auto now = base::TimeTicks::Now();
  // Source liveness is monitored separately; never preserve a stale image
  // indefinitely.
  if (!latest_ || now - arrival_time_ > base::Seconds(2)) {
    return;
  }
  const int64_t elapsed = (now - origin_time_).InMicroseconds();
  const int64_t elapsed_index =
      elapsed / 1000000 * kAccountVideoFrameRate +
      elapsed % 1000000 * kAccountVideoFrameRate / 1000000;
  const int64_t index = std::max(next_index_, elapsed_index);
  const auto offset = base::Seconds(index / kAccountVideoFrameRate) +
                      base::Microseconds(index % kAccountVideoFrameRate *
                                         1000000 / kAccountVideoFrameRate);
  const auto next_offset =
      base::Seconds((index + 1) / kAccountVideoFrameRate) +
      base::Microseconds((index + 1) % kAccountVideoFrameRate * 1000000 /
                         kAccountVideoFrameRate);
  auto frame = media::VideoFrame::WrapVideoFrame(latest_, latest_->format(),
                                                 latest_->visible_rect(),
                                                 latest_->natural_size());
  if (!frame) {
    return;
  }
  frame->set_timestamp(origin_timestamp_ + offset);
  frame->metadata().reference_time = origin_time_ + offset;
  frame->metadata().frame_duration = next_offset - offset;
  frame->metadata().wallclock_frame_duration = next_offset - offset;
  next_index_ = index + 1;
  output_.Run(std::move(frame), origin_time_ + offset);
}
}  // namespace blink
