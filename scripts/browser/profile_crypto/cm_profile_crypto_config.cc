// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "chrome/common/cm_profile_crypto_config.h"

#include <algorithm>
#include <utility>

#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/memory/raw_ptr.h"
#include "base/strings/string_number_conversions.h"
#include "base/values.h"
#include "chrome/common/cm_browser_config.h"
#include "crypto/secure_util.h"

namespace cm_browser {
namespace {
bool Hex(std::string_view value, size_t length) {
  return value.size() == length && std::ranges::all_of(value, [](char c) {
    return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f');
  });
}

size_t Members(const base::Value& value) {
  size_t count = 0;
  if (value.is_dict()) {
    count = value.GetDict().size();
    for (const auto entry : value.GetDict()) { count += Members(entry.second); }
  } else if (value.is_list()) {
    for (const auto& entry : value.GetList()) { count += Members(entry); }
  }
  return count;
}

bool UniqueMembers(std::string_view text, const base::Value& value) {
  bool quoted = false, escaped = false;
  size_t count = 0;
  for (char c : text) {
    if (quoted) {
      if (escaped) { escaped = false; }
      else if (c == '\\') { escaped = true; }
      else if (c == '"') { quoted = false; }
    } else if (c == '"') { quoted = true; }
    else if (c == ':') { ++count; }
  }
  return count == Members(value);
}

bool ReadKey(base::DictValue& object, ProfileKey& key) {
  auto* text = object.FindString("key");
  if (!text || !Hex(*text, 64) || !base::HexStringToSpan(*text, key.bytes)) {
    return false;
  }
  crypto::SecureZeroBuffer(base::as_writable_byte_span(*text));
  object.Remove("key");
  return true;
}

void EraseSecrets(base::Value& value) {
  if (value.is_dict()) {
    for (auto [key, child] : value.GetDict()) {
      if ((key == "key" || key == "targetKey") && child.is_string()) {
        crypto::SecureZeroBuffer(base::as_writable_byte_span(child.GetString()));
      } else { EraseSecrets(child); }
    }
  } else if (value.is_list()) {
    for (auto& child : value.GetList()) { EraseSecrets(child); }
  }
}

struct SecretJson {
  raw_ptr<base::Value> value;
  ~SecretJson() { EraseSecrets(*value); }
};
}  // namespace

ProfileKey::ProfileKey() = default;
ProfileKey::~ProfileKey() { crypto::SecureZeroBuffer(bytes); }
ProfileKey::ProfileKey(ProfileKey&& other) noexcept : bytes(other.bytes) {
  crypto::SecureZeroBuffer(other.bytes);
}
ProfileKey& ProfileKey::operator=(ProfileKey&& other) noexcept {
  if (this != &other) {
    crypto::SecureZeroBuffer(bytes);
    bytes = other.bytes;
    crypto::SecureZeroBuffer(other.bytes);
  }
  return *this;
}

std::optional<Configuration> ParseEncryptedConfiguration(
    std::string_view json,
    std::optional<Configuration> (*parse_plain)(std::string_view)) {
  if (json.empty() || json.size() > 65536) { return std::nullopt; }
  auto value = base::JSONReader::Read(json, base::JSON_PARSE_RFC, 8);
  if (!value) { return std::nullopt; }
  SecretJson cleanup{&*value};
  if (!value->is_dict() || !UniqueMembers(json, *value)) {
    return std::nullopt;
  }
  auto& object = value->GetDict();
  auto* encryption = object.FindDict("encryption");
  if (!encryption) { return std::nullopt; }
  ProfileEncryption spec;
  spec.version = encryption->FindInt("version").value_or(-1);
  if (spec.version == 0) {
    if (encryption->size() != 1) { return std::nullopt; }
  } else if (spec.version == 1) {
    if (encryption->size() != 2 || !ReadKey(*encryption, spec.key)) {
      return std::nullopt;
    }
  } else { return std::nullopt; }
  object.Remove("encryption");
  std::optional<ProfileRekey> rekey;
  if (object.contains("operation")) {
    auto* operation = object.FindDict("operation");
    const auto* kind = operation ? operation->FindString("kind") : nullptr;
    if (!operation || operation->size() != 4 || !kind || *kind != "rekey_profile") {
      return std::nullopt;
    }
    auto* account = operation->FindString("targetAccount");
    auto* nonce = operation->FindString("nonce");
    auto* key = operation->FindString("targetKey");
    if (!account || !Hex(*account, 32) || !nonce || !Hex(*nonce, 32) ||
        !key || !Hex(*key, 64)) {
      return std::nullopt;
    }
    rekey.emplace();
    rekey->account = *account;
    rekey->nonce = *nonce;
    if (!base::HexStringToSpan(*key, rekey->key.bytes) ||
        (spec.version == 1 && crypto::SecureMemEqual(spec.key.bytes, rekey->key.bytes))) {
      return std::nullopt;
    }
    crypto::SecureZeroBuffer(base::as_writable_byte_span(*key));
    object.Remove("operation");
  }
  auto plain_json = base::WriteJson(object);
  if (!plain_json) { return std::nullopt; }
  auto result = parse_plain(*plain_json);
  crypto::SecureZeroBuffer(base::as_writable_byte_span(*plain_json));
  if (!result) { return std::nullopt; }
  result->encryption = std::move(spec);
  result->rekey = std::move(rekey);
  return result;
}
}  // namespace cm_browser
