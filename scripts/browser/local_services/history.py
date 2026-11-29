"""Give only explicit toolbar/private-CDP history actions scoped provenance."""

PATHS = (
    "content/public/browser/navigation_controller.h",
    "content/public/browser/navigation_controller.cc",
    "content/browser/renderer_host/navigation_controller_impl.h",
    "content/browser/renderer_host/navigation_controller_impl.cc",
    "chrome/browser/ui/browser_commands.cc",
    "content/browser/devtools/protocol/page_handler.cc",
)


def apply(path, source, once):
    if path.endswith("/navigation_controller.h"):
        source = once(source, "  virtual void Reload(ReloadType reload_type, bool check_for_repost) = 0;",
                      "  virtual void ReloadWithCmLocalNavigation(ReloadType type, bool repost);\n"
                      "  virtual void Reload(ReloadType reload_type, bool check_for_repost) = 0;")
        return once(source, "  virtual WeakNavigationHandleVector GoBack() = 0;",
                    "  virtual WeakNavigationHandleVector GoBackWithCmLocalNavigation();\n"
                    "  virtual WeakNavigationHandleVector GoForwardWithCmLocalNavigation();\n"
                    "  virtual WeakNavigationHandleVector GoToIndexWithCmLocalNavigation(int index);\n"
                    "  virtual WeakNavigationHandleVector GoBack() = 0;")
    if path.endswith("/navigation_controller.cc"):
        return once(source, "namespace content {\n", '''namespace content {

void NavigationController::ReloadWithCmLocalNavigation(ReloadType type, bool repost) {
  Reload(type, repost);
}

NavigationController::WeakNavigationHandleVector
NavigationController::GoBackWithCmLocalNavigation() { return GoBack(); }

NavigationController::WeakNavigationHandleVector
NavigationController::GoForwardWithCmLocalNavigation() { return GoForward(); }

NavigationController::WeakNavigationHandleVector
NavigationController::GoToIndexWithCmLocalNavigation(int index) { return GoToIndex(index); }
''')
    if path.endswith("/navigation_controller_impl.h"):
        source = once(source, "  void Reload(ReloadType reload_type, bool check_for_repost) override;",
                      "  void ReloadWithCmLocalNavigation(ReloadType type, bool repost) override;\n"
                      "  void Reload(ReloadType reload_type, bool check_for_repost) override;")
        source = once(source, "  WeakNavigationHandleVector GoBack() override;",
                      "  WeakNavigationHandleVector GoBackWithCmLocalNavigation() override;\n"
                      "  WeakNavigationHandleVector GoForwardWithCmLocalNavigation() override;\n"
                      "  WeakNavigationHandleVector GoToIndexWithCmLocalNavigation(int index) override;\n"
                      "  WeakNavigationHandleVector GoBack() override;")
        return once(source, "  base::WeakPtrFactory<NavigationControllerImpl> weak_factory_{this};",
                    "  bool cm_local_history_navigation_ = false;\n"
                    "  bool cm_local_pending_reload_ = false;\n"
                    "  base::WeakPtrFactory<NavigationControllerImpl> weak_factory_{this};")
    if path.endswith("/navigation_controller_impl.cc"):
        if '#include "base/auto_reset.h"' not in source:
            source = once(source, '#include "content/browser/renderer_host/navigation_controller_impl.h"',
                          '#include "content/browser/renderer_host/navigation_controller_impl.h"\n'
                          '#include "base/auto_reset.h"')
        source = once(source, "NavigationController::WeakNavigationHandleVector\nNavigationControllerImpl::GoBack() {",
                      '''void NavigationControllerImpl::ReloadWithCmLocalNavigation(
    ReloadType type, bool repost) {
  base::AutoReset<bool> intent(&cm_local_history_navigation_, true);
  Reload(type, repost);
}

NavigationController::WeakNavigationHandleVector
NavigationControllerImpl::GoBackWithCmLocalNavigation() {
  base::AutoReset<bool> intent(&cm_local_history_navigation_, true);
  return GoBack();
}

NavigationController::WeakNavigationHandleVector
NavigationControllerImpl::GoForwardWithCmLocalNavigation() {
  base::AutoReset<bool> intent(&cm_local_history_navigation_, true);
  return GoForward();
}

NavigationController::WeakNavigationHandleVector
NavigationControllerImpl::GoToIndexWithCmLocalNavigation(int index) {
  base::AutoReset<bool> intent(&cm_local_history_navigation_, true);
  return GoToIndex(index);
}

NavigationController::WeakNavigationHandleVector
NavigationControllerImpl::GoBack() {''')
        source = once(source, "    pending_reload_ = reload_type;",
                      "    cm_local_pending_reload_ = cm_local_history_navigation_;\n"
                      "    pending_reload_ = reload_type;")
        source = once(source, "void NavigationControllerImpl::CancelPendingReload() {\n",
                      "void NavigationControllerImpl::CancelPendingReload() {\n"
                      "  cm_local_pending_reload_ = false;\n")
        source = once(source, "  Reload(pending_reload_, false);",
                      "  base::AutoReset<bool> intent(&cm_local_history_navigation_,\n"
                      "                               cm_local_pending_reload_);\n"
                      "  cm_local_pending_reload_ = false;\n"
                      "  Reload(pending_reload_, false);")
        return once(source, "  request->set_remove_extra_headers_on_cross_origin_redirect(\n"
                    "      entry->GetRemoveExtraHeadersOnCrossOriginRedirect());",
                    "  request->SetCmLocalBrowserNavigation(cm_local_history_navigation_);\n"
                    "  request->set_remove_extra_headers_on_cross_origin_redirect(\n"
                    "      entry->GetRemoveExtraHeadersOnCrossOriginRedirect());")
    if path.endswith("/browser_commands.cc"):
        source = once(source, "      new_tab->GetController().Reload(\n",
                      "      new_tab->GetController().ReloadWithCmLocalNavigation(\n")
        source = once(source, "web_contents->GetController().GoBack();",
                      "web_contents->GetController().GoBackWithCmLocalNavigation();")
        source = once(source, "tab->GetContents()->GetController().GoForward();",
                      "tab->GetContents()->GetController().GoForwardWithCmLocalNavigation();")
        source = once(source, "web_contents->GetController().GoForward();",
                      "web_contents->GetController().GoForwardWithCmLocalNavigation();")
        return once(source, "  controller->GoToIndex(index);",
                    "  controller->GoToIndexWithCmLocalNavigation(index);")
    if path.endswith("/page_handler.cc"):
        anchor = "    navigation_controller.Reload(reload_type, false);"
        if source.count(anchor) != 2:
            raise ValueError("Expected both private CDP reload branches")
        source = source.replace(anchor, "    navigation_controller.ReloadWithCmLocalNavigation(reload_type, false);")
        return once(source, "    controller.GoToIndex(i);",
                    "    controller.GoToIndexWithCmLocalNavigation(i);")
    raise ValueError("Unknown explicit local history source: " + path)
