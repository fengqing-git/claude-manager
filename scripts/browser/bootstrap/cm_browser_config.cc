// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "chrome/common/cm_browser_config.h"

#include <algorithm>
#include <cmath>

#include "base/i18n/tag_converters.h"
#include "base/json/json_reader.h"
#include "base/strings/string_number_conversions.h"
#include "base/strings/string_util.h"
#include "base/strings/utf_string_conversion_utils.h"
#include "base/values.h"
#include "third_party/icu/source/i18n/unicode/timezone.h"
#include "url/third_party/mozilla/url_parse.h"

namespace cm_browser {
namespace {

bool LowerHex(std::string_view text, size_t length) {
  return text.size() == length &&
         std::ranges::all_of(text, [](char c) {
           return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f');
         });
}

std::optional<base::DictValue> StrictFlatObject(std::string_view json) {
  if (json.empty() || json.size() > 65536) {
    return std::nullopt;
  }
  const auto first = json.find_first_not_of(" \t\r\n");
  if (first == std::string_view::npos || json[first] != '{') {
    return std::nullopt;
  }
  auto object = base::JSONReader::ReadDict(json, base::JSON_PARSE_RFC, 4);
  if (!object) {
    return std::nullopt;
  }
  // JSONReader keeps the last duplicate key; count scalar members separately.
  size_t members = 0;
  bool quoted = false;
  bool escaped = false;
  for (char c : json) {
    if (quoted) {
      if (escaped) {
        escaped = false;
      } else if (c == '\\') {
        escaped = true;
      } else if (c == '"') {
        quoted = false;
      }
    } else if (c == '"') {
      quoted = true;
    } else if (c == ':') {
      ++members;
    }
  }
  if (members != object->size()) {
    return std::nullopt;
  }
  return object;
}

bool HttpUrlSyntax(const std::string* text) {
  if (!text || text->empty() || text->size() > 16384 ||
      std::ranges::any_of(*text, [](unsigned char c) { return c < 32 || c == 127; })) {
    return false;
  }
  const auto parsed = url::ParseStandardUrl(*text);
  if (!parsed.scheme.is_nonempty() || !parsed.host.is_nonempty() ||
      parsed.username.is_nonempty() || parsed.password.is_nonempty()) {
    return false;
  }
  const auto scheme = parsed.scheme.AsViewOn(*text);
  return base::EqualsCaseInsensitiveASCII(scheme, "http") ||
         base::EqualsCaseInsensitiveASCII(scheme, "https");
}

bool RegionalSyntax(const std::string* language, const std::string* timezone) {
  return language && language->size() >= 2 && language->size() <= 64 &&
         std::ranges::all_of(*language, [](char c) {
           return base::IsAsciiAlpha(c) || base::IsAsciiDigit(c) || c == '-';
         }) &&
         timezone && !timezone->empty() && timezone->size() <= 64 &&
         std::ranges::all_of(*timezone, [](char c) {
           return base::IsAsciiAlpha(c) || base::IsAsciiDigit(c) || c == '/' ||
                  c == '_' || c == '-' || c == '+';
         });
}

bool RegionalValues(const Configuration& configuration) {
  auto language = base::i18n::GetLanguageTagFromString(configuration.language);
  if (!language || language->tag_string() != configuration.language) {
    return false;
  }
  UErrorCode status = U_ZERO_ERROR;
  UBool is_system = false;
  icu::UnicodeString canonical;
  icu::TimeZone::getCanonicalID(
      icu::UnicodeString::fromUTF8(configuration.timezone), canonical,
      is_system, status);
  return U_SUCCESS(status) && is_system;
}

bool ReadGeolocation(const base::DictValue& object, Configuration& configuration) {
  const auto* latitude = object.Find("geo_latitude");
  const auto* longitude = object.Find("geo_longitude");
  const auto* accuracy = object.Find("geo_accuracy");
  if (!latitude || !longitude || !accuracy) {
    return false;
  }
  if (latitude->is_none() && longitude->is_none() && accuracy->is_none()) {
    return true;
  }
  auto lat = latitude->GetIfDouble();
  auto lon = longitude->GetIfDouble();
  auto meters = accuracy->GetIfDouble();
  if (!lat || !lon || !meters || !std::isfinite(*lat) ||
      !std::isfinite(*lon) || !std::isfinite(*meters) || *lat < -90 ||
      *lat > 90 || *lon < -180 || *lon > 180 || *meters <= 0) {
    return false;
  }
  configuration.geo_latitude = lat;
  configuration.geo_longitude = lon;
  configuration.geo_accuracy = meters;
  return true;
}

bool ReadInterfaceLanguage(const base::DictValue& object,
                           Configuration& configuration) {
  const auto* value = object.Find("ui_language");
  if (!value) {
    return true;
  }
  const auto* language = value->GetIfString();
  if (!language || (*language != "en" && *language != "zh-TW" &&
                    *language != "zh-CN" && *language != "ja")) {
    return false;
  }
  configuration.ui_language = *language;
  return true;
}

std::optional<GURL> HttpUrl(const std::string* text) {
  if (!HttpUrlSyntax(text)) {
    return std::nullopt;
  }
  GURL url(*text);
  if (!url.is_valid() || !url.SchemeIsHTTPOrHTTPS() || url.has_username() ||
      url.has_password()) {
    return std::nullopt;
  }
  return url;
}

}  // namespace

std::optional<Configuration> ParseConfiguration(std::string_view json) {
  auto object = StrictFlatObject(json);
  if (!object) {
    return std::nullopt;
  }
  // ui_language is the only optional member.
  const size_t required =
      object->size() - (object->contains("ui_language") ? 1 : 0);
  if (required != 13 || object->FindInt("v") != 1 ||
      (object->FindInt("algorithm") != 1 && object->FindInt("algorithm") != 2) ||
      !object->FindString("op") || *object->FindString("op") != "configure") {
    return std::nullopt;
  }
  const auto* account = object->FindString("account");
  const auto* name = object->FindString("name");
  const auto* color = object->FindString("color");
  const auto* seed = object->FindString("seed");
  const auto* url = object->FindString("url");
  const auto* language = object->FindString("language");
  const auto* timezone = object->FindString("timezone");
  if (!account || !LowerHex(*account, 32) || !name || name->empty() ||
      !color || color->size() != 7 || (*color)[0] != '#' || !seed ||
      !LowerHex(*seed, 64) || !HttpUrlSyntax(url) ||
      !RegionalSyntax(language, timezone)) {
    return std::nullopt;
  }
  auto characters = base::CountUnicodeCharacters(*name, 121);
  uint32_t rgb = 0;
  if (!characters || *characters > 120 ||
      std::ranges::any_of(*name, [](unsigned char c) { return c < 32 || c == 127; }) ||
      !std::ranges::all_of(std::string_view(*color).substr(1), [](char c) {
        return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f') ||
               (c >= 'A' && c <= 'F');
      }) ||
      !base::HexStringToUInt(std::string_view(*color).substr(1), &rgb)) {
    return std::nullopt;
  }
  Configuration result;
  result.algorithm_version = *object->FindInt("algorithm");
  if (!base::HexStringToSpan(*seed, result.seed)) {
    return std::nullopt;
  }
  if (!ReadGeolocation(*object, result) ||
      !ReadInterfaceLanguage(*object, result)) {
    return std::nullopt;
  }
  result.account = *account;
  result.name = *name;
  result.color = *color;
  result.raw_url = *url;
  result.language = *language;
  result.timezone = *timezone;
  return result;
}

bool CompleteConfiguration(Configuration& configuration) {
  if (!configuration.url.is_empty()) {
    return false;
  }
  auto url = HttpUrl(&configuration.raw_url);
  if (!url || !RegionalValues(configuration)) {
    return false;
  }
  configuration.url = std::move(*url);
  configuration.raw_url.clear();
  return true;
}

std::optional<ControlCommand> ParseControlCommand(std::string_view json) {
  auto object = StrictFlatObject(json);
  if (!object || object->FindInt("v") != 1 || !object->FindString("op")) {
    return std::nullopt;
  }
  if (*object->FindString("op") == "close" && object->size() == 2) {
    return ControlCommand{.close = true};
  }
  if (*object->FindString("op") == "open" && object->size() == 3) {
    auto url = HttpUrl(object->FindString("url"));
    if (url) {
      return ControlCommand{.url = std::move(*url)};
    }
  }
  return std::nullopt;
}

}  // namespace cm_browser
