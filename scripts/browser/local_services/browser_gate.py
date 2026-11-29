"""Cover navigation, BFCache/prerender commits and persistent worker access."""

PATHS = ("chrome/browser/chrome_content_browser_client.cc",)


def apply(path, source, once):
    if path not in PATHS:
        raise ValueError("Unknown browser local-service gate source: " + path)
    source = once(source, '#include "chrome/browser/chrome_content_browser_client.h"',
                  '#include "chrome/browser/chrome_content_browser_client.h"\n'
                  '#include "chrome/browser/cm_lan_access_navigation.h"\n'
                  '#include "chrome/browser/cm_local_service_navigation.h"\n'
                  '#include "net/base/cm_local_service_url.h"')
    # Only loader-backed navigations reach the broker, so only they can carry its LAN refusal.
    source = once(source, "  CreateAndAddChromeThrottlesForNavigation(registry);",
                  "  cm_browser::AddLocalServiceNavigationThrottle(registry);\n"
                  "  cm_browser::AddLanAccessNavigationThrottle(registry);\n"
                  "  CreateAndAddChromeThrottlesForNavigation(registry);")
    source = once(source, "  CreateAndAddChromeThrottlesForCommitWithoutUrlLoader(registry);",
                  "  cm_browser::AddLocalServiceNavigationThrottle(registry);\n"
                  "  CreateAndAddChromeThrottlesForCommitWithoutUrlLoader(registry);")
    source = once(source, "  std::vector<std::unique_ptr<content::CommitDeferringCondition>> conditions;",
                  "  std::vector<std::unique_ptr<content::CommitDeferringCondition>> conditions;\n"
                  "  MaybeAddCondition(\n"
                  "      cm_browser::LocalServiceCommitCondition(*navigation_handle), &conditions);")
    return once(source, "  GURL first_party_url = top_frame_origin ? top_frame_origin->GetURL() : GURL();",
                "  if (cm_browser::IsManaged()) {\n"
                "    namespace local = net::cm_local_services;\n"
                "    std::optional<local::Origin> top;\n"
                "    if (top_frame_origin) { top = local::FromOrigin(*top_frame_origin); }\n"
                "    if (local::CurrentPolicy().BackgroundOperation(\n"
                "            local::FromUrl(scope), top) == local::Decision::kBlock) {\n"
                "      return content::AllowServiceWorkerResult::No();\n"
                "    }\n"
                "  }\n"
                "  GURL first_party_url = top_frame_origin ? top_frame_origin->GetURL() : GURL();")
