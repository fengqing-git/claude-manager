// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_RENDERER_PLATFORM_ACCOUNT_SCREEN_PROFILE_H_
#define THIRD_PARTY_BLINK_RENDERER_PLATFORM_ACCOUNT_SCREEN_PROFILE_H_

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>

#include "third_party/blink/renderer/platform/account_fingerprint.h"
#include "ui/gfx/geometry/rect.h"
#include "ui/gfx/geometry/size.h"

namespace blink {

inline constexpr uint32_t kAccountScreenDomain = 0x53435231;

struct AccountScreenProfile {
  int width;
  int height;
  float device_scale_factor;

  gfx::Size screen_size() const { return {width, height}; }
  gfx::Rect available_rect() const { return {0, 0, width, height - 24}; }
  gfx::Rect window_rect(bool fullscreen) const {
    return fullscreen ? gfx::Rect(screen_size()) : available_rect();
  }
  gfx::Rect view_rect(bool fullscreen) const {
    return fullscreen ? gfx::Rect(screen_size())
                      : gfx::Rect(0, 96, width, height - 24 - 96);
  }
  float FitScale(const gfx::Size& actual_size, bool fullscreen) const {
    if (actual_size.IsEmpty()) {
      return 1.f;
    }
    const gfx::Size virtual_size = view_rect(fullscreen).size();
    const float fit = std::min(
        static_cast<float>(actual_size.width()) / virtual_size.width(),
        static_cast<float>(actual_size.height()) / virtual_size.height());
    return std::isfinite(fit) && fit > 0.f ? fit : 1.f;
  }

  friend bool operator==(const AccountScreenProfile&,
                         const AccountScreenProfile&) = default;
};

inline AccountScreenProfile AccountScreen(const AccountFingerprint& account) {
  constexpr std::array<AccountScreenProfile, 6> profiles{{
      {1280, 800, 2.f}, {1440, 900, 2.f}, {1680, 1050, 2.f},
      {1920, 1080, 1.f}, {1920, 1200, 2.f}, {2560, 1440, 1.f}}};
  return profiles[account.ProfileWord(kAccountScreenDomain, 0) % profiles.size()];
}

}  // namespace blink

#endif  // THIRD_PARTY_BLINK_RENDERER_PLATFORM_ACCOUNT_SCREEN_PROFILE_H_
