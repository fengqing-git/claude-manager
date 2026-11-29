"""Keep account memory and profile derivation shared by browser and renderer."""

PATHS = (
    "third_party/blink/public/common/BUILD.gn",
    "third_party/blink/common/BUILD.gn",
    "third_party/blink/renderer/platform/BUILD.gn",
    "third_party/blink/public/common/device_memory/approximated_device_memory.h",
    "third_party/blink/common/device_memory/approximated_device_memory.cc",
    "third_party/blink/renderer/platform/account_fingerprint.cc",
    "chrome/common/BUILD.gn",
    "chrome/common/cm_browser_mode.cc",
    "chrome/renderer/chrome_render_thread_observer.cc",
)


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous shared profile anchor")
    return source.replace(before, after, 1)


def apply(path, source):
    if path == "third_party/blink/public/common/BUILD.gn":
        if '"fingerprinting/account_profile_seed.h"' not in source:
            source = once(source, '    "device_memory/approximated_device_memory.h",',
                          '    "device_memory/approximated_device_memory.h",\n'
                          '    "fingerprinting/account_profile_seed.h",')
        return source
    if path == "third_party/blink/common/BUILD.gn":
        if '"fingerprinting/account_profile_seed.cc"' not in source:
            source = once(source, '    "device_memory/approximated_device_memory.cc",',
                          '    "device_memory/approximated_device_memory.cc",\n'
                          '    "fingerprinting/account_profile_seed.cc",')
        if '"//crypto"' not in source:
            source = once(source, '    "//build:chromecast_buildflags",',
                          '    "//build:chromecast_buildflags",\n    "//crypto",')
        return source
    if path == "third_party/blink/renderer/platform/BUILD.gn":
        before, marker, tests = source.partition('test("cm_account_fingerprint_unittests") {')
        if not marker:
            raise ValueError("Missing account fingerprint test target")
        if '"//third_party/blink/public/common"' not in tests:
            tests = once(tests, '    "//testing/gtest",',
                         '    "//testing/gtest",\n    "//third_party/blink/public/common",')
        return before + marker + tests
    if path.endswith("approximated_device_memory.h"):
        source = once(source, " private:\n", "  static void BLINK_COMMON_EXPORT ConfigureForAccount(float memory_gib);\n"
                      "  // Caps the web-visible value to the neutral account profile until\n"
                      "  // ConfigureForAccount(); account profiles derive from the host value.\n"
                      "  static void BLINK_COMMON_EXPORT ConfigureNeutralForAccount();\n"
                      "  static float BLINK_COMMON_EXPORT GetHostApproximatedDeviceMemory();\n\n private:\n")
        return once(source, "  static float approximated_device_memory_gb_;",
                    "  static float account_memory_gb_;\n  static float host_memory_gb_;\n"
                    "  static float approximated_device_memory_gb_;")
    if path.endswith("approximated_device_memory.cc"):
        source = once(source, "// static\nfloat ApproximatedDeviceMemory::approximated_device_memory_gb_ = 0.0;",
                      "// static\nfloat ApproximatedDeviceMemory::account_memory_gb_ = 0.0;\n\n"
                      "// static\nfloat ApproximatedDeviceMemory::host_memory_gb_ = 0.0;\n\n"
                      "// static\nfloat ApproximatedDeviceMemory::approximated_device_memory_gb_ = 0.0;")
        source = once(source, "// static\nvoid ApproximatedDeviceMemory::CalculateAndSetApproximatedDeviceMemory() {", """// static
void ApproximatedDeviceMemory::ConfigureForAccount(float memory_gib) {
  CHECK(memory_gib == 1 || memory_gib == 2 || memory_gib == 4 ||
        memory_gib == 8 || memory_gib == 16 || memory_gib == 32);
  CHECK(account_memory_gb_ == 0 || account_memory_gb_ == memory_gib);
  account_memory_gb_ = memory_gib;
  approximated_device_memory_gb_ = memory_gib;
}

// static
void ApproximatedDeviceMemory::ConfigureNeutralForAccount() {
  if (account_memory_gb_ > 0 || host_memory_gb_ > 0) {
    return;
  }
  host_memory_gb_ = approximated_device_memory_gb_;
  if (approximated_device_memory_gb_ > 8) {
    approximated_device_memory_gb_ = 8;
  }
}

// static
float ApproximatedDeviceMemory::GetHostApproximatedDeviceMemory() {
  return host_memory_gb_ > 0 ? host_memory_gb_ : approximated_device_memory_gb_;
}

// static
void ApproximatedDeviceMemory::CalculateAndSetApproximatedDeviceMemory() {
  if (account_memory_gb_ > 0) {
    approximated_device_memory_gb_ = account_memory_gb_;
    return;
  }""")
        return source
    if path.endswith("account_fingerprint.cc"):
        source = once(source, '#include "third_party/blink/public/platform/web_account_fingerprint.h"',
                      '#include "third_party/blink/public/common/device_memory/approximated_device_memory.h"\n'
                      '#include "third_party/blink/public/platform/web_account_fingerprint.h"')
        source = once(source, "  state.is_required = true;\n", """  state.is_required = true;
  ApproximatedDeviceMemory::Initialize();
  ApproximatedDeviceMemory::ConfigureNeutralForAccount();
""")
        return once(source, "  state.fingerprint.emplace(seed, algorithm_version);", """  ApproximatedDeviceMemory::Initialize();
  ApproximatedDeviceMemory::ConfigureForAccount(AccountProfileMemory(
      AccountProfileWord(seed, 0x4d454d31, 0),
      ApproximatedDeviceMemory::GetHostApproximatedDeviceMemory()));
  state.fingerprint.emplace(seed, algorithm_version);""")
    if path == "chrome/common/BUILD.gn":
        before, marker, tests = source.partition('test("cm_browser_bootstrap_unittests") {')
        if not marker:
            raise ValueError("Missing browser bootstrap test target")
        tests = once(tests, '    "//testing/gtest",',
                     '    "//testing/gtest",\n    "//third_party/blink/public/common",')
        return before + marker + tests
    if path.endswith("cm_browser_mode.cc"):
        source = once(source, '#include "chrome/common/cm_browser_ipc.h"',
                      '#include "chrome/common/cm_browser_ipc.h"\n'
                      '#include "third_party/blink/public/common/device_memory/approximated_device_memory.h"\n'
                      '#include "third_party/blink/public/common/fingerprinting/account_profile_seed.h"')
        source = once(source, "  GetState().configuration = std::move(configuration);", """  GetState().configuration = std::move(configuration);
  blink::ApproximatedDeviceMemory::Initialize();
  blink::ApproximatedDeviceMemory::ConfigureForAccount(blink::AccountProfileMemory(
      blink::AccountProfileWord(GetState().configuration->seed, 0x4d454d31, 0),
      blink::ApproximatedDeviceMemory::GetApproximatedDeviceMemory()));""")
        return once(source, '  command->AppendSwitch("use-mock-keychain");',
                    '  command->AppendSwitch("use-mock-keychain");\n'
                    '  command->AppendSwitch("use-fake-device-for-media-stream");')
    if path.endswith("chrome_render_thread_observer.cc"):
        source = once(source, '#include "third_party/blink/public/platform/web_account_fingerprint.h"',
                      '#include "third_party/blink/public/platform/web_account_fingerprint.h"\n'
                      '#include "third_party/blink/renderer/platform/fonts/font_cache.h"')
        return once(source, "  blink::WebAccountFingerprint::Configure(seed);",
                    "  blink::WebAccountFingerprint::Configure(seed);\n"
                    "  blink::FontCache::Get().Invalidate();")
    raise ValueError("Unknown shared account profile target")
