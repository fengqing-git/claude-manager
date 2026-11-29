// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/renderer/platform/account_screen_profile.h"

#include <array>
#include <cmath>
#include <set>
#include <tuple>

#include "testing/gtest/include/gtest/gtest.h"

namespace blink {
namespace {

AccountFingerprint Fingerprint(uint8_t value) {
  std::array<uint8_t, 32> seed;
  seed.fill(value);
  return AccountFingerprint(seed);
}

TEST(AccountScreenProfileTest, ProfileSurvivesRecreationAndHasDesktopBounds) {
  std::set<std::tuple<int, int, int>> profiles;
  for (int index = 0; index < 128; ++index) {
    const auto first = AccountScreen(Fingerprint(index));
    const auto reopened = AccountScreen(Fingerprint(index));
    EXPECT_EQ(first, reopened);
    EXPECT_GE(first.width, 1280);
    EXPECT_LE(first.width, 2560);
    EXPECT_GE(first.height, 800);
    EXPECT_LE(first.height, 1440);
    EXPECT_GT(first.width, first.height);
    EXPECT_TRUE(first.device_scale_factor == 1.f ||
                first.device_scale_factor == 2.f);
    profiles.emplace(first.width, first.height,
                     static_cast<int>(first.device_scale_factor));
  }
  EXPECT_EQ(profiles.size(), 6u);
}

TEST(AccountScreenProfileTest, NormalViewAndWindowFitInsideVirtualWorkArea) {
  for (int index = 0; index < 32; ++index) {
    const auto profile = AccountScreen(Fingerprint(index));
    const gfx::Rect screen(profile.screen_size());
    const auto work = profile.available_rect();
    const auto window = profile.window_rect(false);
    const auto view = profile.view_rect(false);
    EXPECT_TRUE(screen.Contains(work));
    EXPECT_TRUE(work.Contains(window));
    EXPECT_TRUE(window.Contains(view));
    EXPECT_EQ(window.origin(), gfx::Point());
    EXPECT_EQ(view.x(), 0);
    EXPECT_EQ(view.y() - window.y(), 96);
    EXPECT_EQ(screen.bottom() - work.bottom(), 24);
    EXPECT_EQ(view.width(), screen.width());
    EXPECT_EQ(view.bottom(), window.bottom());
  }
}

TEST(AccountScreenProfileTest, FullscreenViewUsesEntireVirtualScreen) {
  for (int index = 0; index < 32; ++index) {
    const auto profile = AccountScreen(Fingerprint(index));
    const gfx::Rect screen(profile.screen_size());
    EXPECT_EQ(profile.window_rect(true), screen);
    EXPECT_EQ(profile.view_rect(true), screen);
    EXPECT_EQ(profile.available_rect(), profile.window_rect(false));
  }
}

TEST(AccountScreenProfileTest, FitPreservesAspectRatioAndStaysInsideNativeView) {
  constexpr std::array<gfx::Size, 5> windows{{
      {640, 480}, {1280, 800}, {2560, 1440}, {320, 900}, {3840, 2160}}};
  for (int index = 0; index < 16; ++index) {
    const auto profile = AccountScreen(Fingerprint(index));
    for (bool fullscreen : {false, true}) {
      const auto viewport = profile.view_rect(fullscreen).size();
      for (const auto& actual : windows) {
        const float scale = profile.FitScale(actual, fullscreen);
        ASSERT_GT(scale, 0.f);
        ASSERT_TRUE(std::isfinite(scale));
        EXPECT_LE(viewport.width() * scale, actual.width() + 0.001f);
        EXPECT_LE(viewport.height() * scale, actual.height() + 0.001f);
        EXPECT_TRUE(std::abs(viewport.width() * scale - actual.width()) < .001f ||
                    std::abs(viewport.height() * scale - actual.height()) < .001f);
        const float x = viewport.width() * .73f;
        const float y = viewport.height() * .29f;
        EXPECT_NEAR(x * scale / scale, x, .001f);
        EXPECT_NEAR(y * scale / scale, y, .001f);
      }
    }
  }
}

TEST(AccountScreenProfileTest, MinimizedViewNeverProducesInvalidTransform) {
  const auto profile = AccountScreen(Fingerprint(11));
  for (bool fullscreen : {false, true}) {
    EXPECT_FLOAT_EQ(profile.FitScale({0, 0}, fullscreen), 1.f);
    EXPECT_FLOAT_EQ(profile.FitScale({0, 1200}, fullscreen), 1.f);
    EXPECT_FLOAT_EQ(profile.FitScale({1200, 0}, fullscreen), 1.f);
  }
}

TEST(AccountScreenProfileTest, NativeResizeDoesNotChangeIdentityOrViewport) {
  const auto account = Fingerprint(12);
  const auto initial = AccountScreen(account);
  const auto viewport = initial.view_rect(false);
  const auto first_fit = initial.FitScale({900, 600}, false);
  const auto second_fit = initial.FitScale({1300, 900}, false);
  EXPECT_NE(first_fit, second_fit);
  EXPECT_EQ(AccountScreen(account), initial);
  EXPECT_EQ(AccountScreen(account).view_rect(false), viewport);
  EXPECT_EQ(AccountScreen(account).device_scale_factor,
            initial.device_scale_factor);
}

}  // namespace
}  // namespace blink
