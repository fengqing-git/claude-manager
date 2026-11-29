// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_RENDERER_MODULES_MEDIASTREAM_ACCOUNT_MEDIA_POLICY_H_
#define THIRD_PARTY_BLINK_RENDERER_MODULES_MEDIASTREAM_ACCOUNT_MEDIA_POLICY_H_

#include "third_party/blink/public/mojom/mediastream/media_devices.mojom-blink.h"
#include "third_party/blink/renderer/modules/modules_export.h"
#include "third_party/blink/renderer/platform/wtf/text/wtf_string.h"

namespace blink {

class AccountFingerprint;

MODULES_EXPORT String AccountMediaDeviceLabel(
    const AccountFingerprint& account,
    const String& device_id,
    mojom::blink::MediaDeviceType type,
    const String& original_label);

}  // namespace blink

#endif  // THIRD_PARTY_BLINK_RENDERER_MODULES_MEDIASTREAM_ACCOUNT_MEDIA_POLICY_H_
