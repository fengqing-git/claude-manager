// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "chrome/common/cm_profile_crypto_prefs.h"

#include <vector>

#include "base/base64.h"
#include "base/strings/string_util.h"
#include "base/strings/string_split.h"
#include "services/preferences/tracked/pref_hash_calculator.h"

namespace cm_browser::profile_crypto {
namespace {
struct HashEntry {
  std::string path;
  std::string pref;
  std::string value;
  bool encrypted;
};

bool KnownEncryptedPreference(std::string_view path) {
  if (path == "sync.encryption_bootstrap_token" ||
      path.starts_with("sync.encryption_bootstrap_token_per_account.") ||
      path == "enterprise.encrypted_cache_primary_key" ||
      path == "app_shims_cdhash_hmac_key" ||
      path == "cbcm.service_account_refresh_token") { return true; }
  if (path.starts_with("profile.password_hash_data_list.") ||
      path.starts_with("local.password_hash_data_list.")) {
    return path.ends_with(".username") || path.ends_with(".hash") ||
           path.ends_with(".salt_length") || path.ends_with(".is_gaia");
  }
  return false;
}

bool Entries(const base::DictValue& hashes, const std::string& prefix,
             std::vector<HashEntry>& entries, size_t depth = 0) {
  if (depth > 64 || entries.size() > 100000) { return false; }
  for (const auto [key, value] : hashes) {
    auto path = prefix.empty() ? key : prefix + "." + key;
    if (value.is_dict()) {
      if (!Entries(value.GetDict(), path, entries, depth + 1)) { return false; }
    } else if (value.is_string()) {
      const std::string suffix = "_encrypted_hash";
      std::string pref = path;
      auto at = pref.find(suffix);
      bool encrypted = at != std::string::npos;
      if (encrypted) {
        if (pref.find(suffix, at + suffix.size()) != std::string::npos) { return false; }
        pref.erase(at, suffix.size());
      }
      entries.push_back({std::move(path), std::move(pref), value.GetString(), encrypted});
    } else { return false; }
  }
  return true;
}

base::DictValue EncryptedHashes(const base::DictValue& hashes) {
  base::DictValue filtered;
  for (const auto [key, value] : hashes) {
    if (key.ends_with("_encrypted_hash")) { filtered.Set(key, value.Clone()); }
    else if (value.is_dict()) {
      auto child = EncryptedHashes(value.GetDict());
      if (!child.empty()) { filtered.Set(key, std::move(child)); }
    }
  }
  return filtered;
}

bool EncryptedValue(base::Value& value, const std::string& path,
                    const os_crypt_async::Encryptor& source,
                    const os_crypt_async::Encryptor& target, Result& result,
                    size_t depth = 0) {
  if (depth > 64) { return result.Fail("preferences_depth"); }
  if (value.is_dict()) {
    for (auto [key, child] : value.GetDict()) {
      if (path.empty() && key == "protection") { continue; }
      if (!EncryptedValue(child, path.empty() ? key : path + "." + key,
                          source, target, result, depth + 1)) { return false; }
    }
  } else if (value.is_list()) {
    for (auto& child : value.GetList()) {
      if (!EncryptedValue(child, path, source, target, result, depth + 1)) { return false; }
    }
  } else if (value.is_string() && !value.GetString().empty()) {
    const auto& text = value.GetString();
    std::string decoded;
    const bool base64 = base::Base64Decode(text, &decoded);
    if (KnownEncryptedPreference(path)) {
      if (!base64 || !Ciphertext(decoded)) { return result.Fail("unsupported_preferences_encryption"); }
      auto encrypted = Reencrypt(decoded, source, target);
      if (!encrypted) { return result.Fail("preferences_decrypt_failed"); }
      value = base::Value(base::Base64EncodeEarlyStartup(base::as_byte_span(*encrypted)));
      result.Count("preferences");
    } else if (base64 && decoded.size() >= 31 && Ciphertext(decoded)) {
      return result.Fail("unsupported_encrypted_preference");
    }
  }
  return true;
}
}  // namespace

bool HasAccountPreferenceData(const base::Value& value, const std::string& path) {
  if (value.is_string()) {
    if (!KnownEncryptedPreference(path) &&
        !(path.starts_with("protection.") && path.find("encrypted_hash") != std::string::npos)) {
      return false;
    }
    std::string decoded;
    return base::Base64Decode(value.GetString(), &decoded) && decoded.starts_with("cm1");
  }
  if (value.is_dict()) {
    for (const auto [key, child] : value.GetDict()) {
      if (HasAccountPreferenceData(child, path.empty() ? key : path + "." + key)) { return true; }
    }
  } else if (value.is_list()) {
    for (const auto& child : value.GetList()) {
      if (HasAccountPreferenceData(child, path)) { return true; }
    }
  }
  return false;
}

bool RewritePreferences(base::DictValue& preferences,
                        const std::string& old_device,
                        const std::string& new_device,
                        const os_crypt_async::Encryptor& source,
                        const os_crypt_async::Encryptor& target,
                        Result& result) {
  // Unbranded Chromium has an empty PrefHash seed. A branded build is refused by the recipe.
  PrefHashCalculator old_hash("", old_device), new_hash("", new_device);
  const bool rebinding = &source == &target;
  std::vector<HashEntry> hashes;
  auto* macs = preferences.FindDictByDottedPath("protection.macs");
  if (macs) {
    if (!Entries(*macs, "", hashes)) { return result.Fail("preferences_hash_shape"); }
    const auto* super = preferences.FindStringByDottedPath("protection.super_mac");
    if (super && !super->empty() && old_hash.ValidateHmac("", macs, *super) != PrefHashCalculator::VALID_HMAC &&
        (!rebinding || new_hash.ValidateHmac("", macs, *super) != PrefHashCalculator::VALID_HMAC)) {
      return result.Fail("preferences_super_hash");
    }
    const auto* super_encrypted = preferences.FindStringByDottedPath("protection.super_encrypted_hash");
    if (super_encrypted && !super_encrypted->empty()) {
      auto filtered = EncryptedHashes(*macs);
      base::Value value(std::move(filtered));
      if (old_hash.ValidateEncryptedHash("", &value, *super_encrypted, &source) != PrefHashCalculator::VALID_ENCRYPTED) {
        return result.Fail("preferences_super_hash");
      }
    }
    for (const auto& entry : hashes) {
      const auto* value = preferences.FindByDottedPath(entry.pref);
      if (entry.encrypted) {
        if (old_hash.ValidateEncryptedHash(entry.pref, value, entry.value, &source) != PrefHashCalculator::VALID_ENCRYPTED) {
          return result.Fail("preferences_hash_mismatch");
        }
      } else if (old_hash.ValidateHmac(entry.pref, value, entry.value) != PrefHashCalculator::VALID_HMAC &&
                 (!rebinding || new_hash.ValidateHmac(entry.pref, value, entry.value) != PrefHashCalculator::VALID_HMAC)) {
        return result.Fail("preferences_hash_mismatch");
      }
    }
  }
  base::Value root(std::move(preferences));
  if (!EncryptedValue(root, "", source, target, result)) { return false; }
  preferences = std::move(root).TakeDict();
  macs = preferences.FindDictByDottedPath("protection.macs");
  if (!macs) { return true; }
  for (const auto& entry : hashes) {
    const auto* value = preferences.FindByDottedPath(entry.pref);
    if (entry.encrypted) {
      auto hash = new_hash.CalculateEncryptedHash(entry.pref, value, &target);
      if (!hash) { return result.Fail("preferences_hash_failed"); }
      macs->SetByDottedPath(entry.path, std::move(*hash));
    } else {
      macs->SetByDottedPath(entry.path, new_hash.CalculateHmac(entry.pref, value));
    }
  }
  auto super = new_hash.CalculateHmac("", macs);
  auto filtered = EncryptedHashes(*macs);
  auto super_encrypted = new_hash.CalculateEncryptedHash("", &filtered, &target);
  if (!super_encrypted) { return result.Fail("preferences_hash_failed"); }
  preferences.SetByDottedPath("protection.super_mac", std::move(super));
  preferences.SetByDottedPath("protection.super_encrypted_hash", std::move(*super_encrypted));
  result.Count("preference_authenticators");
  return true;
}
}  // namespace cm_browser::profile_crypto
