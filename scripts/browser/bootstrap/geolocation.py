"""Use the account source exclusively while keeping website permissions."""

INPUTS = (
    "chrome/browser/chrome_content_browser_client.h",
    "chrome/browser/chrome_content_browser_client.cc",
    "chrome/browser/permissions/permission_manager_factory.cc",
    "chrome/browser/permissions/system/system_permission_settings_mac.cc",
    "components/embedder_support/permission_context_utils.h",
    "components/embedder_support/permission_context_utils.cc",
    "content/browser/geolocation/geolocation_service_impl.cc",
    "services/device/BUILD.gn",
)


def mode(source, replace):
    if '  command->AppendSwitch("cm-browser-account-geolocation");' not in source:
        source = replace(source, '  command->AppendSwitch("no-first-run");',
                         '  command->AppendSwitch("cm-browser-account-geolocation");\n'
                         '  command->AppendSwitch("no-first-run");')
    if 'std::optional<std::array<double, 3>> Geolocation()' in source:
        return source
    return replace(source, 'const std::string& Color() {',
                   '''std::optional<std::array<double, 3>> Geolocation() {
  CHECK(IsManaged());
  const auto& configuration = *GetState().configuration;
  if (!configuration.geo_latitude) {
    return std::nullopt;
  }
  return std::array{*configuration.geo_latitude, *configuration.geo_longitude,
                    *configuration.geo_accuracy};
}

const std::string& Color() {''')


def common(source, replace):
    prefix, marker, tests = source.partition('test("cm_browser_bootstrap_unittests") {')
    if not marker:
        raise ValueError('Missing native bootstrap test target')
    if '    "cm_browser_geolocation.cc",' not in prefix:
        prefix = replace(prefix, '    "cm_browser_config.cc",',
                         '    "cm_browser_config.cc",\n'
                         '    "cm_browser_geolocation.cc",\n'
                         '    "cm_browser_geolocation.h",')
    if '    "//services/device/public/cpp/geolocation",' not in prefix:
        prefix = replace(prefix, '    "//base:i18n",',
                         '    "//base:i18n",\n'
                         '    "//services/device/public/cpp/geolocation",')
    return prefix + marker + tests


def edit(path, source, replace):
    if path == 'content/browser/geolocation/geolocation_service_impl.cc':
        source = replace(source, '#include "base/check.h"',
                         '#include "base/check.h"\n'
                         '#include "base/command_line.h"\n'
                         '#include "base/no_destructor.h"')
        source = replace(source, '#include "content/public/browser/browser_context.h"',
                         '#include "content/public/browser/browser_context.h"\n'
                         '#include "content/public/browser/device_service.h"')
        source = replace(source, '#include "mojo/public/cpp/bindings/callback_helpers.h"',
                         '#include "mojo/public/cpp/bindings/callback_helpers.h"\n'
                         '#include "mojo/public/cpp/bindings/remote.h"\n'
                         '#include "services/device/public/mojom/geolocation_control.mojom.h"')
        return replace(source, '''    std::move(callback).Run(blink::mojom::PermissionStatus::DENIED);
    return;
  }

  requesting_origin_ =''', '''    std::move(callback).Run(blink::mojom::PermissionStatus::DENIED);
    return;
  }

  if (base::CommandLine::ForCurrentProcess()->HasSwitch("cm-browser-account-geolocation")) {
    // Permission overrides can bypass the UI delegate's device notification.
    static base::NoDestructor<mojo::Remote<device::mojom::GeolocationControl>> control;
    if (!control->is_bound() || !control->is_connected()) {
      control->reset();
      GetDeviceService().BindGeolocationControl(control->BindNewPipeAndPassReceiver());
    }
    (*control)->UserDidOptIntoLocationServices();
  }

  requesting_origin_ =''')
    if path == 'chrome/browser/chrome_content_browser_client.h':
        return replace(source, '  std::string GetGeolocationApiKey() override;',
                       '  std::unique_ptr<device::LocationProvider>\n'
                       '  OverrideSystemLocationProvider() override;\n'
                       '  std::string GetGeolocationApiKey() override;')
    if path == 'chrome/browser/chrome_content_browser_client.cc':
        source = replace(source, '#include "chrome/common/cm_browser_mode.h"',
                         '#include "chrome/common/cm_browser_mode.h"\n'
                         '#include "chrome/common/cm_browser_geolocation.h"')
        source = replace(source, 'std::string ChromeContentBrowserClient::GetGeolocationApiKey() {',
                         '''std::unique_ptr<device::LocationProvider>
ChromeContentBrowserClient::OverrideSystemLocationProvider() {
  return cm_browser::IsManaged()
      ? cm_browser::CreateAccountGeolocationProvider(cm_browser::Geolocation())
      : nullptr;
}

std::string ChromeContentBrowserClient::GetGeolocationApiKey() {''')
        return replace(source, '''ChromeContentBrowserClient::GetGeolocationSystemPermissionManager() {
  return''', '''ChromeContentBrowserClient::GetGeolocationSystemPermissionManager() {
  if (cm_browser::IsManaged()) {
    return nullptr;
  }
  return''')
    if path == 'chrome/browser/permissions/permission_manager_factory.cc':
        source = replace(source, '#include "chrome/browser/geolocation/geolocation_permission_context_delegate.h"',
                         '#include "chrome/browser/geolocation/geolocation_permission_context_delegate.h"\n'
                         '#include "chrome/common/cm_browser_mode.h"')
        source = replace(source, '  if (features::IsOsLevelGeolocationPermissionSupportEnabled()) {',
                       '  if (features::IsOsLevelGeolocationPermissionSupportEnabled() &&\n'
                       '      !cm_browser::IsManaged()) {')
        return replace(source, '  embedder_support::PermissionContextDelegates delegates;',
                       '  embedder_support::PermissionContextDelegates delegates;\n'
                       '  delegates.use_system_geolocation_permission = !cm_browser::IsManaged();')
    if path == 'components/embedder_support/permission_context_utils.h':
        return replace(source, '  std::unique_ptr<permissions::GeolocationPermissionContext::Delegate>',
                       '  bool use_system_geolocation_permission = true;\n'
                       '  std::unique_ptr<permissions::GeolocationPermissionContext::Delegate>')
    if path == 'components/embedder_support/permission_context_utils.cc':
        return replace(source, '  if (features::IsOsLevelGeolocationPermissionSupportEnabled()) {',
                       '  if (features::IsOsLevelGeolocationPermissionSupportEnabled() &&\n'
                       '      delegates.use_system_geolocation_permission) {')
    if path == 'chrome/browser/permissions/system/system_permission_settings_mac.cc':
        source = replace(source, '#include "chrome/browser/permissions/system/system_permission_settings.h"',
                         '#include "chrome/browser/permissions/system/system_permission_settings.h"\n'
                         '#include "chrome/common/cm_browser_mode.h"')
        for method, value in [('CanPrompt', 'false'), ('IsDenied', 'false'), ('IsAllowed', 'true')]:
            anchor = f'  bool {method}(ContentSettingsType type) override {{'
            source = replace(source, anchor, anchor + '\n'
                             '    if (type == ContentSettingsType::GEOLOCATION && cm_browser::IsManaged()) {\n'
                             f'      return {value};\n    }}')
        for anchor, body in [
            ('  void OpenSystemSettings(content::WebContents* web_contents,\n'
             '                          ContentSettingsType type) override {', 'return;'),
            ('  void Request(ContentSettingsType type,\n'
             '               SystemPermissionResponseCallback callback) override {',
             'std::move(callback).Run();\n      return;'),
        ]:
            source = replace(source, anchor, anchor + '\n'
                             '    if (type == ContentSettingsType::GEOLOCATION && cm_browser::IsManaged()) {\n'
                             '      ' + body + '\n    }')
        return source
    if path == 'services/device/BUILD.gn':
        return source + '''
test("cm_browser_geolocation_unittests") {
  sources = [
    "//chrome/common/cm_browser_geolocation.cc",
    "//chrome/common/cm_browser_geolocation_test.cc",
  ]
  deps = [
    "//base",
    "//base/test:run_all_unittests",
    "//base/test:test_support",
    "//services/device/geolocation",
    "//services/device/public/cpp/geolocation",
    "//services/device/public/mojom",
    "//testing/gtest",
  ]
}
'''
    raise ValueError('Unknown account geolocation source: ' + path)
