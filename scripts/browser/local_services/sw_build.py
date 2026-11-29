"""Keep revocation regression targets small enough to run with core validation."""

PATHS = ("chrome/common/BUILD.gn", "content/test/BUILD.gn")


def apply(path, source, once):
    if path == "chrome/common/BUILD.gn":
        marker = 'test("cm_browser_bootstrap_unittests") {\n  sources = [\n'
        return once(source, marker, marker +
                    '    "//net/base/cm_local_service_operation_unittest.cc",\n')
    if path == "content/test/BUILD.gn":
        return source + '''
test("cm_local_body_unittests") {
  sources = [
    "../common/service_worker/cm_local_service_body_relay.cc",
    "../common/service_worker/cm_local_service_body_relay.h",
    "../common/service_worker/cm_local_service_body_relay_unittest.cc",
  ]
  defines = [ "CONTENT_IMPLEMENTATION" ]
  deps = [
    "//base",
    "//base/test:run_all_unittests",
    "//base/test:test_support",
    "//mojo/core/embedder",
    "//mojo/public/cpp/system",
    "//net",
    "//testing/gtest",
  ]
}
'''
    raise ValueError("Unknown local-service regression build source: " + path)
