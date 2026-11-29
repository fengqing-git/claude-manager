// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_RENDERER_MODULES_SPEECH_ACCOUNT_SPEECH_POLICY_H_
#define THIRD_PARTY_BLINK_RENDERER_MODULES_SPEECH_ACCOUNT_SPEECH_POLICY_H_

#include "third_party/blink/public/mojom/speech/speech_synthesis.mojom-blink.h"
#include "third_party/blink/renderer/modules/modules_export.h"
#include "third_party/blink/renderer/platform/wtf/text/wtf_string.h"
#include "third_party/blink/renderer/platform/wtf/vector.h"

namespace blink {

class AccountFingerprint;

struct AccountSpeechVoice {
  mojom::blink::SpeechSynthesisVoicePtr visible;
  String backend_name;
};

MODULES_EXPORT Vector<AccountSpeechVoice> AccountSpeechVoices(
    const AccountFingerprint& account,
    Vector<mojom::blink::SpeechSynthesisVoicePtr> voices,
    const String& preferred_language);

MODULES_EXPORT bool AccountSpeechLanguageMatches(const String& voice_language,
                                                const String& language);

}  // namespace blink

#endif  // THIRD_PARTY_BLINK_RENDERER_MODULES_SPEECH_ACCOUNT_SPEECH_POLICY_H_
