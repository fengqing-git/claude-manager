"""Windows account font selection and source limits, outside the Mac layer.

Mac recipes and outputs stay byte-identical: these edits only run for the
Windows product layer. FontDataService is the renderer's real font path on
Windows; DWriteFontProxy keeps only local() unique-name matching there.
"""

from pathlib import Path

HERE = Path(__file__).resolve().parent
PLATFORM = "third_party/blink/renderer/platform/"
FONTS = PLATFORM + "fonts/"
HEADER = "third_party/blink/public/common/fingerprinting/account_windows_fonts.h"
SERVICE = "components/services/font_data/font_data_service_impl.cc"
SERVICE_BUILD = "components/services/font_data/BUILD.gn"
PROXY = "content/browser/renderer_host/dwrite_font_proxy_impl_win.cc"
ENUMERATION = "content/browser/font_access/font_enumeration_data_source_win.cc"
MODE = "chrome/common/cm_browser_mode.cc"
ADDITIONS = {
    HEADER: HERE / "account_windows_fonts.h",
    "third_party/blink/common/fingerprinting/account_windows_fonts.cc":
        HERE / "account_windows_fonts.cc",
    FONTS + "win/account_font_policy_win_test.cc":
        HERE / "account_font_policy_win_test.cc",
}
PATHS = (
    "third_party/blink/public/common/BUILD.gn",
    "third_party/blink/common/BUILD.gn",
    PLATFORM + "BUILD.gn",
    FONTS + "account_font_policy.cc",
    FONTS + "account_font_policy_test.cc",
    FONTS + "font_cache.cc",
    FONTS + "win/font_cache_skia_win.cc",
    SERVICE,
    SERVICE_BUILD,
    PROXY,
    ENUMERATION,
    MODE,
)
INCLUDE = '#include "' + HEADER + '"'


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("A Windows font anchor is absent or ambiguous: " + before[:80])
    return source.replace(before, after, 1)


def policy(source):
    source = once(source, '#include "third_party/blink/renderer/platform/account_fingerprint.h"',
                  '#include "build/build_config.h"\n'
                  '#include "third_party/blink/renderer/platform/account_fingerprint.h"\n'
                  '#if BUILDFLAG(IS_WIN)\n#include "base/strings/utf_string_conversions.h"\n'
                  + INCLUDE + '\n#endif')
    source = once(source, "namespace blink {\n\nnamespace {\n", """namespace blink {

#if BUILDFLAG(IS_WIN)

bool AccountAllowsSystemFontFamily(const AccountFingerprint& account,
                                   std::string_view family) {
  if (family.empty() || family.size() > 512) {
    return false;
  }
  const auto index = AccountWindowsOptionalFontIndex(family);
  return !index ||
         (account.ProfileWord(kAccountWindowsFontDomain, *index) & 1U) != 0;
}

bool AccountAllowsSystemFontPath(std::string_view path, bool) {
  return AccountWindowsFontPathAllowed(base::UTF8ToWide(path),
                                       AccountWindowsFontsDirectory());
}

#else

namespace {
""")
    return once(source, "}  // namespace blink", "#endif  // BUILDFLAG(IS_WIN)\n\n}  // namespace blink")


def policy_test(source):
    # The Mac family and path expectations do not describe Windows.
    source = once(source, "namespace blink {\nnamespace {\n",
                  "#if !BUILDFLAG(IS_WIN)\nnamespace blink {\nnamespace {\n")
    return once(source, "}  // namespace\n}  // namespace blink",
                "}  // namespace\n}  // namespace blink\n#endif  // !BUILDFLAG(IS_WIN)")


def font_cache(source):
    source = once(source, '#include "third_party/blink/renderer/platform/account_fingerprint.h"\n#if BUILDFLAG(IS_MAC)',
                  '#include "third_party/blink/renderer/platform/account_fingerprint.h"\n'
                  '#if BUILDFLAG(IS_WIN)\n'
                  '#include "third_party/blink/renderer/platform/fonts/account_font_policy.h"\n'
                  '#include "third_party/skia/include/core/SkString.h"\n'
                  '#endif\n#if BUILDFLAG(IS_MAC)')
    return once(source, "#if BUILDFLAG(IS_MAC)\n  if (platform_data && CurrentAccountFingerprintIfConfigured() &&\n"
                "      !AccountTrustedSystemFont(platform_data->CtFont(), false)) {",
                """#if BUILDFLAG(IS_WIN)
  // Direct matches fail closed here as well; glyph fallback does not pass here.
  if (platform_data) {
    if (const auto* account = CurrentAccountFingerprintIfConfigured()) {
      SkString family;
      platform_data->Typeface()->getFamilyName(&family);
      const std::string requested =
          creation_params.CreationType() == kCreateFontByFamily
              ? creation_params.Family().Utf8()
              : std::string();
      if (!AccountAllowsSystemFontFamily(
              *account, std::string_view(family.c_str(), family.size())) ||
          (!requested.empty() &&
           !AccountAllowsSystemFontFamily(*account, requested))) {
        return nullptr;
      }
    }
  }
#endif
#if BUILDFLAG(IS_MAC)
  if (platform_data && CurrentAccountFingerprintIfConfigured() &&
      !AccountTrustedSystemFont(platform_data->CtFont(), false)) {""")


def font_cache_win(source):
    source = once(source, '#include "third_party/blink/public/platform/web_font_prewarmer.h"',
                  '#include "third_party/blink/public/platform/web_font_prewarmer.h"\n'
                  '#include "third_party/blink/renderer/platform/account_fingerprint.h"')
    return once(source, """  const FontPlatformData* data =
      GetFontPlatformData(fallback_updated_font_description, create_by_family);
  if (!data || !data->FontContainsCharacter(codepoint)) {""",
                """  const FontPlatformData* data =
      GetFontPlatformData(fallback_updated_font_description, create_by_family);
  // The account mask covers direct matches only: the browser already chose this
  // face for the glyph, so it must not disappear when looked up by family.
  if (!data && CurrentAccountFingerprintIfConfigured()) {
    data = CreateFontPlatformDataForCharacter(
        skia::DefaultFontMgr().get(), codepoint,
        fallback_updated_font_description, family_name.c_str(),
        fallback_priority);
  }
  if (!data || !data->FontContainsCharacter(codepoint)) {""")


def service(source):
    source = once(source, "#include <windows.h>\n#endif  // BUILDFLAG(IS_WIN)",
                  "#include <windows.h>\n\n" + INCLUDE + "\n#endif  // BUILDFLAG(IS_WIN)")
    source = once(source, "constexpr SkFontStyle::Slant ConvertToFontStyle(mojom::TypefaceSlant slant) {",
                  """#if BUILDFLAG(IS_WIN)
bool ManagedSourceAllowed(const SkTypeface& typeface) {
  if (!blink::ManagedWindowsFontsEnabled()) {
    return true;
  }
  SkString path;
  typeface.getResourceName(&path);
  return !path.isEmpty() && blink::ManagedWindowsFontFileAllowed(
                                base::FilePath::FromUTF8Unsafe(path.c_str()));
}

bool ManagedFamilyAllowed(const SkTypeface& typeface) {
  if (!blink::ManagedWindowsFontsEnabled()) {
    return true;
  }
  SkString family;
  typeface.getFamilyName(&family);
  if (!blink::ManagedWindowsFontFamilyAllowed(
          std::string_view(family.c_str(), family.size()))) {
    return false;
  }
  bool allowed = true;
  SkTypeface::LocalizedStrings* names = typeface.createFamilyNameIterator();
  SkTypeface::LocalizedString name;
  while (allowed && names->next(&name)) {
    allowed = blink::ManagedWindowsFontFamilyAllowed(
        std::string_view(name.fString.c_str(), name.fString.size()));
  }
  names->unref();
  return allowed;
}
#endif  // BUILDFLAG(IS_WIN)

constexpr SkFontStyle::Slant ConvertToFontStyle(mojom::TypefaceSlant slant) {""")
    source = once(source, """  MatchResult result;
  result.typeface = font_manager_->matchFamilyStyle(family_name.c_str(), style);
""", """  MatchResult result;
#if BUILDFLAG(IS_WIN)
  if (blink::ManagedWindowsFontFamilyAllowed(family_name)) {
    result.typeface =
        font_manager_->matchFamilyStyle(family_name.c_str(), style);
  }
  if (result.typeface && (!ManagedFamilyAllowed(*result.typeface) ||
                          !ManagedSourceAllowed(*result.typeface))) {
    result.typeface = nullptr;
  }
#else
  result.typeface = font_manager_->matchFamilyStyle(family_name.c_str(), style);
#endif
""")
    source = once(source, """  sk_sp<SkTypeface> typeface = font_manager_->matchFamilyStyleCharacter(
      family_name.c_str(), sk_font_style, bcp47s_array.data(), bcp47s.size(),
      character);
""", """#if BUILDFLAG(IS_WIN)
  // A masked base family would otherwise answer for its own glyphs. Fallback
  // itself is not masked, but only protected system files may serve it.
  sk_sp<SkTypeface> typeface = font_manager_->matchFamilyStyleCharacter(
      blink::ManagedWindowsFontFamilyAllowed(family_name) ? family_name.c_str()
                                                          : "",
      sk_font_style, bcp47s_array.data(), bcp47s.size(), character);
  if (typeface && !ManagedSourceAllowed(*typeface)) {
    typeface = font_manager_->matchFamilyStyleCharacter(
        "", sk_font_style, bcp47s_array.data(), bcp47s.size(), character);
  }
#else
  sk_sp<SkTypeface> typeface = font_manager_->matchFamilyStyleCharacter(
      family_name.c_str(), sk_font_style, bcp47s_array.data(), bcp47s.size(),
      character);
#endif
""")
    source = once(source, """    SkString out;
    font_manager_->getFamilyName(i, &out);
    result.emplace_back(out.begin(), out.end());
""", """    SkString out;
    font_manager_->getFamilyName(i, &out);
#if BUILDFLAG(IS_WIN)
    if (blink::ManagedWindowsFontsEnabled()) {
      sk_sp<SkTypeface> face = font_manager_->matchFamilyStyle(
          out.c_str(), SkFontStyle::Normal());
      if (!face || !ManagedFamilyAllowed(*face) ||
          !ManagedSourceAllowed(*face) ||
          !blink::ManagedWindowsFontFamilyAllowed(
              std::string_view(out.c_str(), out.size()))) {
        continue;
      }
    }
#endif
    result.emplace_back(out.begin(), out.end());
""")
    source = once(source, """  sk_sp<SkTypeface> typeface = font_manager_->legacyMakeTypeface(
      family_name ? family_name->c_str() : nullptr, sk_font_style);
""", """#if BUILDFLAG(IS_WIN)
  const bool use_family =
      family_name && blink::ManagedWindowsFontFamilyAllowed(*family_name);
  sk_sp<SkTypeface> typeface = font_manager_->legacyMakeTypeface(
      use_family ? family_name->c_str() : nullptr, sk_font_style);
  if (typeface && !ManagedFamilyAllowed(*typeface)) {
    typeface = font_manager_->legacyMakeTypeface(nullptr, sk_font_style);
  }
#else
  sk_sp<SkTypeface> typeface = font_manager_->legacyMakeTypeface(
      family_name ? family_name->c_str() : nullptr, sk_font_style);
#endif
""")
    source = once(source, """  auto result = mojom::MatchFamilyNameResult::New();

  if (typeface) {
    if (!CheckMatchesRequiredStyle(""", """  auto result = mojom::MatchFamilyNameResult::New();

#if BUILDFLAG(IS_WIN)
  if (typeface && !ManagedSourceAllowed(*typeface)) {
    return nullptr;
  }
#endif

  if (typeface) {
    if (!CheckMatchesRequiredStyle(""")
    return once(source, """                                FontDataServiceIPC::kMatchLocalFont);

  if (local_font_matcher_) {""", """                                FontDataServiceIPC::kMatchLocalFont);

#if BUILDFLAG(IS_WIN)
  // Held off by cm_browser::Initialize(): this path reports only a file, not
  // the family the mask needs.
  if (blink::ManagedWindowsFontsEnabled()) {
    std::move(callback).Run(nullptr);
    return;
  }
#endif

  if (local_font_matcher_) {""")


def proxy(source):
    source = once(source, '#include "third_party/blink/public/common/font_unique_name_lookup/icu_fold_case_util.h"',
                  INCLUDE + '\n'
                  '#include "third_party/blink/public/common/font_unique_name_lookup/icu_fold_case_util.h"')
    source = once(source, "}  // namespace\n\nDWriteFontProxyImpl::DWriteFontProxyImpl()", """// The first font of `fonts` whose family and file a managed account may match.
UINT32 FirstManagedFont(IDWriteFontSet* fonts) {
  for (UINT32 index = 0; index < fonts->GetFontCount(); ++index) {
    mswr::ComPtr<IDWriteFontFaceReference> reference;
    mswr::ComPtr<IDWriteFontFace3> face3;
    mswr::ComPtr<IDWriteFontFace> face;
    mswr::ComPtr<IDWriteLocalizedStrings> names;
    std::wstring path;
    uint32_t ttc_index = 0;
    if (FAILED(fonts->GetFontFaceReference(index, &reference)) ||
        FAILED(reference->CreateFontFace(&face3)) ||
        FAILED(face3.As<IDWriteFontFace>(&face)) ||
        FAILED(FontFilePathAndTtcIndex(face.Get(), path, ttc_index)) ||
        !blink::ManagedWindowsFontFileAllowed(base::FilePath(path)) ||
        FAILED(face3->GetFamilyNames(&names))) {
      continue;
    }
    bool allowed = true;
    for (UINT32 name = 0; allowed && name < names->GetCount(); ++name) {
      UINT32 length = 0;
      std::wstring text;
      allowed = SUCCEEDED(names->GetStringLength(name, &length));
      if (allowed) {
        text.resize(length + 1);
        allowed = SUCCEEDED(names->GetString(name, text.data(), length + 1));
        text.resize(length);
      }
      allowed = allowed && blink::ManagedWindowsFontFamilyAllowed(
                               base::WideToUTF8(text));
    }
    if (allowed) {
      return index;
    }
  }
  return UINT32_MAX;
}

}  // namespace

DWriteFontProxyImpl::DWriteFontProxyImpl()""")
    # A managed renderer resolves families through FontDataService; only local() comes here.
    source = once(source, """                                     FindFamilyCallback callback) {
  InitializeDirectWrite();""", """                                     FindFamilyCallback callback) {
  if (blink::ManagedWindowsFontsEnabled()) {
    std::move(callback).Run(UINT32_MAX);
    return;
  }
  InitializeDirectWrite();""")
    source = once(source, """void DWriteFontProxyImpl::GetFamilyCount(GetFamilyCountCallback callback) {
  InitializeDirectWrite();""", """void DWriteFontProxyImpl::GetFamilyCount(GetFamilyCountCallback callback) {
  if (blink::ManagedWindowsFontsEnabled()) {
    std::move(callback).Run(0);
    return;
  }
  InitializeDirectWrite();""")
    source = once(source, """                                         GetFamilyNamesCallback callback) {
  InitializeDirectWrite();""", """                                         GetFamilyNamesCallback callback) {
  if (blink::ManagedWindowsFontsEnabled()) {
    std::move(callback).Run({});
    return;
  }
  InitializeDirectWrite();""")
    source = once(source, """    GetFontFileHandlesCallback callback) {
  InitializeDirectWrite();""", """    GetFontFileHandlesCallback callback) {
  if (blink::ManagedWindowsFontsEnabled()) {
    std::move(callback).Run({});
    return;
  }
  InitializeDirectWrite();""")
    source = once(source, """    MapCharactersCallback callback) {
  InitializeDirectWrite();""", """    MapCharactersCallback callback) {
  if (blink::ManagedWindowsFontsEnabled()) {
    std::move(callback).Run(blink::mojom::MapCharactersResult::New(
        UINT32_MAX, u"", text.length(), 0.0,
        blink::mojom::DWriteFontStyle::New(DWRITE_FONT_STYLE_NORMAL,
                                           DWRITE_FONT_STRETCH_NORMAL,
                                           DWRITE_FONT_WEIGHT_NORMAL)));
    return;
  }
  InitializeDirectWrite();""")
    source = once(source, """  mswr::ComPtr<IDWriteFontFaceReference> first_font;
  hr = filtered_set->GetFontFaceReference(0, &first_font);""", """  UINT32 selected_font = 0;
  if (blink::ManagedWindowsFontsEnabled()) {
    selected_font = FirstManagedFont(filtered_set.Get());
    if (selected_font == UINT32_MAX) {
      return;
    }
  }

  mswr::ComPtr<IDWriteFontFaceReference> first_font;
  hr = filtered_set->GetFontFaceReference(selected_font, &first_font);""")
    return source


def enumeration(source):
    source = once(source, '#include "content/browser/font_access/font_enumeration_cache.h"',
                  '#include "content/browser/font_access/font_enumeration_cache.h"\n'
                  '#include "content/browser/renderer_host/dwrite_font_file_util_win.h"')
    source = once(source, '#include "third_party/blink/public/common/font_access/font_enumeration_table.pb.h"',
                  '#include "third_party/blink/public/common/font_access/font_enumeration_table.pb.h"\n' + INCLUDE)
    source = once(source, """    std::optional<std::string> family_name = GetFamilyName(family.Get());
""", """    std::optional<std::string> family_name = GetFamilyName(family.Get());
    const bool managed = blink::ManagedWindowsFontsEnabled();
    if (managed &&
        (!family_name || !blink::ManagedWindowsFontFamilyAllowed(*family_name))) {
      continue;
    }
""")
    return once(source, """      // Skip this font if it's a simulation.
""", """      if (managed) {
        std::wstring path;
        uint32_t ttc_index = 0;
        if (FAILED(FontFilePathAndTtcIndex(font.Get(), path, ttc_index)) ||
            !blink::ManagedWindowsFontFileAllowed(base::FilePath(path))) {
          continue;
        }
      }

      // Skip this font if it's a simulation.
""")


def apply(path, source):
    if path == PATHS[0]:
        return once(source, '    "fingerprinting/account_profile_seed.h",',
                    '    "fingerprinting/account_profile_seed.h",\n'
                    '    "fingerprinting/account_windows_fonts.h",')
    if path == PATHS[1]:
        return once(source, '    "fingerprinting/account_profile_seed.cc",',
                    '    "fingerprinting/account_profile_seed.cc",\n'
                    '    "fingerprinting/account_windows_fonts.cc",')
    if path == PLATFORM + "BUILD.gn":
        prefix, marker, tests = source.partition('test("cm_account_fingerprint_unittests") {')
        if not marker:
            raise ValueError("Missing native account fingerprint tests")
        tests = once(tests, '  if (is_mac) {\n    frameworks = [ "CoreText.framework" ]\n  }',
                     '  libs = [ "dwrite.lib" ]')
        tests = once(tests, '    "fonts/account_font_policy_test.cc",',
                     '    "fonts/account_font_policy_test.cc",\n'
                     '    "fonts/win/account_font_policy_win_test.cc",')
        tests = once(tests, '    "//base/test:run_all_unittests",',
                     '    "//base/test:run_all_unittests",\n'
                     '    "//base/test:test_support",\n'
                     '    "//components/services/font_data:lib",\n'
                     '    "//components/services/font_data/public/mojom",\n'
                     '    "//skia",\n'
                     '    "//ui/gfx",')
        return prefix + marker + tests
    if path == FONTS + "account_font_policy.cc":
        return policy(source)
    if path == FONTS + "account_font_policy_test.cc":
        return policy_test(source)
    if path == FONTS + "font_cache.cc":
        return font_cache(source)
    if path == FONTS + "win/font_cache_skia_win.cc":
        return font_cache_win(source)
    if path == SERVICE:
        return service(source)
    if path == SERVICE_BUILD:
        return once(source, '    "//mojo/public/cpp/system",\n    "//ui/gfx",\n  ]\n\n  public_deps',
                    '    "//mojo/public/cpp/system",\n'
                    '    "//third_party/blink/public/common",\n'
                    '    "//ui/gfx",\n  ]\n\n  public_deps')
    if path == PROXY:
        return proxy(source)
    if path == ENUMERATION:
        return enumeration(source)
    if path == MODE:
        source = once(source, '#include "third_party/blink/public/common/fingerprinting/account_profile_seed.h"',
                      '#include "third_party/blink/public/common/fingerprinting/account_profile_seed.h"\n'
                      '#if BUILDFLAG(IS_WIN)\n' + INCLUDE + '\n#endif')
        return once(source, "  blink::ConfigureAccountMediaProfile(GetState().configuration->seed);",
                    "  blink::ConfigureAccountMediaProfile(GetState().configuration->seed);\n"
                    "#if BUILDFLAG(IS_WIN)\n"
                    "  blink::ConfigureManagedWindowsFonts(GetState().configuration->seed);\n"
                    "#endif")
    raise ValueError("Unknown Windows font source: " + path)
