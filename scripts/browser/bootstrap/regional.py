"""Apply account language and timezone through native Chromium initialization."""

INPUTS = (
    "base/i18n/icubridge/default_icu_locale.h",
    "chrome/browser/chrome_content_browser_client.cc",
    "chrome/browser/prefs/chrome_command_line_pref_store.cc",
    "chrome/renderer/chrome_content_renderer_client.cc",
    "ui/base/l10n/l10n_util_mac.mm",
    "third_party/blink/renderer/core/timezone/timezone_controller.cc",
    "third_party/blink/renderer/platform/text/locale_mac.mm",
)


def mode(source, replace):
    if 'const std::string& Language() {' in source:
        return source
    source = replace(source, '  command->AppendSwitch("no-first-run");',
                     '  command->AppendSwitchASCII("lang", GetState().configuration->language);\n'
                     '  command->AppendSwitchASCII("accept-lang", GetState().configuration->language);\n'
                     '  command->AppendSwitch("no-first-run");')
    return replace(source, 'const std::string& Color() {',
                   'const std::string& Language() {\n'
                   '  CHECK(IsManaged());\n'
                   '  return GetState().configuration->language;\n'
                   '}\n\n'
                   'const std::string& Timezone() {\n'
                   '  CHECK(IsManaged());\n'
                   '  return GetState().configuration->timezone;\n'
                   '}\n\n'
                   'const std::string& Color() {')


def common(source, replace):
    prefix, marker, tests = source.partition('test("cm_browser_bootstrap_unittests") {')
    if not marker:
        raise ValueError('Missing native bootstrap test target')
    if '"//base:i18n"' not in tests:
        tests = replace(tests, '    "//base",\n',
                        '    "//base",\n    "//base:i18n",\n    "//third_party/icu",\n')
    if '"//base/i18n:test_support"' not in tests:
        tests = replace(tests, '    "//base:i18n",\n',
                        '    "//base:i18n",\n    "//base/i18n:test_support",\n'
                        '    "//base/test:test_support",\n')
    return prefix + marker + tests


def edit(path, source, replace):
    if path == 'base/i18n/icubridge/default_icu_locale.h':
        source = replace(source, 'namespace blink {\nclass LocaleController;\n}',
                         'namespace blink {\nclass LocaleController;\n'
                         'class TimeZoneController;\n}')
        return replace(source, '  friend class ::blink::LocaleController;\n',
                       '  friend class ::blink::LocaleController;\n'
                       '  friend class ::blink::TimeZoneController;\n')
    if path == 'chrome/browser/chrome_content_browser_client.cc':
        source = replace(source, '''    int child_process_id) {
  crash_keys::AppendStringAnnotationsCommandLineSwitch(command_line);''', '''    int child_process_id) {
  if (cm_browser::IsManaged()) {
    const std::string type = command_line->GetSwitchValueASCII(switches::kProcessType);
    if (type == switches::kRendererProcess) {
      command_line->RemoveSwitch("cm-browser-timezone");
      command_line->AppendSwitchASCII("cm-browser-timezone", cm_browser::Timezone());
    } else if (type == switches::kGpuProcess) {
      command_line->RemoveSwitch("lang");
      command_line->AppendSwitchASCII("lang", cm_browser::Language());
    }
  }
  crash_keys::AppendStringAnnotationsCommandLineSwitch(command_line);''')
        return replace(source, 'std::string ChromeContentBrowserClient::GetApplicationLocale() {',
                       'std::string ChromeContentBrowserClient::GetApplicationLocale() {\n'
                       '  if (cm_browser::IsManaged()) {\n'
                       '    return cm_browser::Language();\n'
                       '  }')
    if path == 'chrome/browser/prefs/chrome_command_line_pref_store.cc':
        return replace(source,
                       '        {switches::kAcceptLang, language::prefs::kSelectedLanguages},',
                       '        {switches::kAcceptLang, language::prefs::kSelectedLanguages},\n'
                       '        {switches::kAcceptLang, language::prefs::kAcceptLanguages},')
    if path == 'chrome/renderer/chrome_content_renderer_client.cc':
        return replace(source, '  blink::WebAccountFingerprint::RequireConfiguration();',
                       '  CHECK(!base::CommandLine::ForCurrentProcess()\n'
                       '             ->GetSwitchValueASCII("cm-browser-timezone").empty());\n'
                       '  blink::WebAccountFingerprint::RequireConfiguration();')
    if path == 'ui/base/l10n/l10n_util_mac.mm':
        source = replace(source, '#import "base/check.h"',
                         '#import "base/check.h"\n#import "base/command_line.h"')
        return replace(source, '  // Chrome really only has one concept of locale,',
                       '  const std::string account_locale =\n'
                       '      base::CommandLine::ForCurrentProcess()->GetSwitchValueASCII("lang");\n'
                       '  if (!account_locale.empty()) {\n'
                       '    g_overridden_locale.Get() =\n'
                       '        l10n_util::CheckAndResolveLocale(account_locale).value_or("en-US");\n'
                       '    return;\n'
                       '  }\n\n'
                       '  // Chrome really only has one concept of locale,')
    if path == 'third_party/blink/renderer/core/timezone/timezone_controller.cc':
        source = replace(source, '#include "base/feature_list.h"',
                         '#include "base/feature_list.h"\n'
                         '#include "base/i18n/icubridge/default_icu_locale.h"\n'
                         '#include "base/i18n/tag_converters.h"\n'
                         '#include "base/no_destructor.h"')
        return replace(source, 'void TimeZoneController::Init() {',
                       '''void TimeZoneController::Init() {
  const auto* command = base::CommandLine::ForCurrentProcess();
  const std::string account_timezone = command->GetSwitchValueASCII("cm-browser-timezone");
  if (!account_timezone.empty()) {
    const std::string account_language = command->GetSwitchValueASCII("lang");
    // The tag must survive unchanged: ICU never remaps it to a host region.
    const auto language = base::i18n::GetLanguageTagFromString(account_language);
    CHECK(language && language->tag_string() == account_language);
    base::i18n::SetDefaultIcuLocale(base::i18n::DefaultIcuLocaleSetterKey(), *language);
    CHECK(base::i18n::GetDefaultIcuLocale() == *language);
    Thread::MainThread()->Scheduler()->ToMainThreadScheduler()->ForEachMainThreadIsolate(
        [](v8::Isolate* isolate) { isolate->LocaleConfigurationChangeNotification(); });
    auto result = SetTimeZoneOverride(String::FromUtf8(account_timezone));
    CHECK(result.status == TimeZoneOverrideStatus::kSuccess);
    CHECK(result.handle);
    static base::NoDestructor<std::unique_ptr<TimeZoneOverride>> account_override(
        std::move(result.handle));
    CHECK(*account_override);
  }''')
    if path == 'third_party/blink/renderer/platform/text/locale_mac.mm':
        # Form controls otherwise use the host's regional settings whenever the host
        # and the account share a language, and HTML-in-canvas makes them readable.
        source = replace(source, '#include "base/memory/ptr_util.h"',
                         '#include "base/command_line.h"\n#include "base/memory/ptr_util.h"')
        return replace(source, '  if (!WebTestSupport::IsRunningWebTest()) {',
                       '  if (!WebTestSupport::IsRunningWebTest() &&\n'
                       '      !base::CommandLine::ForCurrentProcess()->HasSwitch('
                       '"cm-browser-timezone")) {')
    raise ValueError('Unknown account regional source: ' + path)
