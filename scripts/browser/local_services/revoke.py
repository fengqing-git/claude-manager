"""Register scoped cancellation and wait for every process before policy ACK."""

PATHS = (
    "net/BUILD.gn",
    "third_party/blink/renderer/core/loader/build.gni",
    "third_party/blink/renderer/core/DEPS",
    "chrome/renderer/chrome_render_thread_observer.cc",
    "services/network/network_service.cc",
)


def apply(path, source, once):
    if path == "net/BUILD.gn":
        source = once(source, '    "base/cm_local_service_policy.h",',
                      '    "base/cm_local_service_policy.h",\n'
                      '    "base/cm_local_service_operation.h",\n'
                      '    "base/cm_local_service_operation.cc",')
        return once(source, '    "base/isolation_info_unittest.cc",',
                    '    "base/isolation_info_unittest.cc",\n'
                    '    "base/cm_local_service_operation_unittest.cc",')
    if path.endswith("/loader/build.gni"):
        return once(source, '  "cm_local_service_fetch.h",',
                    '  "cm_local_service_fetch.h",\n'
                    '  "cm_local_service_body_access.h",\n'
                    '  "cm_local_service_body_access.cc",')
    if path.endswith("/core/DEPS"):
        return once(source, '    "+net/base/cm_local_service_policy.h",',
                    '    "+net/base/cm_local_service_policy.h",\n'
                    '    "+net/base/cm_local_service_operation.h",')
    if path.endswith("/chrome_render_thread_observer.cc") or path.endswith("/network_service.cc"):
        anchor = '#include "net/base/cm_local_service_policy.h"'
        source = once(source, anchor, anchor + '\n#include "net/base/cm_local_service_operation.h"')
        return once(source, "  std::move(applied).Run(valid);", '''  net::cm_local_services::CancelStaleOperations(base::BindOnce(
      [](bool valid, decltype(applied) applied, bool cancelled) {
        if (!cancelled) {
          net::cm_local_services::CurrentPolicy().Revoke();
        }
        std::move(applied).Run(valid && cancelled);
      }, valid, std::move(applied)));''')
    raise ValueError("Unknown local-service revocation source: " + path)
