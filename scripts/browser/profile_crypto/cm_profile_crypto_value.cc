// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "chrome/common/cm_profile_crypto_value.h"

#include <algorithm>

#include "base/containers/span.h"
#include "base/strings/string_util.h"
#include "chrome/common/cm_profile_crypto_io.h"
#include "crypto/secure_util.h"

namespace cm_browser::profile_crypto {
bool Result::Fail(std::string_view code) {
  error = std::string(code);
  ok = false;
  return false;
}
void Result::Count(std::string_view store) {
  ++stores[std::string(store)];
  ++values;
}

void Result::LeaveOut(std::string_view kind, std::string_view site) {
  left_out.insert(std::string(kind));
  for (std::string_view scheme : {"https://", "http://"}) {
    if (site.starts_with(scheme)) { site.remove_prefix(scheme.size()); }
  }
  while (site.starts_with(".")) { site.remove_prefix(1); }
  const bool host = !site.empty() && site.size() <= 253 &&
      std::ranges::all_of(site, [](char c) {
        return base::IsAsciiAlpha(c) || base::IsAsciiDigit(c) || c == '.' || c == '-';
      });
  if (host && left_out_sites.size() < kMaxLeftOutSites) {
    left_out_sites.insert(base::ToLowerASCII(site));
  }
}

bool Ciphertext(std::string_view value) {
  return value.starts_with("v10") || value.starts_with("v11") ||
         value.starts_with("v20") || value.starts_with("cm1");
}

std::optional<std::string> Reencrypt(
    std::string_view value, const os_crypt_async::Encryptor& source,
    const os_crypt_async::Encryptor& target) {
  if (value.size() > kMaxValue || !Ciphertext(value)) { return std::nullopt; }
  auto plaintext = source.DecryptData(base::as_byte_span(value));
  if (!plaintext) { return std::nullopt; }
  std::string encrypted;
  bool valid = target.EncryptString(*plaintext, &encrypted) &&
               encrypted.starts_with("cm1");
  auto verified = valid ? target.DecryptData(base::as_byte_span(encrypted)) : std::nullopt;
  valid = verified && crypto::SecureMemEqual(base::as_byte_span(*plaintext), base::as_byte_span(*verified));
  crypto::SecureZeroBuffer(base::as_writable_byte_span(*plaintext));
  if (verified) { crypto::SecureZeroBuffer(base::as_writable_byte_span(*verified)); }
  return valid ? std::make_optional(std::move(encrypted)) : std::nullopt;
}
}  // namespace cm_browser::profile_crypto
