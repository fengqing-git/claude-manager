// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "chrome/common/cm_browser_geolocation.h"

#include <algorithm>
#include <cmath>
#include <utility>

#include "base/time/time.h"

namespace cm_browser {
namespace {

bool ValidPosition(const std::optional<std::array<double, 3>>& position) {
  return position && std::ranges::all_of(*position, [](double value) {
           return std::isfinite(value);
         }) &&
         (*position)[0] >= -90 && (*position)[0] <= 90 &&
         (*position)[1] >= -180 && (*position)[1] <= 180 && (*position)[2] > 0;
}

class AccountGeolocationProvider final : public device::LocationProvider {
 public:
  explicit AccountGeolocationProvider(
      std::optional<std::array<double, 3>> position)
      : position_(ValidPosition(position) ? std::move(position) : std::nullopt) {}

  void FillDiagnostics(device::mojom::GeolocationDiagnostics& diagnostics) override {
    using State = device::mojom::GeolocationDiagnostics::ProviderState;
    diagnostics.provider_state = !running_ ? State::kStopped
        : high_accuracy_ ? State::kHighAccuracy : State::kLowAccuracy;
  }

  void SetUpdateCallback(const LocationProviderUpdateCallback& callback) override {
    callback_ = callback;
  }

  void StartProvider(bool high_accuracy) override {
    running_ = true;
    high_accuracy_ = high_accuracy;
    Publish();
  }

  void StopProvider() override {
    running_ = false;
    result_.reset();
  }

  const device::mojom::GeopositionResult* GetPosition() override {
    return result_.get();
  }

  void OnPermissionGranted() override {
    permission_granted_ = true;
    Publish();
  }

 private:
  void Publish() {
    if (!running_ || !permission_granted_ || callback_.is_null()) {
      return;
    }
    if (position_) {
      auto position = device::mojom::Geoposition::New();
      position->latitude = (*position_)[0];
      position->longitude = (*position_)[1];
      position->accuracy = (*position_)[2];
      position->is_precise = false;
      position->timestamp = base::Time::Now();
      result_ = device::mojom::GeopositionResult::NewPosition(std::move(position));
    } else {
      result_ = device::mojom::GeopositionResult::NewError(
          device::mojom::GeopositionError::New(
              device::mojom::GeopositionErrorCode::kPositionUnavailable, "", ""));
    }
    callback_.Run(this, result_.Clone());
  }

  const std::optional<std::array<double, 3>> position_;
  bool running_ = false;
  bool high_accuracy_ = false;
  bool permission_granted_ = false;
  device::mojom::GeopositionResultPtr result_;
  LocationProviderUpdateCallback callback_;
};

}  // namespace

std::unique_ptr<device::LocationProvider> CreateAccountGeolocationProvider(
    std::optional<std::array<double, 3>> position) {
  // Returning a provider even without coordinates prevents platform fallback.
  return std::make_unique<AccountGeolocationProvider>(std::move(position));
}

}  // namespace cm_browser
