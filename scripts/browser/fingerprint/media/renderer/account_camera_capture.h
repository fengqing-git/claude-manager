// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef THIRD_PARTY_BLINK_RENDERER_MODULES_MEDIASTREAM_ACCOUNT_CAMERA_CAPTURE_H_
#define THIRD_PARTY_BLINK_RENDERER_MODULES_MEDIASTREAM_ACCOUNT_CAMERA_CAPTURE_H_
#include "base/functional/callback.h"
#include "base/time/time.h"
#include "base/timer/timer.h"
#include "media/base/video_frame.h"
#include "media/base/video_frame_converter.h"
#include "media/base/video_frame_pool.h"
#include "third_party/blink/renderer/modules/modules_export.h"
namespace blink {
class MODULES_EXPORT AccountCameraCapture {
 public:
  using Output = base::RepeatingCallback<void(scoped_refptr<media::VideoFrame>,
                                              base::TimeTicks)>;
  explicit AccountCameraCapture(Output output);
  ~AccountCameraCapture();
  bool Push(scoped_refptr<media::VideoFrame> frame);
  static scoped_refptr<media::VideoFrame> Convert(
      scoped_refptr<media::VideoFrame> frame,
      media::VideoFramePool& pool,
      media::VideoFrameConverter& converter);

 private:
  void Tick();
  const Output output_;
  base::RepeatingTimer timer_;
  media::VideoFramePool pool_;
  media::VideoFrameConverter converter_;
  scoped_refptr<media::VideoFrame> latest_;
  base::TimeTicks origin_time_;
  base::TimeTicks arrival_time_;
  base::TimeDelta origin_timestamp_;
  int64_t next_index_ = 0;
};
}  // namespace blink
#endif
