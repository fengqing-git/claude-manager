// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "chrome/common/cm_profile_crypto_dpapi_win.h"

#include <windows.h>
#include <wincrypt.h>

#include <optional>
#include <string>
#include <utility>

#include "base/base64.h"
#include "base/compiler_specific.h"
#include "base/containers/span.h"
#include "base/json/json_reader.h"
#include "chrome/common/cm_profile_crypto_io.h"
#include "components/os_crypt/async/common/algorithm.mojom.h"
#include "crypto/secure_util.h"

namespace cm_browser {
namespace {
class ExistingDpapiProvider final : public os_crypt_async::KeyProvider {
 public:
  explicit ExistingDpapiProvider(base::FilePath root) : root_(std::move(root)) {}
  void GetKey(KeyCallback callback) override {
    auto key = ReadKey();
    if (!key) {
      std::move(callback).Run("v10", base::unexpected(
          os_crypt_async::KeyProvider::KeyError::kPermanentlyUnavailable));
      return;
    }
    std::move(callback).Run("v10", std::move(*key));
  }
  bool UseForEncryption() override { return true; }

 private:
  std::optional<os_crypt_async::Encryptor::Key> ReadKey() {
    auto text = profile_crypto::Read(root_.AppendASCII("Local State"),
                                     profile_crypto::kMaxFile);
    auto state = text ? base::JSONReader::ReadDict(*text, base::JSON_PARSE_RFC)
                      : std::nullopt;
    if (text) { crypto::SecureZeroBuffer(base::as_writable_byte_span(*text)); }
    const auto* encoded = state ? state->FindStringByDottedPath("os_crypt.encrypted_key") : nullptr;
    std::string wrapped;
    if (!encoded || !base::Base64Decode(*encoded, &wrapped) ||
        !wrapped.starts_with("DPAPI") || wrapped.size() <= 5 ||
        wrapped.size() > 16384) { return std::nullopt; }
    DATA_BLOB input{static_cast<DWORD>(wrapped.size() - 5),
                    reinterpret_cast<BYTE*>(base::span(wrapped).subspan(5u).data())};
    DATA_BLOB output{};
    const bool decrypted = CryptUnprotectData(&input, nullptr, nullptr, nullptr,
        nullptr, CRYPTPROTECT_UI_FORBIDDEN, &output);
    crypto::SecureZeroBuffer(base::as_writable_byte_span(wrapped));
    std::optional<os_crypt_async::Encryptor::Key> result;
    if (decrypted && output.cbData == 32) {
      // SAFETY: CryptUnprotectData returned cbData bytes at pbData.
      result.emplace(UNSAFE_BUFFERS(base::span(output.pbData, output.cbData)),
                     os_crypt_async::mojom::Algorithm::kAES256GCM);
    }
    if (output.pbData) {
      SecureZeroMemory(output.pbData, output.cbData);
      LocalFree(output.pbData);
    }
    return result;
  }
  const base::FilePath root_;
};
}  // namespace

std::unique_ptr<os_crypt_async::KeyProvider> ExistingDpapiProfileKey(
    const base::FilePath& root) {
  return std::make_unique<ExistingDpapiProvider>(root);
}
}  // namespace cm_browser
