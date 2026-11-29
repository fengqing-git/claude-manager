// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef THIRD_PARTY_BLINK_RENDERER_PLATFORM_MEDIASTREAM_ACCOUNT_AUDIO_CAPTURE_H_
#define THIRD_PARTY_BLINK_RENDERER_PLATFORM_MEDIASTREAM_ACCOUNT_AUDIO_CAPTURE_H_
#include <memory>

#include "base/functional/callback.h"
#include "base/time/time.h"
#include "media/base/audio_converter.h"
#include "media/base/audio_fifo.h"
#include "media/base/audio_glitch_info.h"
#include "third_party/blink/renderer/platform/platform_export.h"
namespace blink {
class PLATFORM_EXPORT AccountAudioCapture final
    : public media::AudioConverter::InputCallback {
 public:
  using Output = base::RepeatingCallback<void(const media::AudioBus&,
                                              base::TimeTicks,
                                              const media::AudioGlitchInfo&)>;
  explicit AccountAudioCapture(const media::AudioParameters& input);
  ~AccountAudioCapture() override;
  static media::AudioParameters OutputFormat();
  bool Push(const media::AudioBus& audio,
            base::TimeTicks reference_time,
            const media::AudioGlitchInfo& glitch,
            const Output& output);

 private:
  double ProvideInput(media::AudioBus* audio,
                      uint32_t frames_delayed,
                      const media::AudioGlitchInfo& glitch) override;
  const media::AudioParameters input_;
  std::unique_ptr<media::AudioConverter> converter_;
  std::unique_ptr<media::AudioFifo> fifo_;
  std::unique_ptr<media::AudioBus> output_bus_;
  int minimum_input_ = 0;
  base::TimeTicks next_output_time_;
  media::AudioGlitchInfo::Accumulator pending_glitches_;
};
}  // namespace blink
#endif
