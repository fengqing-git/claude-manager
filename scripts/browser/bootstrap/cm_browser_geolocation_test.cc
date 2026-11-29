// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "chrome/common/cm_browser_geolocation.h"

#include <limits>
#include <utility>

#include "base/functional/bind.h"
#include "base/functional/callback_helpers.h"
#include "base/test/task_environment.h"
#include "services/device/geolocation/location_provider_manager.h"
#include "services/network/public/cpp/shared_url_loader_factory.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace cm_browser {
namespace {

using Result = device::mojom::GeopositionResultPtr;

class AccountProviderManager : public device::LocationProviderManager {
 public:
  explicit AccountProviderManager(std::optional<std::array<double, 3>> position)
      : LocationProviderManager(
            base::BindRepeating(&CreateAccountGeolocationProvider, position),
            nullptr, nullptr, "", nullptr, base::DoNothing(), {}, {}) {}

  int system_creations = 0;
  int network_creations = 0;

 protected:
  std::unique_ptr<device::LocationProvider> NewSystemLocationProvider() override {
    ++system_creations;
    return nullptr;
  }

  std::unique_ptr<device::LocationProvider> NewNetworkLocationProvider(
      scoped_refptr<network::SharedURLLoaderFactory>, const std::string&) override {
    ++network_creations;
    return nullptr;
  }
};

TEST(CmBrowserGeolocation, PublishesOnlyAfterPermissionAndStopsCleanly) {
  auto provider = CreateAccountGeolocationProvider(std::array{25.03, 121.56, 100000.0});
  ASSERT_TRUE(provider);
  Result result;
  int updates = 0;
  provider->SetUpdateCallback(base::BindRepeating(
      [](Result* latest, int* count, const device::LocationProvider*, Result value) {
        *latest = std::move(value);
        ++*count;
      }, &result, &updates));
  provider->StartProvider(false);
  EXPECT_EQ(updates, 0);
  EXPECT_EQ(provider->GetPosition(), nullptr);
  provider->OnPermissionGranted();
  ASSERT_TRUE(result && result->is_position());
  EXPECT_DOUBLE_EQ(result->get_position()->latitude, 25.03);
  EXPECT_DOUBLE_EQ(result->get_position()->accuracy, 100000.0);
  EXPECT_FALSE(result->get_position()->is_precise);
  provider->StopProvider();
  EXPECT_EQ(provider->GetPosition(), nullptr);
  provider->OnPermissionGranted();
  EXPECT_EQ(updates, 1);
  provider->StartProvider(true);
  EXPECT_EQ(updates, 2);
  EXPECT_DOUBLE_EQ(result->get_position()->longitude, 121.56);
  EXPECT_DOUBLE_EQ(result->get_position()->accuracy, 100000.0);
}

TEST(CmBrowserGeolocation, UnknownAndInvalidPositionsRemainUnavailable) {
  for (const auto& position : {
           std::optional<std::array<double, 3>>(),
           std::optional(std::array{91.0, 0.0, 100000.0}),
           std::optional(std::array{0.0, 0.0, -1.0}),
           std::optional(std::array{0.0, std::numeric_limits<double>::infinity(), 1.0})}) {
    auto provider = CreateAccountGeolocationProvider(position);
    ASSERT_TRUE(provider);
    Result result;
    provider->SetUpdateCallback(base::BindRepeating(
        [](Result* latest, const device::LocationProvider*, Result value) {
          *latest = std::move(value);
        }, &result));
    provider->OnPermissionGranted();
    provider->StartProvider(true);
    ASSERT_TRUE(result && result->is_error());
    EXPECT_EQ(result->get_error()->error_code,
              device::mojom::GeopositionErrorCode::kPositionUnavailable);
  }
}

TEST(CmBrowserGeolocation, ErrorAndResubscriptionNeverCreateOtherProviders) {
  base::test::TaskEnvironment environment;
  for (const auto& position : {std::optional<std::array<double, 3>>(),
                               std::optional(std::array{25.03, 121.56, 100000.0})}) {
    AccountProviderManager manager(position);
    Result result;
    manager.SetUpdateCallback(base::BindRepeating(
        [](Result* latest, const device::LocationProvider*, Result value) {
          *latest = std::move(value);
        }, &result));
    manager.OnPermissionGranted();
    for (bool high_accuracy : {false, true, false}) {
      manager.StartProvider(high_accuracy);
      ASSERT_TRUE(result);
      EXPECT_EQ(result->is_position(), position.has_value());
      device::mojom::GeolocationDiagnostics diagnostics;
      manager.FillDiagnostics(diagnostics);
      EXPECT_EQ(diagnostics.location_provider_manager_mode,
                device::mojom::LocationProviderManagerMode::kCustomOnly);
      EXPECT_EQ(manager.system_creations, 0);
      EXPECT_EQ(manager.network_creations, 0);
      manager.StopProvider();
    }
  }
}

TEST(CmBrowserGeolocation, LatePermissionReleasesAnAlreadyStartedProvider) {
  base::test::TaskEnvironment environment;
  for (const auto& position : {std::optional<std::array<double, 3>>(),
                               std::optional(std::array{25.03, 121.56, 100000.0})}) {
    AccountProviderManager manager(position);
    Result result;
    manager.SetUpdateCallback(base::BindRepeating(
        [](Result* latest, const device::LocationProvider*, Result value) {
          *latest = std::move(value);
        }, &result));
    manager.StartProvider(false);
    EXPECT_FALSE(result);
    EXPECT_FALSE(manager.HasPermissionBeenGrantedForTest());
    manager.OnPermissionGranted();
    ASSERT_TRUE(result);
    EXPECT_EQ(result->is_position(), position.has_value());
    EXPECT_EQ(manager.system_creations, 0);
    EXPECT_EQ(manager.network_creations, 0);
    manager.StopProvider();
  }
}

}  // namespace
}  // namespace cm_browser
