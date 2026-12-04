// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "chrome/common/cm_profile_crypto_entry.h"

#include <memory>
#include <limits>
#include <utility>

#include "base/command_line.h"
#include "base/functional/bind.h"
#include "base/files/file_util.h"
#include "base/json/json_writer.h"
#include "base/rand_util.h"
#include "base/strings/string_number_conversions.h"
#include "base/strings/string_util.h"
#include "base/version.h"
#include "chrome/common/cm_browser_config.h"
#include "chrome/common/cm_browser_mode.h"
#include "chrome/common/cm_profile_crypto_files.h"
#include "chrome/common/cm_profile_crypto_io.h"
#include "chrome/common/cm_profile_crypto_loader.h"
#include "chrome/common/cm_profile_crypto_marker.h"
#include "chrome/common/cm_profile_key_provider.h"
#include "components/os_crypt/async/browser/keychain_key_provider.h"
#include "services/preferences/tracked/device_id.h"

namespace cm_browser {
namespace {
// Newest Chromium major whose profile formats this core reads and converts.
constexpr uint32_t kNewestProfileMajor = 158;

scoped_refptr<os_crypt_async::Encryptor> Encryptor(const ProfileEncryption& spec) {
  ProfileKey key;
  key.bytes = spec.key.bytes;
  return LoadProfileEncryptor(base::BindOnce(
      [](int version, ProfileKey key, scoped_refptr<base::SingleThreadTaskRunner> runner) {
        ProfileProviders providers;
        if (version == 0) {
          providers.emplace_back(10u, std::make_unique<os_crypt_async::KeychainKeyProvider>(
              false, std::move(runner)));
        } else {
          providers.emplace_back(10u, AccountKeyProvider(std::move(key)));
        }
        return providers;
      }, spec.version, std::move(key)), base::Seconds(120));
}

std::optional<int> Fail(std::string_view code) {
  base::DictValue result;
  result.Set("v", 1);
  result.Set("event", "profile_error");
  result.Set("error", code);
  auto json = base::WriteJson(result);
  if (json) { WriteProfileControl(*json); }
  return 1;
}

bool Ready(int version) {
  constexpr std::string_view legacy = R"({"v":1,"event":"encryption_ready","profile_crypto":1,"profile_rekey":1,"encryption_version":0,"format":1})";
  constexpr std::string_view account = R"({"v":1,"event":"encryption_ready","profile_crypto":1,"profile_rekey":1,"encryption_version":1,"format":1})";
  return WriteProfileControl(version == 0 ? legacy : account);
}
}  // namespace

std::optional<int> RunProfilePreflight() {
  if (!IsManaged()) { return std::nullopt; }
  const auto& config = ProfileConfiguration();
  const auto root = base::CommandLine::ForCurrentProcess()->GetSwitchValuePath("user-data-dir");
  if (!profile_crypto::SafeRoot(root)) { return Fail("unsafe_profile"); }
  const auto version_path = root.AppendASCII("Last Version");
  if (base::PathExists(version_path)) {
    auto last = profile_crypto::Read(version_path, 8192);
    base::Version version(last ? std::string(base::TrimWhitespaceASCII(*last, base::TRIM_ALL)) : "");
    if (!version.IsValid() || version.components().front() > kNewestProfileMajor) {
      return Fail("profile_version_unsupported");
    }
  }
  const bool marked = profile_crypto::HasMarker(root);
  if (config.encryption.version == 0 && marked) { return Fail("account_key_required"); }
  if (config.encryption.version == 0 && !profile_crypto::LegacyProfile(root)) {
    return Fail("account_key_required");
  }
  if (!config.rekey && config.encryption.version == 0) {
    return Ready(0) ? std::nullopt : Fail("control_closed");
  }
  auto source = Encryptor(config.encryption);
  if (!source || !source->IsEncryptionAvailable() || !source->IsDecryptionAvailable()) {
    return Fail("encryption_unavailable");
  }
  std::string device;
  if (GetDeterministicMachineSpecificId(&device) != MachineIdStatus::SUCCESS || device.empty()) {
    return Fail("preference_identity_unavailable");
  }
  std::optional<profile_crypto::Marker> marker;
  if (marked) {
    marker = profile_crypto::ReadMarker(root, *source, config.account);
    if (!marker) { return Fail("profile_key_mismatch"); }
  } else if (config.encryption.version == 1 && !profile_crypto::EmptyProfile(root)) {
    return Fail("profile_marker_missing");
  }
  const std::string old_device = marker ? marker->device : device;
  if (!Ready(config.encryption.version)) { return Fail("control_closed"); }
  if (config.rekey) {
    ProfileEncryption target_spec;
    target_spec.version = 1;
    target_spec.key.bytes = config.rekey->key.bytes;
    auto target = Encryptor(target_spec);
    if (!target || !target->IsEncryptionAvailable()) { return Fail("encryption_unavailable"); }
    profile_crypto::Result result;
    if (!profile_crypto::RewriteFiles(root, old_device, device, *source, *target, result)) {
      return Fail(result.error);
    }
    if (result.values > std::numeric_limits<int>::max()) { return Fail("profile_limit"); }
    profile_crypto::Marker changed{config.rekey->account, config.rekey->nonce, device};
    if (!profile_crypto::WriteMarker(root, changed, *target)) { return Fail("marker_write_failed"); }
    auto verified = profile_crypto::ReadMarker(root, *target, changed.account);
    if (!verified || verified->nonce != changed.nonce) { return Fail("marker_verify_failed"); }
    base::DictValue reply;
    reply.Set("v", 1);
    reply.Set("event", "rekey_complete");
    reply.Set("profile_crypto", 1);
    reply.Set("format", 1);
    reply.Set("account", changed.account);
    reply.Set("nonce", changed.nonce);
    reply.Set("stores", static_cast<int>(result.stores.size()));
    reply.Set("values", static_cast<int>(result.values));
    if (!result.left_out.empty()) {
      base::ListValue kinds;
      for (const auto& kind : result.left_out) { kinds.Append(kind); }
      base::ListValue sites;
      for (const auto& site : result.left_out_sites) { sites.Append(site); }
      base::DictValue left_out;
      left_out.Set("kinds", std::move(kinds));
      left_out.Set("sites", std::move(sites));
      reply.Set("left_out", std::move(left_out));
    }
    auto json = base::WriteJson(reply);
    return json && WriteProfileControl(*json) ? 0 : 1;
  }
  if (old_device != device) {
    profile_crypto::Result result;
    if (!profile_crypto::RebindPreferences(root, old_device, device, *source, result)) {
      return Fail(result.error);
    }
  }
  if (!marker) {
    marker = profile_crypto::Marker{config.account,
        base::ToLowerASCII(base::HexEncode(base::RandBytesAsVector(16))), device};
  }
  if (marker->device != device || !marked) {
    marker->device = device;
    if (!profile_crypto::WriteMarker(root, *marker, *source)) { return Fail("marker_write_failed"); }
  }
  return std::nullopt;
}
}  // namespace cm_browser
