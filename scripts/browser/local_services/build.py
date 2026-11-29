"""Register the common local-service sources in existing native targets."""

PATHS = (
    "chrome/common/BUILD.gn",
    "third_party/blink/renderer/core/BUILD.gn",
    "third_party/blink/renderer/core/loader/build.gni",
    "third_party/blink/renderer/core/DEPS",
)


def apply(path, source, once):
    if path == "chrome/common/BUILD.gn":
        anchor = '    ":cm_browser_diagnostic_buildflags",'
        if source.count(anchor) != 2:
            raise ValueError("Expected common and standalone bootstrap targets")
        source = source.replace(anchor, anchor + '\n    "//net",')
        return once(source, '    "//sandbox/policy/mojom",',
                    '    "//sandbox/policy/mojom",\n'
                    '    "//services/network/public/mojom",')
    if path == "third_party/blink/renderer/core/BUILD.gn":
        anchor = '    ":xml_ffi",'
        if source.count(anchor) != 2:
            raise ValueError("Expected both Blink core source groups")
        return source.replace(anchor, anchor + '\n    "//net",')
    if path.endswith("/loader/build.gni"):
        return once(source, '  "base_fetch_context.h",',
                    '  "base_fetch_context.h",\n  "cm_local_service_fetch.h",')
    if path.endswith("/core/DEPS"):
        return once(source, '    "+net/base/net_errors.h",',
                    '    "+net/base/net_errors.h",\n'
                    '    "+net/base/cm_local_service_url.h",\n'
                    '    "+net/base/cm_local_service_policy.h",')
    raise ValueError("Unknown local-service build source: " + path)
