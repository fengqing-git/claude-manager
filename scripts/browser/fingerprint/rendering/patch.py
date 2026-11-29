"""Checked native font and speech privacy edits for the pinned Chromium tree."""

from pathlib import Path

HERE = Path(__file__).resolve().parent
PLATFORM = "third_party/blink/renderer/platform/"
SPEECH = "third_party/blink/renderer/modules/speech/"
MEDIA = "third_party/blink/renderer/modules/mediastream/"
FONTS = PLATFORM + "fonts/"
ADDITIONS = {
    FONTS + "account_font_policy.h": HERE / "account_font_policy.h",
    FONTS + "account_font_policy.cc": HERE / "account_font_policy.cc",
    FONTS + "account_font_policy_test.cc": HERE / "account_font_policy_test.cc",
    FONTS + "account_font_names.h": HERE / "account_font_names.h",
    FONTS + "account_font_names.cc": HERE / "account_font_names.cc",
    FONTS + "account_font_names_test.cc": HERE / "account_font_names_test.cc",
    FONTS + "mac/account_font_source_mac.h": HERE / "account_font_source_mac.h",
    FONTS + "mac/account_font_source_mac.mm": HERE / "account_font_source_mac.mm",
    SPEECH + "account_speech_policy.h": HERE / "account_speech_policy.h",
    SPEECH + "account_speech_policy.cc": HERE / "account_speech_policy.cc",
    SPEECH + "account_speech_policy_test.cc": HERE / "account_speech_policy_test.cc",
    MEDIA + "account_media_policy.h": HERE / "account_media_policy.h",
    MEDIA + "account_media_policy.cc": HERE / "account_media_policy.cc",
    MEDIA + "account_media_policy_test.cc": HERE / "account_media_policy_test.cc",
}
PATHS = (
    FONTS + "mac/font_platform_data_mac.mm",
    FONTS + "mac/font_platform_data_mac.h",
    FONTS + "mac/font_cache_mac.mm",
    "third_party/blink/renderer/modules/font_access/font_access.cc",
    SPEECH + "speech_synthesis.cc",
    SPEECH + "speech_synthesis_voice.h",
    SPEECH + "speech_synthesis_voice.cc",
    SPEECH + "speech_synthesis_utterance.cc",
    MEDIA + "media_devices.cc",
    MEDIA + "media_stream_track_impl.cc",
    FONTS + "font_cache.cc",
    "third_party/blink/renderer/core/css/css_font_selector.cc",
    "third_party/blink/renderer/core/css/offscreen_font_selector.cc",
)
MARKERS = {
    PATHS[0]: "AccountTrustedSystemFont(",
    PATHS[1]: "allow_account_asset_fallback",
    PATHS[2]: "nullptr, /*allow_account_asset_fallback=*/true)",
    PATHS[3]: "AccountEnglishFontNames(",
    PATHS[4]: "AccountSpeechVoices(",
    PATHS[5]: "BackendName()",
    PATHS[6]: "backend_name_(std::move(backend_name))",
    PATHS[7]: "voice_->BackendName()",
    PATHS[8]: "AccountMediaDeviceLabel(",
    PATHS[9]: "AccountMediaDeviceLabel(",
    PATHS[10]: "AccountTrustedSystemFont(",
    PATHS[11]: "CurrentAccountFingerprint();",
    PATHS[12]: "CurrentAccountFingerprint();",
}


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("A rendering fingerprint anchor is absent or ambiguous")
    return source.replace(before, after, 1)


def include(source, anchor, added):
    return once(source, anchor, anchor + '\n#include "' + added + '"')


def apply(path, source):
    if path not in PATHS or MARKERS[path] in source:
        raise ValueError("Unknown or already patched rendering fingerprint source")
    if path == FONTS + "mac/font_platform_data_mac.mm":
        source = include(source, '#include "third_party/blink/renderer/platform/fonts/font.h"',
                         FONTS + "mac/account_font_source_mac.h")
        source = once(source, "    const FontVariationSettings* variation_settings) {", """    const FontVariationSettings* variation_settings,
    bool allow_account_asset_fallback) {""")
        return once(source, "  DCHECK(ct_font);\n", """  DCHECK(ct_font);
  if (!AccountTrustedSystemFont(ct_font, allow_account_asset_fallback)) {
    return nullptr;
  }
""")

    if path == FONTS + "mac/font_platform_data_mac.h":
        return once(source, "    const FontVariationSettings*);", """    const FontVariationSettings*,
    bool allow_account_asset_fallback = false);""")

    if path == FONTS + "mac/font_cache_mac.mm":
        return once(source, "      platform_data.Orientation(), font_description.FontOpticalSizing(),\n      nullptr);", """      platform_data.Orientation(), font_description.FontOpticalSizing(),
      nullptr, /*allow_account_asset_fallback=*/true);""")

    if path == "third_party/blink/renderer/modules/font_access/font_access.cc":
        source = include(source, '#include "third_party/blink/renderer/modules/font_access/font_access.h"',
                         PLATFORM + "account_fingerprint.h")
        source = include(source, '#include "' + PLATFORM + 'account_fingerprint.h"',
                         FONTS + "font_cache.h")
        source = include(source, '#include "' + FONTS + 'font_cache.h"',
                         FONTS + "font_description.h")
        source = include(source, '#include "' + FONTS + 'font_description.h"',
                         FONTS + "simple_font_data.h")
        source = include(source, '#include "' + FONTS + 'simple_font_data.h"',
                         FONTS + "account_font_names.h")
        source = once(source, "  for (const auto& element : table.fonts()) {", """  for (const auto& element : table.fonts()) {
    const SimpleFontData* account_font = nullptr;
    if (CurrentAccountFingerprint()) {
      FontDescription description;
      description.SetComputedSize(12);
      description.SetSpecifiedSize(12);
      account_font = FontCache::Get().GetFontData(
          description, AtomicString::FromUtf8(element.postscript_name()),
          AlternateFontName::kLocalUniqueFace);
      if (!account_font) {
        continue;
      }
    }""")
        return once(source, "    entries.push_back(MakeGarbageCollected<FontMetadata>(std::move(entry)));", """    if (CurrentAccountFingerprint()) {
      auto english = AccountEnglishFontNames(account_font->PlatformData());
      if (!english) {
        continue;
      }
      entry.family = std::move(english->family);
      entry.full_name = std::move(english->full_name);
      entry.style = std::move(english->style);
    }
    entries.push_back(MakeGarbageCollected<FontMetadata>(std::move(entry)));""")

    if path == SPEECH + "speech_synthesis.cc":
        source = include(source, '#include "third_party/blink/renderer/modules/speech/speech_synthesis.h"',
                         SPEECH + "account_speech_policy.h")
        source = include(source, '#include "' + SPEECH + 'account_speech_policy.h"',
                         PLATFORM + "account_fingerprint.h")
        source = include(source, '#include "' + PLATFORM + 'account_fingerprint.h"',
                         PLATFORM + "language.h")
        return once(source, "  voice_list_.clear();\n  for (auto& mojom_voice : mojom_voices) {", """  voice_list_.clear();
  if (const auto* account = CurrentAccountFingerprint()) {
    for (auto& voice : AccountSpeechVoices(*account, std::move(mojom_voices),
                                           DefaultLanguage())) {
      voice_list_.push_back(MakeGarbageCollected<SpeechSynthesisVoice>(
          std::move(voice.visible), std::move(voice.backend_name)));
    }
    VoicesDidChange();
    return;
  }
  for (auto& mojom_voice : mojom_voices) {""")

    if path == SPEECH + "speech_synthesis_voice.h":
        source = once(source, "      mojom::blink::SpeechSynthesisVoicePtr mojom_voice);", """      mojom::blink::SpeechSynthesisVoicePtr mojom_voice,
      String backend_name = String());""")
        source = once(source, "  bool isDefault() const { return mojom_voice_->is_default; }", """  bool isDefault() const { return mojom_voice_->is_default; }
  const String& BackendName() const {
    return backend_name_.IsNull() ? mojom_voice_->name : backend_name_;
  }""")
        return once(source, "  mojom::blink::SpeechSynthesisVoicePtr mojom_voice_;", """  mojom::blink::SpeechSynthesisVoicePtr mojom_voice_;
  String backend_name_;""")

    if path == SPEECH + "speech_synthesis_voice.cc":
        return once(source, "    mojom::blink::SpeechSynthesisVoicePtr mojom_voice)\n    : mojom_voice_(std::move(mojom_voice)) {}", """    mojom::blink::SpeechSynthesisVoicePtr mojom_voice,
    String backend_name)
    : mojom_voice_(std::move(mojom_voice)),
      backend_name_(std::move(backend_name)) {}""")

    if path == SPEECH + "speech_synthesis_utterance.cc":
        source = include(source, '#include "third_party/blink/renderer/modules/speech/speech_synthesis_utterance.h"',
                         SPEECH + "account_speech_policy.h")
        source = include(source, '#include "' + SPEECH + 'account_speech_policy.h"',
                         PLATFORM + "account_fingerprint.h")
        source = include(source, '#include "' + PLATFORM + 'account_fingerprint.h"',
                         PLATFORM + "language.h")
        source = once(source, "  mojom_utterance_->voice = voice_ ? voice_->name() : String();",
                      "  mojom_utterance_->voice = voice_ ? voice_->BackendName() : String();")
        return once(source, "      mojom_utterance_->Clone();\n", """      mojom_utterance_->Clone();
  const bool managed_account = CurrentAccountFingerprint() != nullptr;
  const auto reject_account_voice = [this, synthesis, context]() {
    synthesis_ = synthesis;
    context->GetTaskRunner(TaskType::kMiscPlatformAPI)->PostTask(
        FROM_HERE, BindOnce(&SpeechSynthesisUtterance::OnEncounteredSpeakingError,
                            WrapPersistent(this)));
  };
  if (managed_account && voice_ && !voice_->localService()) {
    reject_account_voice();
    return;
  }
  if (managed_account && !voice_) {
    if (mojom_utterance_to_send->lang.empty()) {
      mojom_utterance_to_send->lang = DefaultLanguage();
    }
    SpeechSynthesisVoice* matching_voice = nullptr;
    for (const auto& candidate : synthesis->getVoices()) {
      if (!candidate->localService() ||
          !AccountSpeechLanguageMatches(candidate->lang(),
                                         mojom_utterance_to_send->lang)) {
        continue;
      }
      if (!matching_voice || candidate->localService()) {
        matching_voice = candidate;
      }
      if (candidate->localService() &&
          EqualIgnoringAsciiCase(candidate->lang(),
                                  mojom_utterance_to_send->lang)) {
        break;
      }
    }
    if (matching_voice) {
      mojom_utterance_to_send->voice = matching_voice->BackendName();
    } else {
      reject_account_voice();
      return;
    }
  }
""")
    if path == FONTS + "font_cache.cc":
        source = include(source, '#include "third_party/blink/renderer/platform/fonts/font_cache.h"',
                         PLATFORM + "account_fingerprint.h")
        source = once(source, '#include "' + PLATFORM + 'account_fingerprint.h"',
                      '#include "' + PLATFORM + 'account_fingerprint.h"\n#if BUILDFLAG(IS_MAC)\n#include "' + FONTS + 'mac/account_font_source_mac.h"\n#endif')
        source = once(source, "  return font_platform_data_cache_.GetOrCreateFontPlatformData(\n      this, font_description, creation_params, alternate_font_name);", """  const auto* platform_data = font_platform_data_cache_.GetOrCreateFontPlatformData(
      this, font_description, creation_params, alternate_font_name);
#if BUILDFLAG(IS_MAC)
  if (platform_data && CurrentAccountFingerprintIfConfigured() &&
      !AccountTrustedSystemFont(platform_data->CtFont(), false)) {
    return nullptr;
  }
#endif
  return platform_data;""")
        return once(source, "  return font_data_cache_.Get(platform_data, subpixel_ascent_descent);", """#if BUILDFLAG(IS_MAC)
  if (CurrentAccountFingerprintIfConfigured() &&
      !AccountTrustedSystemFont(platform_data->CtFont(), true)) {
    return nullptr;
  }
#endif
  return font_data_cache_.Get(platform_data, subpixel_ascent_descent);""")
    if path in ("third_party/blink/renderer/core/css/css_font_selector.cc",
                "third_party/blink/renderer/core/css/offscreen_font_selector.cc"):
        # The selectors no longer abort as a configuration guard: renderers are
        # configured before their first task, and FontCache applies the account
        # (or neutral) policy to every lookup. Kept in PATHS so the layer restores them.
        once(source, "  const auto& family_name = font_family.FamilyName();", "")
        return source
    if path == MEDIA + "media_devices.cc":
        source = include(source, '#include "third_party/blink/renderer/modules/mediastream/media_devices.h"',
                         MEDIA + "account_media_policy.h")
        source = include(source, '#include "' + MEDIA + 'account_media_policy.h"',
                         PLATFORM + "account_fingerprint.h")
        return once(source, "      String device_label = String::FromUtf8(device_info.label);", """      String device_label = String::FromUtf8(device_info.label);
      if (const auto* account = CurrentAccountFingerprint()) {
        device_label = AccountMediaDeviceLabel(
            *account, String::FromUtf8(device_info.device_id), device_type,
            device_label);
      }""")
    if path == MEDIA + "media_stream_track_impl.cc":
        source = include(source, '#include "third_party/blink/renderer/modules/mediastream/media_stream_track_impl.h"',
                         MEDIA + "account_media_policy.h")
        source = include(source, '#include "' + MEDIA + 'account_media_policy.h"',
                         PLATFORM + "account_fingerprint.h")
        return once(source, "String MediaStreamTrackImpl::label() const {\n  return component_->GetSourceName();\n}", """String MediaStreamTrackImpl::label() const {
  if (const auto* account = CurrentAccountFingerprint()) {
    MediaStreamTrackPlatform::Settings settings;
    component_->GetSettings(settings);
    if (!settings.device_id.empty()) {
      const auto type = component_->GetSourceType() == MediaStreamSource::kTypeAudio
                            ? mojom::blink::MediaDeviceType::kMediaAudioInput
                            : mojom::blink::MediaDeviceType::kMediaVideoInput;
      return AccountMediaDeviceLabel(*account, settings.device_id, type,
                                     component_->GetSourceName());
    }
  }
  return component_->GetSourceName();
}""")
    raise ValueError("Unknown rendering fingerprint source")
