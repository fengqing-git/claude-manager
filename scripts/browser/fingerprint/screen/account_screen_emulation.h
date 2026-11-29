// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_RENDERER_CORE_FRAME_ACCOUNT_SCREEN_EMULATION_H_
#define THIRD_PARTY_BLINK_RENDERER_CORE_FRAME_ACCOUNT_SCREEN_EMULATION_H_

#include "third_party/blink/public/common/widget/device_emulation_params.h"
#include "third_party/blink/renderer/platform/account_screen_profile.h"
#include "ui/display/screen_infos.h"

namespace blink {

inline display::ScreenInfos AccountScreenInfos(
    const AccountFingerprint& account) {
  const auto profile = AccountScreen(account);
  display::ScreenInfo info;
  info.device_scale_factor = profile.device_scale_factor;
  info.text_scale_multiplier = 1.f;
  info.depth = 24;
  info.depth_per_component = 8;
  info.rect = gfx::Rect(profile.screen_size());
  info.available_rect = profile.available_rect();
  info.orientation_type =
      display::mojom::ScreenOrientation::kLandscapePrimary;
  info.orientation_angle = 0;
  info.is_primary = true;
  info.is_internal = false;
  info.is_extended = false;
  info.label = "Display";
  info.display_frequency = 60.f;
  info.display_id = 1;
  return display::ScreenInfos(info);
}

inline DeviceEmulationParams AccountScreenEmulation(
    const AccountFingerprint& account,
    const gfx::Size& actual_size,
    bool fullscreen) {
  const auto profile = AccountScreen(account);
  DeviceEmulationParams params;
  params.screen_type = mojom::EmulatedScreenType::kDesktop;
  params.screen_size = profile.screen_size();
  params.view_position = profile.view_rect(fullscreen).origin();
  params.view_size = profile.view_rect(fullscreen).size();
  params.device_scale_factor = profile.device_scale_factor;
  params.scale = profile.FitScale(actual_size, fullscreen);
  params.screen_orientation_type =
      display::mojom::ScreenOrientation::kLandscapePrimary;
  return params;
}

}  // namespace blink

#endif  // THIRD_PARTY_BLINK_RENDERER_CORE_FRAME_ACCOUNT_SCREEN_EMULATION_H_
