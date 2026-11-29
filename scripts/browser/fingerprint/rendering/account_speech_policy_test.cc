// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/renderer/modules/speech/account_speech_policy.h"

#include <algorithm>
#include <array>
#include <utility>

#include "testing/gtest/include/gtest/gtest.h"
#include "third_party/blink/renderer/platform/account_fingerprint.h"

namespace blink {
namespace {

std::array<uint8_t, 32> Seed(uint8_t value) {
  std::array<uint8_t, 32> seed = {};
  seed.fill(value);
  return seed;
}

mojom::blink::SpeechSynthesisVoicePtr Voice(const char* name,
                                            const char* language,
                                            bool is_default = false) {
  auto voice = mojom::blink::SpeechSynthesisVoice::New();
  voice->name = name;
  voice->voice_uri = name;
  voice->lang = language;
  voice->is_local_service = true;
  voice->is_default = is_default;
  return voice;
}

Vector<mojom::blink::SpeechSynthesisVoicePtr> Voices(bool reversed = false) {
  Vector<mojom::blink::SpeechSynthesisVoicePtr> result;
  result.push_back(Voice("Host Chinese Default", "zh-CN", true));
  result.push_back(Voice("English One", "en-US"));
  result.push_back(Voice("English Two", "en-US"));
  result.push_back(Voice("Taiwan One", "zh-TW"));
  if (reversed) {
    std::reverse(result.begin(), result.end());
  }
  return result;
}

TEST(AccountSpeechPolicyTest, DefaultLanguageDoesNotUseTheHostDefault) {
  const AccountFingerprint account(Seed(1));
  auto voices = AccountSpeechVoices(account, Voices(), "en-US");
  ASSERT_EQ(voices.size(), 3U);
  EXPECT_TRUE(voices[0].visible->is_default);
  EXPECT_EQ(voices[0].visible->lang, "en-US");
  EXPECT_FALSE(voices[0].visible->name.contains("English"));
  for (const auto& voice : voices) {
    EXPECT_FALSE(voice.visible->voice_uri.contains("Host"));
    EXPECT_FALSE(voice.visible->name.contains("Host"));
    EXPECT_FALSE(voice.backend_name.empty());
    if (voice.visible->lang != "en-US") {
      EXPECT_FALSE(voice.visible->is_default);
    }
  }
}

TEST(AccountSpeechPolicyTest, ExactLocaleWinsOverTheSameLanguageRegion) {
  const AccountFingerprint account(Seed(1));
  auto voices = AccountSpeechVoices(account, Voices(), "zh-TW");
  ASSERT_EQ(voices.size(), 3U);
  EXPECT_TRUE(voices[0].visible->is_default);
  EXPECT_EQ(voices[0].visible->lang, "zh-TW");
  EXPECT_EQ(voices[0].backend_name, "Taiwan One");
}

TEST(AccountSpeechPolicyTest, SelectionDoesNotDependOnSystemEnumerationOrder) {
  const AccountFingerprint account(Seed(1));
  auto first = AccountSpeechVoices(account, Voices(), "en-US");
  auto second = AccountSpeechVoices(account, Voices(true), "en-US");
  ASSERT_EQ(first.size(), second.size());
  for (wtf_size_t index = 0; index < first.size(); ++index) {
    EXPECT_EQ(first[index].backend_name, second[index].backend_name);
    EXPECT_EQ(first[index].visible->name, second[index].visible->name);
    EXPECT_EQ(first[index].visible->voice_uri,
              second[index].visible->voice_uri);
  }
}

TEST(AccountSpeechPolicyTest, VisibleIdentifiersAreStableAndAccountSpecific) {
  const AccountFingerprint account(Seed(1));
  const AccountFingerprint other(Seed(2));
  auto first = AccountSpeechVoices(account, Voices(), "en-US");
  auto repeated = AccountSpeechVoices(account, Voices(), "en-US");
  auto different = AccountSpeechVoices(other, Voices(), "en-US");
  ASSERT_EQ(first.size(), repeated.size());
  ASSERT_EQ(first.size(), different.size());
  EXPECT_EQ(first[0].visible->name, "Voice en-us 4356c8a44b2dfecc");
  EXPECT_EQ(first[0].visible->voice_uri,
            "urn:voice:en-us:4356c8a44b2dfecc");
  EXPECT_EQ(first[0].visible->voice_uri, repeated[0].visible->voice_uri);
  EXPECT_NE(first[0].visible->voice_uri, different[0].visible->voice_uri);
}

TEST(AccountSpeechPolicyTest, MissingLanguageDoesNotInventAHostDefaultVoice) {
  const AccountFingerprint account(Seed(1));
  auto voices = AccountSpeechVoices(account, Voices(), "ar-SA");
  for (const auto& voice : voices) {
    EXPECT_FALSE(voice.visible->is_default);
  }
}

TEST(AccountSpeechPolicyTest, InvalidMetadataIsNotExposed) {
  const AccountFingerprint account(Seed(1));
  auto voices = Voices();
  voices.push_back(nullptr);
  voices.push_back(Voice("Missing Language", ""));
  voices.push_back(Voice("Invalid Language", "en-US\nzh-CN"));
  auto result = AccountSpeechVoices(account, std::move(voices), "en-US");
  EXPECT_EQ(result.size(), 3U);
  EXPECT_TRUE(AccountSpeechLanguageMatches("zh_TW", "zh-CN"));
  EXPECT_FALSE(AccountSpeechLanguageMatches("", "zh-TW"));
  EXPECT_FALSE(AccountSpeechLanguageMatches("en-US", "zh-TW"));
}

TEST(AccountSpeechPolicyTest, RemoteVoicesCannotBecomeAvailableOrDefault) {
  const AccountFingerprint account(Seed(1));
  auto voices = Voices();
  auto remote = Voice("Remote Service", "ar-SA", true);
  remote->is_local_service = false;
  voices.push_back(std::move(remote));
  auto result = AccountSpeechVoices(account, std::move(voices), "ar-SA");
  ASSERT_EQ(result.size(), 3U);
  for (const auto& voice : result) {
    EXPECT_TRUE(voice.visible->is_local_service);
    EXPECT_FALSE(voice.visible->is_default);
    EXPECT_NE(voice.backend_name, "Remote Service");
  }
}

TEST(AccountSpeechPolicyTest, VersionTwoKeepsRealVoiceNamesAndUris) {
  const AccountFingerprint account(Seed(1), 2);
  auto input = Voices();
  for (auto& voice : input) {
    voice->voice_uri = "local://" + voice->name;
  }
  auto voices = AccountSpeechVoices(account, std::move(input), "en-US");
  ASSERT_EQ(voices.size(), 3u);
  EXPECT_TRUE(voices[0].visible->is_default);
  EXPECT_EQ(voices[0].visible->lang, "en-US");
  for (const auto& voice : voices) {
    EXPECT_EQ(voice.visible->name, voice.backend_name);
    EXPECT_EQ(voice.visible->voice_uri, "local://" + voice.backend_name);
    EXPECT_FALSE(voice.visible->name.starts_with("Voice "));
    EXPECT_FALSE(voice.visible->voice_uri.starts_with("urn:voice:"));
  }
}

TEST(AccountSpeechPolicyTest, VersionTwoSelectsOnlyRealLocalVoicesStably) {
  const AccountFingerprint account(Seed(2), 2);
  auto first = AccountSpeechVoices(account, Voices(), "zh-TW");
  auto reversed = AccountSpeechVoices(account, Voices(true), "zh-TW");
  ASSERT_EQ(first.size(), reversed.size());
  ASSERT_EQ(first.size(), 3u);
  EXPECT_TRUE(first[0].visible->is_default);
  EXPECT_EQ(first[0].visible->name, "Taiwan One");
  for (wtf_size_t index = 0; index < first.size(); ++index) {
    EXPECT_EQ(first[index].visible->name, reversed[index].visible->name);
    EXPECT_EQ(first[index].visible->voice_uri, first[index].backend_name);
  }
  auto input = Voices();
  auto remote = Voice("Remote Service", "ar-SA", true);
  remote->is_local_service = false;
  input.push_back(std::move(remote));
  auto local = AccountSpeechVoices(account, std::move(input), "ar-SA");
  ASSERT_EQ(local.size(), 3u);
  for (const auto& voice : local) {
    EXPECT_TRUE(voice.visible->is_local_service);
    EXPECT_FALSE(voice.visible->is_default);
    EXPECT_NE(voice.visible->name, "Remote Service");
  }
}

}  // namespace
}  // namespace blink
