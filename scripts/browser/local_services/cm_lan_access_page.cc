// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "chrome/common/cm_lan_access_page.h"

#include <algorithm>
#include <array>

#include "base/strings/escape.h"
#include "base/strings/strcat.h"
#include "base/strings/string_util.h"
#include "net/base/net_errors.h"

namespace cm_browser {
namespace {

struct Copy {
  std::string_view language;
  std::string_view title;
  std::string_view heading;
  // Follows the host chip.
  std::string_view lead;
  std::string_view steps_title;
  std::array<std::string_view, 3> steps;
  std::string_view note;
};

// The first entry is the fallback.
constexpr std::array<Copy, 4> kCopies = {{
    {"en",
     "Can’t reach a local network address",
     "Local network access is off for this account",
     " is on a local network. The account browser connects to local network "
     "addresses only when the account’s Local network setting is on.",
     "To turn it on",
     {"In Claude Manager, open this account’s settings.",
      "Go to Connection → Local network and turn on “Allow the sandbox and "
      "the account browser to reach the local network”.",
      "Come back to this page and reload it."},
     "When it’s on, connections to the local network are made directly from "
     "this computer, not through the account’s proxy. Other websites still go "
     "only through the proxy."},
    {"zh-TW",
     "無法連到區網位址",
     "這個帳號尚未開啟「區網」",
     " 位在區域網路上。只有在帳號開啟「區網」後，帳號瀏覽器才會連到區域網路。",
     "開啟方式",
     {"在 Claude Manager 打開這個帳號的設定。",
      "到「連線 → 區網」，開啟「允許沙箱與帳號瀏覽器連到區網」。",
      "回到這一頁重新整理。"},
     "開啟後，連往區網的連線由這台電腦直接發出，不經過帳號的代理；"
     "一般網站仍然只經過代理。"},
    {"zh-CN",
     "无法连接局域网地址",
     "此账号尚未开启“局域网”",
     " 位于局域网中。只有在账号开启“局域网”后，账号浏览器才会连接局域网。",
     "开启方法",
     {"在 Claude Manager 中打开此账号的设置。",
      "前往“连接 → 局域网”，开启“允许沙箱和账号浏览器访问局域网”。",
      "回到此页面并刷新。"},
     "开启后，访问局域网的连接由这台电脑直接发起，不经过账号的代理；"
     "其他网站仍只通过代理。"},
    {"ja",
     "ローカルネットワークのアドレスに接続できません",
     "このアカウントではローカルネットワークがオフです",
     " はローカルネットワーク上にあります。アカウントのブラウザがローカル"
     "ネットワークに接続するには、アカウントの「ローカルネットワーク」を"
     "オンにする必要があります。",
     "オンにする方法",
     {"Claude Manager で、このアカウントの設定を開きます。",
      "「接続 → ローカルネットワーク」で「サンドボックスとアカウントのブラウザから"
      "ローカルネットワークへの接続を許可」をオンにします。",
      "このページに戻って再読み込みします。"},
     "オンにすると、ローカルネットワークへの接続はプロキシを経由せず、"
     "このコンピュータから直接行われます。その他の Web サイトへの通信は"
     "引き続きプロキシだけを経由します。"},
}};

// Packaging detects the capability by these exact bytes.
constexpr std::string_view kMarker =
    R"(<meta name="cm-lan-access" content="1">)";

constexpr std::string_view kStyle = R"css(
:root{color-scheme:light dark;--bg:#f7f8fa;--text:#1b2030;--text-2:#3c4455;
--muted:#5b6474;--faint:#5f6878;--chip:#eaedf2;--chip-line:#d8dde5;
--step:#e2eafb;--step-ink:#1c4db3;--rail:#dde2ea;--note:#eef1f6;
--tile:#e9ecf1;--glyph:#5a6478;--slash:#b9512c;--line:#e1e5eb}
@media (prefers-color-scheme:dark){:root{--bg:#121519;--text:#eef1f5;
--text-2:#c5cbd5;--muted:#9ba4b3;--faint:#939cab;--chip:#20252d;
--chip-line:#323944;--step:#1d2a42;--step-ink:#a9c5ff;--rail:#2a313b;
--note:#1a1f27;--tile:#1d222a;--glyph:#a3acba;--slash:#e8906c;--line:#272d36}}
*{box-sizing:border-box}
html{font-family:-apple-system,BlinkMacSystemFont,"Segoe UI","Helvetica Neue",
Arial,sans-serif;-webkit-text-size-adjust:100%;text-size-adjust:100%}
html:lang(zh-TW){font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",
"PingFang TC","Microsoft JhengHei","Noto Sans TC",sans-serif}
html:lang(zh-CN){font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",
"PingFang SC","Microsoft YaHei","Noto Sans SC",sans-serif}
html:lang(ja){font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",
"Hiragino Sans","Hiragino Kaku Gothic ProN","Yu Gothic UI",Meiryo,
"Noto Sans JP",sans-serif}
body{margin:0;min-height:100vh;background:var(--bg);color:var(--text-2);
font-size:16px;line-height:1.65;-webkit-font-smoothing:antialiased;
text-rendering:optimizeLegibility}
html:not(:lang(en)) body{line-height:1.8}
main{max-width:592px;margin:0 auto;padding:clamp(48px,14vh,136px) 16px 56px}
.tile{display:grid;place-items:center;width:64px;height:64px;
border-radius:18px;background:var(--tile);color:var(--glyph)}
.tile svg{display:block;width:40px;height:40px}
.tile .cut{stroke:var(--tile);stroke-width:6}
.tile .slash{stroke:var(--slash)}
h1{margin:28px 0 12px;color:var(--text);font-size:26px;font-weight:600;
line-height:1.3;letter-spacing:-.012em;text-wrap:balance}
html:not(:lang(en)) h1{line-height:1.45;letter-spacing:0}
html:lang(ja) h1{word-break:auto-phrase}
.lead{margin:0 0 36px;font-size:17px;text-wrap:pretty}
.host,code{font-family:ui-monospace,"SF Mono",SFMono-Regular,Menlo,Consolas,
"Cascadia Mono",monospace;overflow-wrap:anywhere}
.host{padding:1px 7px;border:1px solid var(--chip-line);border-radius:7px;
background:var(--chip);color:var(--text);font-size:.86em;
-webkit-box-decoration-break:clone;box-decoration-break:clone}
h2{margin:0 0 16px;color:var(--muted);font-size:13px;font-weight:600;
letter-spacing:.06em;text-transform:uppercase}
html:not(:lang(en)) h2{font-size:14px;letter-spacing:.04em}
ol{margin:0;padding:0;list-style:none;counter-reset:step}
li{position:relative;min-height:28px;padding:1px 0 0 44px;
counter-increment:step}
li+li{margin-top:18px}
li,.note{text-wrap:pretty}
li::before{content:counter(step);position:absolute;top:0;left:0;display:grid;
place-items:center;width:28px;height:28px;border-radius:50%;
background:var(--step);color:var(--step-ink);font-size:13px;font-weight:600;
line-height:1;font-variant-numeric:tabular-nums}
li:not(:last-child)::after{content:"";position:absolute;top:34px;
bottom:-14px;left:13.5px;width:1px;background:var(--rail)}
.note{display:flex;gap:12px;margin:36px 0 0;padding:14px 16px;
border-radius:12px;background:var(--note);font-size:14.5px;line-height:1.7}
html:not(:lang(en)) .note{line-height:1.8}
.note svg{flex:none;width:18px;height:18px;margin-top:3px;color:var(--muted)}
footer{margin-top:44px;padding-top:16px;border-top:1px solid var(--line);
color:var(--faint);font-size:12px;line-height:1.5}
@media (max-width:480px){main{padding-top:40px}h1{font-size:22px}
.lead{font-size:16px}}
@media (forced-colors:active){.tile,.host,.note,li::before{
border:1px solid CanvasText}}
)css";

constexpr std::string_view kGlyph =
    R"(<div class="tile" aria-hidden="true"><svg viewBox="0 0 40 40" )"
    R"(fill="none" stroke="currentColor" stroke-width="2.2" )"
    R"(stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" )"
    R"(focusable="false"><rect x="4" y="20" width="32" height="13" rx="3.5"/>)"
    R"(<path d="M11 20 8.5 9M29 20l2.5-11"/>)"
    R"(<path d="M10 26.5h.01M15 26.5h.01" stroke-width="3"/>)"
    R"(<path d="M24 26.5h6"/><path class="cut" d="M6 6l28 28"/>)"
    R"(<path class="slash" d="M6 6l28 28"/></svg></div>)";

constexpr std::string_view kNoteGlyph =
    R"(<svg viewBox="0 0 20 20" fill="none" stroke="currentColor" )"
    R"(stroke-width="1.6" stroke-linecap="round" aria-hidden="true" )"
    R"(focusable="false"><circle cx="10" cy="10" r="8"/>)"
    R"(<path d="M10 9v5M10 6.2h.01"/></svg>)";

bool HasLanguagePrefix(std::string_view locale, std::string_view prefix) {
  return locale.size() >= prefix.size() &&
         base::EqualsCaseInsensitiveASCII(locale.substr(0, prefix.size()),
                                          prefix) &&
         (locale.size() == prefix.size() || locale[prefix.size()] == '-');
}

const Copy& CopyFor(std::string_view language) {
  for (const auto& copy : kCopies) {
    if (copy.language == language) {
      return copy;
    }
  }
  return kCopies[0];
}

}  // namespace

std::string LanAccessPageLanguage(std::string_view ui_language,
                                  std::string_view application_locale) {
  for (const auto& copy : kCopies) {
    if (copy.language == ui_language) {
      return std::string(ui_language);
    }
  }
  std::string locale(application_locale);
  std::ranges::replace(locale, '_', '-');
  if (HasLanguagePrefix(locale, "ja")) {
    return "ja";
  }
  if (!HasLanguagePrefix(locale, "zh")) {
    return "en";
  }
  for (std::string_view traditional : {"zh-TW", "zh-HK", "zh-MO", "zh-Hant"}) {
    if (HasLanguagePrefix(locale, traditional)) {
      return "zh-TW";
    }
  }
  return "zh-CN";
}

bool ShouldShowLanAccessPage(int net_error,
                             int resolve_error,
                             bool is_primary_main_frame) {
  constexpr int kLanOff = net::ERR_BLOCKED_BY_LOCAL_NETWORK_ACCESS_CHECKS;
  // Failed lookups surface as ERR_NAME_NOT_RESOLVED with the real cause kept
  // in the resolve error.
  return is_primary_main_frame &&
         (net_error == kLanOff || (net_error == net::ERR_NAME_NOT_RESOLVED &&
                                   resolve_error == kLanOff));
}

std::string LanAccessPage(std::string_view host,
                          std::string_view language,
                          std::string_view error_code) {
  const Copy& copy = CopyFor(language);
  return base::StrCat(
      {"<!doctype html>\n<html lang=\"",
       copy.language,
       "\" dir=\"ltr\">\n",
       "<head>\n<meta charset=\"utf-8\">\n",
       "<meta name=\"viewport\" content=\"width=device-width, "
       "initial-scale=1\">\n",
       "<meta name=\"color-scheme\" content=\"light dark\">\n",
       kMarker,
       "\n",
       "<title>",
       copy.title,
       "</title>\n<style>",
       kStyle,
       "</style>\n",
       "</head>\n<body>\n<main>\n",
       kGlyph,
       "\n<h1>",
       copy.heading,
       "</h1>\n",
       "<p class=\"lead\"><span class=\"host\" translate=\"no\">",
       base::EscapeForHTML(host),
       "</span>",
       copy.lead,
       "</p>\n",
       "<section aria-labelledby=\"steps\">\n<h2 id=\"steps\">",
       copy.steps_title,
       "</h2>\n<ol>\n<li>",
       copy.steps[0],
       "</li>\n<li>",
       copy.steps[1],
       "</li>\n<li>",
       copy.steps[2],
       "</li>\n</ol>\n",
       "</section>\n<p class=\"note\">",
       kNoteGlyph,
       "<span>",
       copy.note,
       "</span></p>\n<footer><code>",
       base::EscapeForHTML(error_code),
       "</code></footer>\n</main>\n</body>\n</html>\n"});
}

}  // namespace cm_browser
