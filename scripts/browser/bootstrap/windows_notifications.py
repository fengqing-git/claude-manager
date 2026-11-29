"""Keep managed Windows notifications in a silent local bridge, as on macOS."""

PATH = "chrome/browser/notifications/notification_platform_bridge_win.cc"
PATHS = (PATH,)
BRIDGE = '''#if BUILDFLAG(IS_WIN)
namespace {
class CmLocalNotificationBridge final : public NotificationPlatformBridge {
 public:
  void Display(NotificationHandler::Type, Profile*,
               const message_center::Notification&,
               std::unique_ptr<NotificationCommon::Metadata>) override {}
  void Close(Profile*, const std::string&) override {}
  void GetDisplayed(Profile*,
                    GetDisplayedNotificationsCallback callback) const override {
    std::move(callback).Run(std::set<std::string>(), false);
  }
  void GetDisplayedForOrigin(
      Profile*, const GURL&,
      GetDisplayedNotificationsCallback callback) const override {
    std::move(callback).Run(std::set<std::string>(), false);
  }
  void SetReadyCallback(NotificationBridgeReadyCallback callback) override {
    std::move(callback).Run(true);
  }
  void DisplayServiceShutDown(Profile*) override {}
};
}  // namespace
#endif

'''


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous Windows notification anchor")
    return source.replace(before, after, 1)


def apply(path, source):
    if path != PATH:
        raise ValueError("Unknown Windows notification source: " + path)
    if "CmLocalNotificationBridge" in source:
        raise ValueError("The Windows local notification bridge is already present")
    source = once(source, '#include "chrome/common/chrome_switches.h"',
                  '#include "chrome/common/chrome_switches.h"\n'
                  '#include "build/build_config.h"\n'
                  '#if BUILDFLAG(IS_WIN)\n'
                  '#include "chrome/common/cm_browser_mode.h"\n#endif')
    anchor = ('// static\nstd::unique_ptr<NotificationPlatformBridge>\n'
              'NotificationPlatformBridge::Create() {\n')
    source = once(source, anchor, BRIDGE + anchor + '''#if BUILDFLAG(IS_WIN)
  if (cm_browser::IsManaged()) {
    return std::make_unique<CmLocalNotificationBridge>();
  }
#endif
''')
    anchor = ('bool NotificationPlatformBridge::CanHandleType(\n'
              '    NotificationHandler::Type notification_type) {\n')
    source = once(source, anchor, anchor + '''#if BUILDFLAG(IS_WIN)
  if (cm_browser::IsManaged()) {
    return true;
  }
#endif
''')
    anchor = 'bool NotificationPlatformBridgeWin::SystemNotificationEnabled() {\n'
    return once(source, anchor, anchor + '''#if BUILDFLAG(IS_WIN)
  // Keep the delegator on the silent bridge instead of the message center.
  if (cm_browser::IsManaged()) {
    return true;
  }
#endif
''')
