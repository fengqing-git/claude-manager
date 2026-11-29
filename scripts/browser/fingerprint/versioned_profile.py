"""Carry the persisted account algorithm through managed renderer startup."""

PATHS = (
    "chrome/common/cm_browser_mode.cc",
    "chrome/common/renderer_configuration.mojom",
    "chrome/browser/profiles/renderer_updater.cc",
    "chrome/renderer/chrome_render_thread_observer.h",
    "chrome/renderer/chrome_render_thread_observer.cc",
)


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous account algorithm anchor")
    return source.replace(before, after, 1)


def apply(path, source):
    if path == PATHS[0]:
        return once(source, "const std::array<uint8_t, 32>& FingerprintSeed() {",
                    "unsigned FingerprintAlgorithm() {\n"
                    "  CHECK(IsManaged());\n"
                    "  return GetState().configuration->algorithm_version;\n"
                    "}\n\n"
                    "const std::array<uint8_t, 32>& FingerprintSeed() {")
    if path == PATHS[1]:
        return once(source, "      array<uint8, 32> cm_browser_seed,\n",
                    "      array<uint8, 32> cm_browser_seed,\n"
                    "      uint32 cm_browser_algorithm,\n")
    if path == PATHS[2]:
        return once(source, "      true, std::vector<uint8_t>(seed.begin(), seed.end()),",
                    "      true, std::vector<uint8_t>(seed.begin(), seed.end()),\n"
                    "      cm_browser::FingerprintAlgorithm(),")
    if path == PATHS[3]:
        return once(source, "      const std::vector<uint8_t>& cm_browser_seed,\n",
                    "      const std::vector<uint8_t>& cm_browser_seed,\n"
                    "      uint32_t cm_browser_algorithm,\n")
    if path == PATHS[4]:
        source = once(source, "    const std::vector<uint8_t>& cm_browser_seed,\n",
                      "    const std::vector<uint8_t>& cm_browser_seed,\n"
                      "    uint32_t cm_browser_algorithm,\n")
        return once(source, "  blink::WebAccountFingerprint::Configure(seed);",
                    "  CHECK(cm_browser_algorithm == 1u || cm_browser_algorithm == 2u)\n"
                    "      << \"CM_BROWSER_FINGERPRINT_ALGORITHMS_1_2_V1\";\n"
                    "  blink::WebAccountFingerprint::Configure(seed, cm_browser_algorithm);")
    raise ValueError("Unknown account algorithm source: " + path)
