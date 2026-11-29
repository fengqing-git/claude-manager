// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "chrome/common/cm_profile_crypto_marker.h"

#include <sys/stat.h>

#include <algorithm>

#include "base/base64.h"
#include "base/files/file_util.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/strings/string_util.h"
#include "chrome/common/cm_profile_crypto_io.h"
#include "crypto/secure_util.h"

namespace cm_browser::profile_crypto {
namespace {
bool Hex(std::string_view text) {
  return text.size() == 32 && std::ranges::all_of(text, [](char c) {
    return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f');
  });
}

bool StartupHistogram(const base::FilePath& root, const base::FilePath& path) {
  constexpr std::string_view prefix = "BrowserMetrics-";
  const auto name = path.BaseName().value();
  if (path.DirName() != root.AppendASCII("BrowserMetrics") ||
      !name.starts_with(prefix) || !name.ends_with(".pma")) { return false; }
  const auto id = std::string_view(name).substr(prefix.size(), name.size() - prefix.size() - 4);
  const auto split = id.find('-');
  const auto upper_hex = [](std::string_view value, size_t limit) {
    return !value.empty() && value.size() <= limit &&
        std::ranges::all_of(value, [](char c) {
          return (c >= '0' && c <= '9') || (c >= 'A' && c <= 'F');
        });
  };
  if (split == std::string_view::npos || !upper_hex(id.substr(0, split), 16) ||
      !upper_hex(id.substr(split + 1), 8) || !SafeFile(path)) { return false; }
  struct stat info;
  return !lstat(path.value().c_str(), &info) && info.st_size == 4 * 1024 * 1024;
}
}  // namespace

bool HasMarker(const base::FilePath& root) {
  auto path = root.AppendASCII("CM Profile Key");
  return base::PathExists(path) || base::IsLink(path);
}
bool EmptyProfile(const base::FilePath& root) {
  auto files = Files(root);
  return files && std::ranges::all_of(*files, [&root](const auto& path) {
    return path == root.AppendASCII("cm-diagnostic-stderr.log") || StartupHistogram(root, path);
  });
}

std::optional<Marker> ReadMarker(const base::FilePath& root,
                                const os_crypt_async::Encryptor& encryptor,
                                std::string_view expected_account) {
  auto text = Read(root.AppendASCII("CM Profile Key"), 8192);
  auto data = text ? base::JSONReader::ReadDict(*text, base::JSON_PARSE_RFC) : std::nullopt;
  const auto* proof = data ? data->FindString("proof") : nullptr;
  if (!data || data->size() != 4 || data->FindInt("format") != 1 ||
      data->FindInt("chromium_major") != 156 || !data->FindString("tag") ||
      *data->FindString("tag") != "cm1" || !proof) { return std::nullopt; }
  std::string encrypted;
  if (!base::Base64Decode(*proof, &encrypted) || !encrypted.starts_with("cm1")) { return std::nullopt; }
  auto plain = encryptor.DecryptData(base::as_byte_span(encrypted));
  auto fields = plain ? base::JSONReader::ReadDict(*plain, base::JSON_PARSE_RFC) : std::nullopt;
  if (plain) { crypto::SecureZeroBuffer(base::as_writable_byte_span(*plain)); }
  if (!fields || fields->size() != 5 || fields->FindInt("format") != 1 ||
      fields->FindInt("chromium_major") != 156) { return std::nullopt; }
  auto* account = fields->FindString("account");
  auto* nonce = fields->FindString("nonce");
  auto* device = fields->FindString("device");
  if (!account || !Hex(*account) || *account != expected_account || !nonce || !Hex(*nonce) ||
      !device || device->empty() || device->size() > 256) { return std::nullopt; }
  return Marker{*account, *nonce, *device};
}

bool WriteMarker(const base::FilePath& root, const Marker& marker,
                 const os_crypt_async::Encryptor& encryptor) {
  if (!Hex(marker.account) || !Hex(marker.nonce) || marker.device.empty() ||
      marker.device.size() > 256) { return false; }
  base::DictValue data;
  data.Set("format", 1);
  data.Set("chromium_major", 156);
  data.Set("account", marker.account);
  data.Set("nonce", marker.nonce);
  data.Set("device", marker.device);
  auto plain = base::WriteJson(data);
  std::string encrypted;
  bool valid = plain && encryptor.EncryptString(*plain, &encrypted) && encrypted.starts_with("cm1");
  if (plain) { crypto::SecureZeroBuffer(base::as_writable_byte_span(*plain)); }
  if (!valid) { return false; }
  base::DictValue wrapper;
  wrapper.Set("format", 1);
  wrapper.Set("chromium_major", 156);
  wrapper.Set("tag", "cm1");
  wrapper.Set("proof", base::Base64EncodeEarlyStartup(base::as_byte_span(encrypted)));
  auto json = base::WriteJson(wrapper);
  return json && Replace(root.AppendASCII("CM Profile Key"), *json);
}
}  // namespace cm_browser::profile_crypto
