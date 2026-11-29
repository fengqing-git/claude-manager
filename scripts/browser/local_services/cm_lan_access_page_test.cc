// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "chrome/common/cm_lan_access_page.h"

#include <string>

#include "net/base/net_errors.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace cm_browser {
namespace {

constexpr char kErrorCode[] = "ERR_BLOCKED_BY_LOCAL_NETWORK_ACCESS_CHECKS";

TEST(CmLanAccessPage, PrefersTheConfiguredInterfaceLanguage) {
  for (const char* language : {"en", "zh-TW", "zh-CN", "ja"}) {
    EXPECT_EQ(LanAccessPageLanguage(language, "ja"), language);
    EXPECT_EQ(LanAccessPageLanguage(language, "fr-FR"), language);
  }
}

TEST(CmLanAccessPage, FallsBackToTheApplicationLocale) {
  const struct {
    const char* locale;
    const char* language;
  } kCases[] = {
      {"zh-TW", "zh-TW"},
      {"zh-HK", "zh-TW"},
      {"zh-MO", "zh-TW"},
      {"zh-Hant", "zh-TW"},
      {"zh-Hant-TW", "zh-TW"},
      {"zh_TW", "zh-TW"},
      {"ZH-hk", "zh-TW"},
      {"zh-CN", "zh-CN"},
      {"zh", "zh-CN"},
      {"zh-SG", "zh-CN"},
      {"zh-Hans-HK", "zh-CN"},
      {"ja", "ja"},
      {"ja-JP", "ja"},
      {"en-US", "en"},
      {"en-GB", "en"},
      {"fr", "en"},
      {"jv", "en"},
      {"zhx", "en"},
      {"", "en"},
  };
  for (const auto& test : kCases) {
    EXPECT_EQ(LanAccessPageLanguage("", test.locale), test.language)
        << test.locale;
    EXPECT_EQ(LanAccessPageLanguage("de", test.locale), test.language)
        << test.locale;
    EXPECT_EQ(LanAccessPageLanguage("zh-tw", test.locale), test.language)
        << test.locale;
  }
}

TEST(CmLanAccessPage, ShowsOnlyForTheBrokerRefusalInThePrimaryMainFrame) {
  constexpr int kLanOff = net::ERR_BLOCKED_BY_LOCAL_NETWORK_ACCESS_CHECKS;
  EXPECT_EQ(kLanOff, -385);
  EXPECT_TRUE(ShouldShowLanAccessPage(kLanOff, net::OK, true));
  EXPECT_TRUE(ShouldShowLanAccessPage(kLanOff, kLanOff, true));
  EXPECT_TRUE(
      ShouldShowLanAccessPage(net::ERR_NAME_NOT_RESOLVED, kLanOff, true));
  EXPECT_FALSE(ShouldShowLanAccessPage(kLanOff, net::OK, false));
  EXPECT_FALSE(
      ShouldShowLanAccessPage(net::ERR_NAME_NOT_RESOLVED, kLanOff, false));
  EXPECT_FALSE(ShouldShowLanAccessPage(net::ERR_NAME_NOT_RESOLVED,
                                       net::ERR_NAME_NOT_RESOLVED, true));
  EXPECT_FALSE(ShouldShowLanAccessPage(net::ERR_ABORTED, kLanOff, true));
  EXPECT_FALSE(ShouldShowLanAccessPage(net::OK, kLanOff, true));
  EXPECT_FALSE(
      ShouldShowLanAccessPage(net::ERR_NETWORK_ACCESS_DENIED, net::OK, true));
  EXPECT_FALSE(
      ShouldShowLanAccessPage(net::ERR_CONNECTION_REFUSED, net::OK, true));
  EXPECT_FALSE(
      ShouldShowLanAccessPage(net::ERR_ADDRESS_UNREACHABLE, net::OK, true));
}

TEST(CmLanAccessPage, IsAStaticDocumentInTheRequestedLanguage) {
  for (const char* language : {"en", "zh-TW", "zh-CN", "ja"}) {
    const std::string page =
        LanAccessPage("192.168.1.20", language, kErrorCode);
    EXPECT_EQ(page.rfind("<!doctype html>\n", 0), 0u) << language;
    EXPECT_NE(
        page.find("<html lang=\"" + std::string(language) + "\" dir=\"ltr\">"),
        std::string::npos)
        << language;
    const size_t head_end = page.find("</head>");
    ASSERT_NE(head_end, std::string::npos);
    const size_t marker =
        page.find(R"(<meta name="cm-lan-access" content="1">)");
    ASSERT_NE(marker, std::string::npos) << language;
    EXPECT_LT(marker, head_end);
    EXPECT_NE(page.find("<title>"), std::string::npos);
    EXPECT_NE(page.find(">192.168.1.20</span>"), std::string::npos);
    EXPECT_NE(page.find(std::string("<code>") + kErrorCode + "</code>"),
              std::string::npos);
    for (const char* forbidden :
         {"<script", "http://", "https://", "url(", "@import", "<link", "<img",
          "<iframe", "src=", "href="}) {
      EXPECT_EQ(page.find(forbidden), std::string::npos)
          << language << " " << forbidden;
    }
    EXPECT_TRUE(page.ends_with("</html>\n"));
  }
  EXPECT_NE(LanAccessPage("10.0.0.1", "ja", kErrorCode)
                .find("このアカウントではローカルネットワークがオフです"),
            std::string::npos);
  EXPECT_NE(LanAccessPage("10.0.0.1", "zh-TW", kErrorCode)
                .find("這個帳號尚未開啟「區網」"),
            std::string::npos);
  EXPECT_EQ(LanAccessPage("10.0.0.1", "fr", kErrorCode),
            LanAccessPage("10.0.0.1", "en", kErrorCode));
}

TEST(CmLanAccessPage, EscapesTheHost) {
  const std::string page =
      LanAccessPage("<script>&\"'.example", "en", kErrorCode);
  EXPECT_EQ(page.find("<script"), std::string::npos);
  EXPECT_NE(page.find("&lt;script&gt;&amp;&quot;&#39;.example"),
            std::string::npos);
  EXPECT_EQ(LanAccessPage("a</span><b>x", "zh-CN", kErrorCode).find("<b>"),
            std::string::npos);
}

}  // namespace
}  // namespace cm_browser
