// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef CHROME_COMMON_CM_LAN_ACCESS_PAGE_H_
#define CHROME_COMMON_CM_LAN_ACCESS_PAGE_H_

#include <string>
#include <string_view>

namespace cm_browser {

// Returns "en", "zh-TW", "zh-CN" or "ja".
std::string LanAccessPageLanguage(std::string_view ui_language,
                                  std::string_view application_locale);
bool ShouldShowLanAccessPage(int net_error,
                             int resolve_error,
                             bool is_primary_main_frame);
// A complete document without scripts or external resources.
std::string LanAccessPage(std::string_view host,
                          std::string_view language,
                          std::string_view error_code);

}  // namespace cm_browser

#endif  // CHROME_COMMON_CM_LAN_ACCESS_PAGE_H_
