// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "chrome/common/cm_browser_config.h"

#include <utility>

#include "base/json/json_writer.h"
#include "base/i18n/icubridge/default_icu_locale.h"
#include "base/i18n/rtl.h"
#include "base/i18n/test/scoped_icu_locale.h"
#include "base/test/scoped_command_line.h"
#include "base/values.h"
#include "testing/gtest/include/gtest/gtest.h"
#include "build/build_config.h"
#include "url/url_util.h"

#if BUILDFLAG(IS_MAC)
#include <sys/socket.h>
#include <unistd.h>
#include "base/files/scoped_file.h"
#include "chrome/common/cm_browser_ipc.h"
#endif

namespace cm_browser {
namespace {

base::DictValue ValidObject() {
  base::DictValue object;
  object.Set("v", 1);
  object.Set("op", "configure");
  object.Set("account", "0123456789abcdef0123456789abcdef");
  object.Set("name", "Gate account");
  object.Set("color", "#AABBCC");
  object.Set("algorithm", 1);
  object.Set("seed", std::string(64, '1'));
  object.Set("url", "https://claude.ai/");
  object.Set("language", "en-US");
  object.Set("timezone", "America/Los_Angeles");
  object.Set("geo_latitude", base::Value());
  object.Set("geo_longitude", base::Value());
  object.Set("geo_accuracy", base::Value());
  return object;
}

std::string Json(const base::DictValue& object) {
  std::string output;
  EXPECT_TRUE(base::JSONWriter::Write(object, &output));
  return output;
}

base::DictValue WithLocalServices(base::DictValue object) {
  base::ListValue guest;
  guest.Append(3000);
  object.Set("local_revision", 3);
  object.Set("local_guest_ports", std::move(guest));
  object.Set("local_host_ports", base::ListValue());
  return object;
}

TEST(CmBrowserConfiguration, AcceptsOnlyExactVersionedSchema) {
  auto object = ValidObject();
  ASSERT_TRUE(ParseConfiguration(Json(object)));
  object.Set("account", "0123456789ABCDEF0123456789abcdef");
  EXPECT_FALSE(ParseConfiguration(Json(object)));
  object = ValidObject();
  object.Set("extra", true);
  EXPECT_FALSE(ParseConfiguration(Json(object)));
  object = ValidObject();
  object.Set("algorithm", 3);
  EXPECT_FALSE(ParseConfiguration(Json(object)));
  object = ValidObject();
  object.Set("v", 1.0);
  EXPECT_FALSE(ParseConfiguration(Json(object)));
}

TEST(CmBrowserConfiguration, PreservesSupportedAccountAlgorithms) {
  for (int version : {1, 2}) {
    auto object = ValidObject();
    object.Set("algorithm", version);
    auto configuration = ParseConfiguration(Json(object));
    ASSERT_TRUE(configuration);
    EXPECT_EQ(configuration->algorithm_version, static_cast<unsigned>(version));
    EXPECT_TRUE(CompleteConfiguration(*configuration));
    EXPECT_EQ(configuration->algorithm_version, static_cast<unsigned>(version));
  }
  for (int version : {-1, 0, 3}) {
    auto object = ValidObject();
    object.Set("algorithm", version);
    EXPECT_FALSE(ParseConfiguration(Json(object)));
  }
  for (const auto& value : {base::Value(true), base::Value(2.0), base::Value("2")}) {
    auto object = ValidObject();
    object.Set("algorithm", value.Clone());
    EXPECT_FALSE(ParseConfiguration(Json(object)));
  }
}

TEST(CmBrowserConfiguration, RejectsDuplicateKeysAndUnexpectedValues) {
  std::string json = Json(ValidObject());
  json.insert(1, "\"v\":1,");
  EXPECT_FALSE(ParseConfiguration(json));
  auto object = ValidObject();
  object.Set("seed", std::string(64, 'A'));
  EXPECT_FALSE(ParseConfiguration(Json(object)));
  object = ValidObject();
  object.Set("name", std::string(121, 'x'));
  EXPECT_FALSE(ParseConfiguration(Json(object)));
  object.Set("name", "bad\nname");
  EXPECT_FALSE(ParseConfiguration(Json(object)));
  object = ValidObject();
  object.Set("color", "#0x1234");
  EXPECT_FALSE(ParseConfiguration(Json(object)));
}

TEST(CmBrowserConfiguration, RequiresCanonicalLanguageAndKnownTimezone) {
  for (const char* language : {"en-US", "zh-TW", "zh-Hant-TW", "fr-CA"}) {
    auto object = ValidObject();
    object.Set("language", language);
    auto configuration = ParseConfiguration(Json(object));
    ASSERT_TRUE(configuration);
    EXPECT_TRUE(CompleteConfiguration(*configuration));
  }
  for (const char* language : {"EN-us", "iw-IL", "en-US-US"}) {
    auto object = ValidObject();
    object.Set("language", language);
    auto configuration = ParseConfiguration(Json(object));
    ASSERT_TRUE(configuration);
    EXPECT_FALSE(CompleteConfiguration(*configuration));
  }
  for (const char* timezone : {"UTC", "Asia/Taipei", "Pacific/Chatham"}) {
    auto object = ValidObject();
    object.Set("timezone", timezone);
    auto configuration = ParseConfiguration(Json(object));
    ASSERT_TRUE(configuration);
    EXPECT_TRUE(CompleteConfiguration(*configuration));
  }
  auto object = ValidObject();
  object.Set("timezone", "America/Invalid");
  auto configuration = ParseConfiguration(Json(object));
  ASSERT_TRUE(configuration);
  EXPECT_FALSE(CompleteConfiguration(*configuration));
}

TEST(CmBrowserConfiguration, AccountLocaleNeverUsesHostSpanishRegion) {
  base::i18n::ScopedDefaultIcuLocale restore(base::i18n::GetKnownLanguageTag("es-ES"));
  base::test::ScopedCommandLine command;
  command.GetProcessCommandLine()->AppendSwitchASCII("cm-browser-timezone", "UTC");
  for (const char* language : {"es-419", "zh-Hant-TW", "en-US"}) {
    base::i18n::SetICUDefaultLocale(language);
    EXPECT_EQ(base::i18n::GetDefaultIcuLocale().tag_string(), language);
  }
  command.GetProcessCommandLine()->RemoveSwitch("cm-browser-timezone");
  base::i18n::SetICUDefaultLocale("es-419");
  EXPECT_EQ(base::i18n::GetDefaultIcuLocale().tag_string(), "es-MX");
}

TEST(CmBrowserConfiguration, RejectsMissingOrUnsafeRegionalFields) {
  for (const char* key : {"language", "timezone", "geo_latitude",
                          "geo_longitude", "geo_accuracy"}) {
    auto object = ValidObject();
    object.Remove(key);
    EXPECT_FALSE(ParseConfiguration(Json(object)));
  }
  for (const char* language : {"", "en_US", "C.UTF8", "en-US\n", "x"}) {
    auto object = ValidObject();
    object.Set("language", language);
    EXPECT_FALSE(ParseConfiguration(Json(object)));
  }
  auto object = ValidObject();
  object.Set("timezone", "America/Los_Angeles\n");
  EXPECT_FALSE(ParseConfiguration(Json(object)));
}

TEST(CmBrowserConfiguration, InterfaceLanguageIsOptionalAndClosed) {
  for (bool local : {false, true}) {
    auto object = local ? WithLocalServices(ValidObject()) : ValidObject();
    auto absent = ParseConfiguration(Json(object));
    ASSERT_TRUE(absent) << local;
    EXPECT_TRUE(absent->ui_language.empty());
    for (const char* language : {"en", "zh-TW", "zh-CN", "ja"}) {
      object.Set("ui_language", language);
      auto configuration = ParseConfiguration(Json(object));
      ASSERT_TRUE(configuration) << language << local;
      EXPECT_EQ(configuration->ui_language, language);
      EXPECT_TRUE(CompleteConfiguration(*configuration));
    }
    for (const char* language :
         {"", "EN", "en-US", "zh", "zh-tw", "zh-Hant-TW", "fr", "ja "}) {
      object.Set("ui_language", language);
      EXPECT_FALSE(ParseConfiguration(Json(object))) << language << local;
    }
    for (const auto& value : {base::Value(), base::Value(1), base::Value(true),
                              base::Value(base::ListValue())}) {
      object.Set("ui_language", value.Clone());
      EXPECT_FALSE(ParseConfiguration(Json(object))) << local;
    }
    object.Set("ui_language", "ja");
    object.Set("extra", true);
    EXPECT_FALSE(ParseConfiguration(Json(object))) << local;
    object.Remove("extra");
    std::string duplicate = Json(object);
    duplicate.insert(1, R"("ui_language":"en",)");
    EXPECT_FALSE(ParseConfiguration(duplicate)) << local;
  }
  auto object = ValidObject();
  object.Remove("timezone");
  object.Set("ui_language", "en");
  EXPECT_FALSE(ParseConfiguration(Json(object)));
}

TEST(CmBrowserConfiguration, RequiresCompleteFiniteGeolocationOrUnavailable) {
  auto object = ValidObject();
  auto unavailable = ParseConfiguration(Json(object));
  ASSERT_TRUE(unavailable);
  EXPECT_FALSE(unavailable->geo_latitude);
  EXPECT_FALSE(unavailable->geo_longitude);
  EXPECT_FALSE(unavailable->geo_accuracy);
  object.Set("geo_latitude", 25.03);
  EXPECT_FALSE(ParseConfiguration(Json(object)));
  object.Set("geo_longitude", 121.5654);
  object.Set("geo_accuracy", 10000.0);
  auto available = ParseConfiguration(Json(object));
  ASSERT_TRUE(available);
  EXPECT_EQ(available->geo_latitude, 25.03);
  EXPECT_EQ(available->geo_longitude, 121.5654);
  EXPECT_EQ(available->geo_accuracy, 10000.0);
  object.Set("geo_latitude", 0);
  EXPECT_TRUE(ParseConfiguration(Json(object)));
  object.Set("geo_latitude", 90.01);
  EXPECT_FALSE(ParseConfiguration(Json(object)));
  object.Set("geo_latitude", 0.0);
  object.Set("geo_longitude", -180.01);
  EXPECT_FALSE(ParseConfiguration(Json(object)));
  object.Set("geo_longitude", 0.0);
  object.Set("geo_accuracy", 0.0);
  EXPECT_FALSE(ParseConfiguration(Json(object)));
  object.Set("geo_accuracy", "100");
  EXPECT_FALSE(ParseConfiguration(Json(object)));
}

TEST(CmBrowserConfiguration, RestrictsNavigationToCredentialFreeHttpUrls) {
  for (const char* url : {"file:///private/file", "javascript:alert(1)",
                          "https://user:password@example.com/", "chrome://history"}) {
    auto object = ValidObject();
    object.Set("url", url);
    EXPECT_FALSE(ParseConfiguration(Json(object)));
  }
  EXPECT_TRUE(ParseControlCommand(R"({"v":1,"op":"open","url":"https://claude.ai/"})"));
  EXPECT_TRUE(ParseControlCommand(R"({"v":1,"op":"close"})"));
  EXPECT_FALSE(ParseControlCommand(R"({"v":1,"v":1,"op":"close"})"));
  EXPECT_FALSE(ParseControlCommand(R"({"v":1,"op":"close","url":"https://claude.ai/"})"));
}

TEST(CmBrowserConfiguration, EarlyParsingDoesNotConsumeSchemeRegistries) {
  url::ScopedSchemeRegistryForTests registry;
  auto configuration = ParseConfiguration(Json(ValidObject()));
  ASSERT_TRUE(configuration);
  EXPECT_TRUE(configuration->url.is_empty());
  url::AddStandardScheme("cm-bootstrap-test", url::SCHEME_WITH_HOST);
  url::LockSchemeRegistries();
  ASSERT_TRUE(CompleteConfiguration(*configuration));
  EXPECT_EQ(configuration->url.spec(), "https://claude.ai/");
  EXPECT_TRUE(configuration->raw_url.empty());
  EXPECT_FALSE(CompleteConfiguration(*configuration));
}

TEST(CmBrowserConfiguration, FullUrlValidationRejectsMalformedPortsBeforeUse) {
  auto object = ValidObject();
  object.Set("url", "https://claude.ai:65536/");
  auto configuration = ParseConfiguration(Json(object));
  ASSERT_TRUE(configuration);
  EXPECT_FALSE(CompleteConfiguration(*configuration));
  EXPECT_FALSE(configuration->url.is_valid());
}

#if BUILDFLAG(IS_MAC)
TEST(CmBrowserConfiguration, RequiresConnectedUnixStreamsAndDistinctObjects) {
  int sockets[2];
  ASSERT_EQ(socketpair(AF_UNIX, SOCK_STREAM, 0, sockets), 0);
  base::ScopedFD peer(sockets[1]);
  auto endpoint = AdoptConnectedEndpoint(std::to_string(sockets[0]));
  ASSERT_TRUE(endpoint);
  auto duplicate = AdoptConnectedEndpoint(std::to_string(dup(sockets[0])));
  ASSERT_TRUE(duplicate);
  EXPECT_FALSE(AreDifferentEndpoints(*endpoint, *duplicate));
  EXPECT_FALSE(AdoptConnectedEndpoint("0"));
  EXPECT_FALSE(AdoptConnectedEndpoint("+3"));
  EXPECT_FALSE(AdoptConnectedEndpoint("03"));
  base::ScopedFD inet(socket(AF_INET, SOCK_STREAM, 0));
  ASSERT_TRUE(inet.is_valid());
  EXPECT_FALSE(AdoptConnectedEndpoint(std::to_string(inet.get())));
}

TEST(CmBrowserConfiguration, FrameLengthIsCheckedBeforeAllocation) {
  for (const std::array<uint8_t, 4> prefix : {
           std::array<uint8_t, 4>{0, 0, 0, 0}, {0, 1, 0, 1}}) {
    int sockets[2];
    ASSERT_EQ(socketpair(AF_UNIX, SOCK_STREAM, 0, sockets), 0);
    base::ScopedFD peer(sockets[1]);
    auto endpoint = AdoptConnectedEndpoint(std::to_string(sockets[0]));
    ASSERT_TRUE(endpoint);
    ASSERT_EQ(write(peer.get(), prefix.data(), prefix.size()), 4);
    EXPECT_FALSE(ReadControlFrame(*endpoint, base::Seconds(1)));
  }
}
#endif

}  // namespace
}  // namespace cm_browser
