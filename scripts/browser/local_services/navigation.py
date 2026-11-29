"""Carry explicit browser UI / private CDP navigation intent on trusted fields."""

PATHS = (
    "content/public/browser/navigation_controller.h",
    "content/public/browser/navigation_handle.h",
    "content/public/browser/navigation_handle.cc",
    "content/browser/renderer_host/navigation_request.h",
    "content/browser/renderer_host/navigation_request.cc",
    "content/browser/renderer_host/navigation_request_info.h",
    "content/browser/renderer_host/navigation_request_info.cc",
    "content/browser/renderer_host/navigation_controller_impl.cc",
    "content/browser/loader/navigation_url_loader_impl.cc",
    "content/browser/devtools/protocol/page_handler.cc",
    "chrome/browser/ui/navigator/browser_navigator_params.h",
    "chrome/browser/ui/navigator/browser_navigator_params_utils.cc",
    "chrome/browser/ui/browser_commands.cc",
    "chrome/browser/cm_browser_control.cc",
    "services/network/public/cpp/resource_request.h",
    "services/network/public/cpp/resource_request.cc",
    "services/network/public/cpp/url_request_mojom_traits.h",
    "services/network/public/cpp/url_request_mojom_traits.cc",
    "services/network/public/mojom/url_request.mojom",
    "services/network/url_loader_util.cc",
    "net/url_request/url_request.h",
)


def apply(path, source, once):
    if path.endswith("/navigation_controller.h") or path.endswith("/browser_navigator_params.h"):
        return once(source, "  " + ("  " if path.endswith("/navigation_controller.h") else "") +
                    "bool is_renderer_initiated = false;",
                    "  " + ("  " if path.endswith("/navigation_controller.h") else "") +
                    "bool cm_local_browser_navigation = false;\n" +
                    "  " + ("  " if path.endswith("/navigation_controller.h") else "") +
                    "bool is_renderer_initiated = false;")
    if path.endswith("/navigation_handle.h"):
        return once(source, "  virtual bool IsRendererInitiated() = 0;",
                    "  virtual bool IsCmLocalBrowserNavigation() const;\n"
                    "  virtual bool IsRendererInitiated() = 0;")
    if path.endswith("/navigation_handle.cc"):
        return once(source, "namespace content {\n", "namespace content {\n\n"
                    "bool NavigationHandle::IsCmLocalBrowserNavigation() const {\n"
                    "  return false;\n}\n")
    if path.endswith("/navigation_request.h"):
        source = once(source, "  bool IsRendererInitiated() override;",
                      "  bool IsCmLocalBrowserNavigation() const override;\n"
                      "  void SetCmLocalBrowserNavigation(bool trusted);\n"
                      "  bool IsRendererInitiated() override;")
        return once(source, "  base::WeakPtrFactory<NavigationRequest> weak_factory_{this};",
                    "  bool cm_local_browser_navigation_ = false;\n"
                    "  base::WeakPtrFactory<NavigationRequest> weak_factory_{this};")
    if path.endswith("/navigation_request.cc"):
        source = once(source, "bool NavigationRequest::IsRendererInitiated() {",
                      "bool NavigationRequest::IsCmLocalBrowserNavigation() const {\n"
                      "  return cm_local_browser_navigation_;\n}\n\n"
                      "void NavigationRequest::SetCmLocalBrowserNavigation(bool trusted) {\n"
                      "  cm_local_browser_navigation_ = trusted && !IsRendererInitiated() &&\n"
                      "      frame_tree_node_->IsOutermostMainFrame();\n}\n\n"
                      "bool NavigationRequest::IsRendererInitiated() {")
        return once(source, "          force_no_https_upgrade_, is_visible),",
                    "          force_no_https_upgrade_, is_visible,\n"
                    "          cm_local_browser_navigation_),")
    if path.endswith("/navigation_request_info.h"):
        source = once(source, "      bool is_visible);",
                      "      bool is_visible,\n"
                      "      bool cm_local_browser_navigation = false);")
        return once(source, "  const net::IsolationInfo isolation_info;",
                    "  const net::IsolationInfo isolation_info;\n"
                    "  const bool cm_local_browser_navigation;")
    if path.endswith("/navigation_request_info.cc"):
        source = once(source, "    bool is_visible)",
                      "    bool is_visible,\n    bool cm_local_browser_navigation)")
        return once(source, "      isolation_info(isolation_info),",
                    "      isolation_info(isolation_info),\n"
                    "      cm_local_browser_navigation(cm_local_browser_navigation),")
    if path.endswith("/navigation_controller_impl.cc"):
        return once(source, "  // NavigationRequest::Create() always returns a newly created request.\n"
                    "  CHECK(navigation_request);",
                    "  // NavigationRequest::Create() always returns a newly created request.\n"
                    "  CHECK(navigation_request);\n"
                    "  navigation_request->SetCmLocalBrowserNavigation(\n"
                    "      params.cm_local_browser_navigation);")
    if path.endswith("/navigation_url_loader_impl.cc"):
        return once(source, "  new_request->is_outermost_main_frame = request_info.is_outermost_main_frame;",
                    "  new_request->trusted_params->cm_local_browser_navigation =\n"
                    "      request_info.cm_local_browser_navigation;\n"
                    "  new_request->is_outermost_main_frame = request_info.is_outermost_main_frame;")
    if path.endswith("/page_handler.cc"):
        return once(source, "  NavigationController::LoadURLParams params(gurl);",
                    "  NavigationController::LoadURLParams params(gurl);\n"
                    "  params.cm_local_browser_navigation = true;")
    if path.endswith("/browser_navigator_params_utils.cc"):
        return once(source, "  load_url_params.is_renderer_initiated = params->is_renderer_initiated;",
                    "  load_url_params.cm_local_browser_navigation =\n"
                    "      params->cm_local_browser_navigation;\n"
                    "  load_url_params.is_renderer_initiated = params->is_renderer_initiated;")
    if path.endswith("/browser_commands.cc"):
        return once(source, "  params.disposition = location_bar->navigation_params().disposition;",
                    "  params.cm_local_browser_navigation = true;\n"
                    "  params.disposition = location_bar->navigation_params().disposition;")
    if path.endswith("/cm_browser_control.cc"):
        return once(source, "  NavigateParams params(profile, url, ui::PAGE_TRANSITION_AUTO_TOPLEVEL);",
                    "  NavigateParams params(profile, url, ui::PAGE_TRANSITION_AUTO_TOPLEVEL);\n"
                    "  params.cm_local_browser_navigation = true;")
    if path.endswith("/resource_request.h"):
        return once(source, "    bool disable_secure_dns = false;",
                    "    bool cm_local_browser_navigation = false;\n"
                    "    bool disable_secure_dns = false;")
    if path.endswith("/resource_request.cc"):
        source = once(source, "  isolation_info = other.isolation_info;",
                      "  cm_local_browser_navigation = other.cm_local_browser_navigation;\n"
                      "  isolation_info = other.isolation_info;")
        return once(source, "  return isolation_info.IsEqualForTesting(other.isolation_info) &&",
                    "  return cm_local_browser_navigation == other.cm_local_browser_navigation &&\n"
                    "         isolation_info.IsEqualForTesting(other.isolation_info) &&")
    if path.endswith("/url_request_mojom_traits.h"):
        return once(source, "  static bool disable_secure_dns(\n",
                    "  static bool cm_local_browser_navigation(\n"
                    "      const network::ResourceRequest::TrustedParams& params) {\n"
                    "    return params.cm_local_browser_navigation;\n  }\n"
                    "  static bool disable_secure_dns(\n")
    if path.endswith("/url_request_mojom_traits.cc"):
        return once(source, "  out->disable_secure_dns = data.disable_secure_dns();",
                    "  out->cm_local_browser_navigation = data.cm_local_browser_navigation();\n"
                    "  out->disable_secure_dns = data.disable_secure_dns();")
    if path.endswith("/url_request.mojom"):
        return once(source, "struct TrustedUrlRequestParams {\n",
                    "struct TrustedUrlRequestParams {\n"
                    "  bool cm_local_browser_navigation = false;\n")
    if path.endswith("/url_loader_util.cc"):
        return once(source, "  url_request.set_method(request.method);",
                    "  url_request.set_cm_local_browser_navigation(\n"
                    "      factory_params.is_trusted && request.trusted_params &&\n"
                    "      request.trusted_params->cm_local_browser_navigation &&\n"
                    "      request.mode == mojom::RequestMode::kNavigate &&\n"
                    "      request.is_outermost_main_frame);\n"
                    "  url_request.set_method(request.method);")
    if path.endswith("/url_request.h"):
        source = once(source, "  const IsolationInfo& isolation_info() const { return isolation_info_; }",
                      "  bool cm_local_browser_navigation() const {\n"
                      "    return cm_local_browser_navigation_;\n  }\n"
                      "  void set_cm_local_browser_navigation(bool trusted) {\n"
                      "    cm_local_browser_navigation_ = trusted;\n  }\n"
                      "  const IsolationInfo& isolation_info() const { return isolation_info_; }")
        return once(source, "  IsolationInfo isolation_info_;",
                    "  bool cm_local_browser_navigation_ = false;\n"
                    "  IsolationInfo isolation_info_;")
    raise ValueError("Unknown local navigation source: " + path)
