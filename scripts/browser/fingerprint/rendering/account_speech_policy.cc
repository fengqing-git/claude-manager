// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/renderer/modules/speech/account_speech_policy.h"

#include <algorithm>
#include <cstdint>
#include <map>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include "base/strings/stringprintf.h"
#include "third_party/blink/renderer/platform/account_fingerprint.h"

namespace blink {

namespace {

constexpr uint32_t kVoiceDomain = 0x564f4931;
constexpr size_t kMaximumVoices = 4096;

std::string LanguageKey(const String& value) {
  String copy = value;
  copy.Replace('_', '-');
  return copy.ToAsciiLower().Utf8();
}

std::string PrimaryLanguage(std::string_view language) {
  return std::string(language.substr(0, language.find('-')));
}

bool ValidLanguage(std::string_view language) {
  if (language.empty() || language.size() > 64 || language.front() == '-' ||
      language.back() == '-') {
    return false;
  }
  size_t segment_size = 0;
  for (unsigned char character : language) {
    if (character == '-') {
      if (segment_size == 0 || segment_size > 8) {
        return false;
      }
      segment_size = 0;
    } else {
      if (!((character >= 'a' && character <= 'z') ||
            (character >= '0' && character <= '9'))) {
        return false;
      }
      ++segment_size;
    }
  }
  return segment_size != 0 && segment_size <= 8;
}

uint32_t NameKey(std::string_view value) {
  uint32_t key = 2166136261U;
  for (unsigned char character : value) {
    key = (key ^ character) * 16777619U;
  }
  return key;
}

uint32_t Rank(const AccountFingerprint& account,
              const mojom::blink::SpeechSynthesisVoice& voice) {
  return account.ProfileWord(
      kVoiceDomain, NameKey(LanguageKey(voice.lang) + "\n" + voice.name.Utf8() +
                            "\n" + voice.voice_uri.Utf8()));
}

}  // namespace

bool AccountSpeechLanguageMatches(const String& voice_language,
                                  const String& language) {
  const std::string voice_key = LanguageKey(voice_language);
  const std::string language_key = LanguageKey(language);
  return ValidLanguage(voice_key) && ValidLanguage(language_key) &&
         PrimaryLanguage(voice_key) == PrimaryLanguage(language_key);
}

Vector<AccountSpeechVoice> AccountSpeechVoices(
    const AccountFingerprint& account,
    Vector<mojom::blink::SpeechSynthesisVoicePtr> voices,
    const String& preferred_language) {
  std::map<std::string, std::vector<mojom::blink::SpeechSynthesisVoicePtr>>
      groups;
  size_t examined = 0;
  for (auto& voice : voices) {
    if (++examined > kMaximumVoices) {
      break;
    }
    if (!voice || !voice->is_local_service || voice->name.empty() ||
        voice->name.length() > 512 || voice->voice_uri.length() > 1024 ||
        voice->lang.empty() || voice->lang.length() > 64) {
      continue;
    }
    voice->lang.Replace('_', '-');
    if (!ValidLanguage(LanguageKey(voice->lang))) {
      continue;
    }
    const std::string key = LanguageKey(voice->lang) +
                            (voice->is_local_service ? "\nlocal" : "\nremote");
    groups[key].push_back(std::move(voice));
  }

  Vector<AccountSpeechVoice> result;
  for (auto& [key, candidates] : groups) {
    std::ranges::sort(candidates,
                      [&account](const auto& left, const auto& right) {
                        const uint32_t left_rank = Rank(account, *left);
                        const uint32_t right_rank = Rank(account, *right);
                        if (left_rank != right_rank) {
                          return left_rank < right_rank;
                        }
                        return left->name.Utf8() < right->name.Utf8();
                      });
    auto selected = std::move(candidates.front());
    String backend_name = selected->name;
    if (!account.UsesNativeReadbacks()) {
      const uint32_t token = account.ProfileWord(kVoiceDomain, NameKey(key));
      const uint32_t token_tail =
          account.ProfileWord(kVoiceDomain, NameKey(key) ^ 0x80000000U);
      const std::string language = LanguageKey(selected->lang);
      selected->name = String::FromUtf8(base::StringPrintf(
          "Voice %s %08x%08x", language.c_str(), token, token_tail));
      selected->voice_uri = String::FromUtf8(base::StringPrintf(
          "urn:voice:%s:%08x%08x", language.c_str(), token, token_tail));
    }
    selected->is_default = false;
    result.push_back(
        AccountSpeechVoice{std::move(selected), std::move(backend_name)});
  }

  const std::string preferred = LanguageKey(preferred_language);
  wtf_size_t default_index = result.size();
  for (wtf_size_t index = 0; index < result.size(); ++index) {
    const auto& voice = result[index].visible;
    if (!voice->is_local_service ||
        !AccountSpeechLanguageMatches(voice->lang, preferred_language)) {
      continue;
    }
    if (default_index == result.size()) {
      default_index = index;
    }
    if (LanguageKey(voice->lang) == preferred) {
      default_index = index;
      break;
    }
  }
  if (default_index != result.size()) {
    result[default_index].visible->is_default = true;
    if (default_index != 0) {
      std::swap(result[0], result[default_index]);
    }
  }
  return result;
}

}  // namespace blink
