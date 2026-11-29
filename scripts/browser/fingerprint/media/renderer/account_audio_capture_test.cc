// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "third_party/blink/renderer/platform/mediastream/account_audio_capture.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <utility>
#include <vector>

#include "base/functional/bind.h"
#include "base/task/single_thread_task_runner.h"
#include "base/test/bind.h"
#include "base/test/task_environment.h"
#include "media/base/audio_bus.h"
#include "testing/gtest/include/gtest/gtest.h"
#include "third_party/blink/public/common/fingerprinting/account_media_profile.h"
#include "third_party/blink/public/platform/modules/mediastream/web_media_stream_audio_sink.h"
#include "third_party/blink/renderer/platform/mediastream/media_stream_audio_source.h"
#include "third_party/blink/renderer/platform/mediastream/media_stream_audio_track.h"
namespace blink {
namespace {
TEST(AccountAudioCaptureTest, RealStereoSignalIsResampledAndMixedTo48000Mono) {
  media::AudioParameters input(media::AudioParameters::AUDIO_PCM_LOW_LATENCY,
                               media::ChannelLayoutConfig::Stereo(), 44100,
                               441);
  AccountAudioCapture capture(input);
  auto bus = media::AudioBus::Create(input);
  std::vector<float> observed;
  std::vector<base::TimeTicks> times;
  auto output = base::BindLambdaForTesting([&](const media::AudioBus& audio,
                                               base::TimeTicks time,
                                               const media::AudioGlitchInfo&) {
    EXPECT_EQ(audio.channels(), 1);
    EXPECT_EQ(audio.frames(), 480);
    observed.insert(observed.end(), audio.channel(0).begin(),
                    audio.channel(0).end());
    times.push_back(time);
  });
  const auto start = base::TimeTicks() + base::Seconds(10);
  for (int block = 0; block < 110; ++block) {
    for (int index = 0; index < 441; ++index) {
      const float value = 0.5f * std::sin(2 * 3.141592653589793 * 997 *
                                          (block * 441 + index) / 44100);
      bus->channel(0)[index] = value;
      bus->channel(1)[index] = value;
    }
    ASSERT_TRUE(
        capture.Push(*bus, start + base::Milliseconds(block * 10), {}, output));
  }
  ASSERT_GT(observed.size(), 48000u);
  int crossings = 0;
  double energy = 0;
  for (size_t index = 4801; index < 48000; ++index) {
    EXPECT_TRUE(std::isfinite(observed[index]));
    energy += observed[index] * observed[index];
    if (observed[index - 1] < 0 && observed[index] >= 0) {
      ++crossings;
    }
  }
  EXPECT_NEAR(crossings, 997 * 0.9, 3);
  EXPECT_NEAR(energy / (48000 - 4801), 0.125, 0.01);
  for (size_t index = 1; index < times.size(); ++index) {
    EXPECT_EQ(times[index] - times[index - 1], base::Milliseconds(10));
  }
}
TEST(AccountAudioCaptureTest,
     OppositeRealChannelsDownmixWithoutFabricatingNoise) {
  media::AudioParameters input(media::AudioParameters::AUDIO_PCM_LOW_LATENCY,
                               media::ChannelLayoutConfig::Stereo(), 48000,
                               480);
  AccountAudioCapture capture(input);
  auto bus = media::AudioBus::Create(input);
  std::fill(bus->channel(0).begin(), bus->channel(0).end(), 0.25f);
  std::fill(bus->channel(1).begin(), bus->channel(1).end(), -0.25f);
  int blocks = 0;
  auto output = base::BindLambdaForTesting([&](const media::AudioBus& audio,
                                               base::TimeTicks,
                                               const media::AudioGlitchInfo&) {
    ++blocks;
    for (float sample : audio.channel(0)) {
      EXPECT_FLOAT_EQ(sample, 0.0f);
    }
  });
  for (int index = 0; index < 5; ++index) {
    ASSERT_TRUE(capture.Push(
        *bus,
        base::TimeTicks() + base::Seconds(1) + base::Milliseconds(10 * index),
        {}, output));
  }
  EXPECT_EQ(blocks, 5);
}
}  // namespace

class AccountAudioCaptureTrackTest : public testing::Test {
 protected:
  class Source final : public MediaStreamAudioSource {
   public:
    Source(bool local, mojom::MediaStreamType type)
        : MediaStreamAudioSource(
              base::SingleThreadTaskRunner::GetCurrentDefault(),
              local) {
      SetDevice(MediaStreamDevice(type, "physical-input", "Test input"));
    }
    void Format(const media::AudioParameters& params) { SetFormat(params); }
    void Deliver(const media::AudioBus& audio, base::TimeTicks time) {
      DeliverDataToTracks(audio, time, {});
    }
  };

  class Sink final : public WebMediaStreamAudioSink {
   public:
    void OnSetFormat(const media::AudioParameters& params) override {
      format = params;
      ++formats;
    }
    void OnData(const media::AudioBus& audio, base::TimeTicks time) override {
      EXPECT_GT(formats, 0);
      EXPECT_EQ(audio.channels(), format.channels());
      EXPECT_EQ(audio.frames(), format.frames_per_buffer());
      if (!times.empty()) {
        EXPECT_EQ(time - times.back(), format.GetBufferDuration());
      }
      times.push_back(time);
      samples.assign(audio.channel(0).begin(), audio.channel(0).end());
      if (audio.channels() == 2) {
        second_samples.assign(audio.channel(1).begin(), audio.channel(1).end());
      }
      for (int channel = 0; channel < audio.channels(); ++channel) {
        for (float value : audio.channel(channel)) {
          EXPECT_TRUE(std::isfinite(value));
        }
      }
    }
    media::AudioParameters format;
    int formats = 0;
    std::vector<float> samples;
    std::vector<float> second_samples;
    std::vector<base::TimeTicks> times;
  };

  class Connection final {
   public:
    Connection(Source& source, const std::string& id)
        : track(source.CreateMediaStreamAudioTrack(id)) {
      AccountAudioCaptureTrackTest::Connect(source, track.get());
      track->AddSink(&sink);
    }
    ~Connection() { track->Stop(); }
    Sink sink;
    std::unique_ptr<MediaStreamAudioTrack> track;
  };

  void SetUp() override {
    std::array<uint8_t, 32> seed;
    seed.fill(42);
    ConfigureAccountMediaProfile(seed);
  }

  static void Connect(Source& source, MediaStreamAudioTrack* track) {
    track->Start(base::BindOnce(&MediaStreamAudioSource::StopAudioDeliveryTo,
                                base::Unretained(&source),
                                base::Unretained(track)));
    source.deliverer_.AddConsumer(track);
  }

  static media::AudioParameters NativeFormat(int rate = 44100) {
    return media::AudioParameters(media::AudioParameters::AUDIO_PCM_LOW_LATENCY,
                                  media::ChannelLayoutConfig::Stereo(), rate,
                                  rate / 100);
  }

  void Pump(Source& source, int blocks) {
    const auto params = source.GetAudioParameters();
    auto input = media::AudioBus::Create(params);
    std::fill(input->channel(0).begin(), input->channel(0).end(), 0.25f);
    std::fill(input->channel(1).begin(), input->channel(1).end(), 0.75f);
    for (int block = 0; block < blocks; ++block) {
      source.Deliver(*input, base::TimeTicks() + base::Seconds(1) +
                                 base::Milliseconds(10 * blocks_++));
    }
  }

  static void ExpectFixedOutput(const Connection& connection) {
    const auto& sink = connection.sink;
    ASSERT_GT(sink.times.size(), 10u);
    EXPECT_EQ(sink.format.sample_rate(), 48000);
    EXPECT_EQ(sink.format.channels(), 1);
    EXPECT_EQ(sink.samples.size(), 480u);
    for (float value : sink.samples) {
      EXPECT_NEAR(value, 0.5f, 0.0002f);
    }
    MediaStreamTrackPlatform::Settings settings;
    settings.sample_rate = 44100;
    settings.channel_count = 2;
    connection.track->GetSettings(settings);
    EXPECT_EQ(settings.sample_rate, 48000);
    EXPECT_EQ(settings.channel_count, 1);
    EXPECT_TRUE(connection.track->GetOutputFormat().Equals(sink.format));
  }

  base::test::TaskEnvironment task_environment_;
  int blocks_ = 0;
};

TEST_F(AccountAudioCaptureTrackTest,
       FirstAndPendingFactoryTracksReceiveRealResampledMonoData) {
  Source source(true, mojom::MediaStreamType::DEVICE_AUDIO_CAPTURE);
  source.Format(NativeFormat());
  Connection original(source, "original-gum-id");
  Pump(source, 55);
  Connection pending(source, "clone-or-pending-id");
  Pump(source, 55);
  ExpectFixedOutput(original);
  ExpectFixedOutput(pending);
  EXPECT_EQ(source.NumTracks(), 2u);
  EXPECT_EQ(source.GetAudioParameters().sample_rate(), 44100);
  EXPECT_EQ(source.GetAudioParameters().channels(), 2);
  EXPECT_EQ(source.GetAudioParameters().frames_per_buffer(), 441);
}

TEST_F(AccountAudioCaptureTrackTest,
       ChangedNativeFormatAndReusedSourceKeepEveryConsumerConverted) {
  Source source(true, mojom::MediaStreamType::DEVICE_AUDIO_CAPTURE);
  source.Format(NativeFormat());
  Connection original(source, "first-gum-id");
  Pump(source, 30);
  Connection keeper(source, "clone-id");
  Pump(source, 30);
  original.track->Stop();
  keeper.sink.times.clear();
  source.Format(NativeFormat(96000));
  Connection reused(source, "reused-gum-id");
  Pump(source, 55);
  ExpectFixedOutput(keeper);
  ExpectFixedOutput(reused);
  EXPECT_EQ(source.GetAudioParameters().sample_rate(), 96000);
  EXPECT_EQ(source.GetAudioParameters().channels(), 2);
  const size_t stopped_blocks = original.sink.times.size();
  Pump(source, 5);
  EXPECT_EQ(original.sink.times.size(), stopped_blocks);

  Source fresh(true, mojom::MediaStreamType::DEVICE_AUDIO_CAPTURE);
  fresh.Format(NativeFormat());
  Connection lifecycle(fresh, "fresh-gum-id");
  Pump(fresh, 30);
  ExpectFixedOutput(lifecycle);
}

TEST_F(AccountAudioCaptureTrackTest,
       WebAudioDisplayAndRemoteFactoriesPreserveNativeSamplesAndSettings) {
  for (const auto [local, type] :
       {std::pair{true, mojom::MediaStreamType::NO_SERVICE},
        std::pair{true, mojom::MediaStreamType::DISPLAY_AUDIO_CAPTURE},
        std::pair{false, mojom::MediaStreamType::DEVICE_AUDIO_CAPTURE}}) {
    Source source(local, type);
    source.Format(NativeFormat());
    Connection connection(source, "unmanaged-track-id");
    Pump(source, 2);
    EXPECT_EQ(connection.sink.format.sample_rate(), 44100);
    EXPECT_EQ(connection.sink.format.channels(), 2);
    ASSERT_EQ(connection.sink.samples.size(), 441u);
    for (float value : connection.sink.samples) {
      EXPECT_FLOAT_EQ(value, 0.25f);
    }
    for (float value : connection.sink.second_samples) {
      EXPECT_FLOAT_EQ(value, 0.75f);
    }
    MediaStreamTrackPlatform::Settings settings;
    settings.sample_rate = 44100;
    settings.channel_count = 2;
    connection.track->GetSettings(settings);
    EXPECT_EQ(settings.sample_rate, 44100);
    EXPECT_EQ(settings.channel_count, 2);
  }
}
}  // namespace blink
