// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "third_party/blink/renderer/platform/mediastream/account_audio_capture.h"

#include "base/check.h"
#include "base/numerics/safe_conversions.h"
#include "media/base/audio_bus.h"
#include "media/base/audio_timestamp_helper.h"
#include "media/base/limits.h"
#include "third_party/blink/public/common/fingerprinting/account_media_profile.h"
namespace blink {
media::AudioParameters AccountAudioCapture::OutputFormat() {
  return media::AudioParameters(media::AudioParameters::AUDIO_PCM_LOW_LATENCY,
                                media::ChannelLayoutConfig::Mono(),
                                kAccountAudioSampleRate,
                                kAccountAudioFramesPerBuffer);
}
AccountAudioCapture::AccountAudioCapture(const media::AudioParameters& input)
    : input_(input) {
  CHECK(input.IsValid());
  converter_ =
      std::make_unique<media::AudioConverter>(input, OutputFormat(), true);
  converter_->AddInput(this);
  converter_->PrimeWithSilence();
  minimum_input_ =
      converter_->GetMaxInputFramesRequested(kAccountAudioFramesPerBuffer);
  CHECK_GT(minimum_input_, 0);
  fifo_ = std::make_unique<media::AudioFifo>(
      input.channels(), minimum_input_ + input.frames_per_buffer());
  output_bus_ = media::AudioBus::Create(OutputFormat());
}
AccountAudioCapture::~AccountAudioCapture() {
  converter_->RemoveInput(this);
}
bool AccountAudioCapture::Push(const media::AudioBus& audio,
                               base::TimeTicks reference_time,
                               const media::AudioGlitchInfo& glitch,
                               const Output& output) {
  if (audio.channels() != input_.channels() || audio.frames() <= 0 ||
      audio.frames() > media::limits::kMaxSamplesPerPacket) {
    return false;
  }
  if (fifo_->frames() + audio.frames() > fifo_->max_frames()) {
    auto larger = std::make_unique<media::AudioFifo>(
        input_.channels(), minimum_input_ + audio.frames());
    if (fifo_->frames()) {
      auto retained = media::AudioBus::Create(
          input_.channels(), base::checked_cast<int>(fifo_->frames()));
      fifo_->Consume(retained.get(), 0, retained->frames());
      larger->Push(retained.get());
    }
    fifo_ = std::move(larger);
  }
  if (next_output_time_.is_null()) {
    next_output_time_ = reference_time;
  }
  const auto expected_time =
      next_output_time_ +
      media::AudioTimestampHelper::FramesToTime(
          base::checked_cast<int>(fifo_->frames()), input_.sample_rate());
  if ((reference_time - expected_time).magnitude() > base::Milliseconds(100)) {
    fifo_->Clear();
    converter_->Reset();
    converter_->PrimeWithSilence();
    next_output_time_ = reference_time;
  }
  pending_glitches_.Add(glitch);
  fifo_->Push(&audio);
  while (fifo_->frames() >= static_cast<size_t>(minimum_input_)) {
    converter_->Convert(output_bus_.get());
    output.Run(*output_bus_, next_output_time_,
               pending_glitches_.GetAndReset());
    next_output_time_ += OutputFormat().GetBufferDuration();
  }
  return true;
}
double AccountAudioCapture::ProvideInput(media::AudioBus* audio,
                                         uint32_t,
                                         const media::AudioGlitchInfo&) {
  CHECK_GE(fifo_->frames(), static_cast<size_t>(audio->frames()));
  fifo_->Consume(audio, 0, audio->frames());
  return 1.0;
}
}  // namespace blink
