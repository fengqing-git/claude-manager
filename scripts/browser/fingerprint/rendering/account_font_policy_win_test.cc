// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include <windows.h>

#include <dwrite.h>
#include <wrl/client.h>

#include <array>
#include <memory>
#include <set>
#include <string>
#include <vector>

#include "base/check.h"
#include "base/files/file_path.h"
#include "base/files/file_util.h"
#include "base/files/scoped_temp_dir.h"
#include "base/numerics/safe_conversions.h"
#include "base/strings/string_util.h"
#include "base/strings/utf_string_conversions.h"
#include "base/test/bind.h"
#include "components/services/font_data/font_data_service_impl.h"
#include "skia/ext/font_utils.h"
#include "testing/gtest/include/gtest/gtest.h"
#include "third_party/blink/public/common/fingerprinting/account_windows_fonts.h"
#include "third_party/blink/renderer/platform/account_fingerprint.h"
#include "third_party/blink/renderer/platform/fonts/account_font_policy.h"
#include "third_party/skia/include/core/SkData.h"
#include "third_party/skia/include/core/SkFontMgr.h"
#include "third_party/skia/include/core/SkStream.h"
#include "third_party/skia/include/core/SkString.h"
#include "third_party/skia/include/core/SkTypeface.h"
#include "ui/gfx/win/direct_write.h"

namespace blink {
namespace {

namespace mojom = font_data_service::mojom;

constexpr auto kOptionalFamilies = std::to_array<const char*>(
    {"Bahnschrift", "Candara", "Cascadia Code", "Cascadia Mono",
     "Comic Sans MS", "Constantia", "Corbel", "Franklin Gothic Medium",
     "Gabriola", "Impact", "Ink Free", "Palatino Linotype", "Segoe Print",
     "Segoe Script", "Sitka Text", "Sylfaen", "Trebuchet MS"});

constexpr auto kRequiredFamilies = std::to_array<const char*>(
    {"Arial", "Times New Roman", "Courier New", "Segoe UI", "Segoe UI Light",
     "Segoe UI Semibold", "Segoe UI Variable", "Segoe UI Emoji",
     "Segoe UI Symbol", "Segoe UI Historic", "Microsoft JhengHei",
     "Microsoft JhengHei UI", "Microsoft YaHei", "Microsoft YaHei UI",
     "Malgun Gothic", "MS Gothic", "MS UI Gothic", "SimSun", "NSimSun",
     "Tahoma", "Verdana", "Consolas", "Georgia", "Calibri", "Cambria",
     "Microsoft Sans Serif", "Nirmala UI", "Ebrima", "Gadugi", "Leelawadee UI",
     "Myanmar Text", "Javanese Text", "Mongolian Baiti", "Microsoft Himalaya",
     "MV Boli", "Microsoft Yi Baiti", "Yu Gothic", "SimHei", "Noto Sans TC"});

std::array<uint8_t, 32> Seed(uint32_t value) {
  std::array<uint8_t, 32> seed = {};
  for (size_t index = 0; index < 4; ++index) {
    seed[index] = static_cast<uint8_t>(value >> (index * 8));
  }
  seed[31] = 0xa5;
  return seed;
}

std::set<std::string> HiddenFamilies(const std::array<uint8_t, 32>& seed) {
  std::set<std::string> hidden;
  for (const char* family : kOptionalFamilies) {
    if (!AccountWindowsFontFamilyAllowed(seed, family)) {
      hidden.insert(family);
    }
  }
  return hidden;
}

// The first seed whose selection hides (or keeps) the family.
std::array<uint8_t, 32> SeedWhere(const char* family, bool allowed) {
  for (uint32_t value = 0; value < 4096; ++value) {
    if (AccountWindowsFontFamilyAllowed(Seed(value), family) == allowed) {
      return Seed(value);
    }
  }
  ADD_FAILURE() << family;
  return Seed(0);
}

class ManagedFonts {
 public:
  explicit ManagedFonts(const std::array<uint8_t, 32>& seed) {
    ResetManagedWindowsFontsForTesting();
    ConfigureManagedWindowsFonts(seed);
  }
  ~ManagedFonts() { ResetManagedWindowsFontsForTesting(); }
};

class ServiceProbe {
 public:
  ServiceProbe() : service_(CreateService()) {}

  std::string Family(mojom::MatchFamilyNameResultPtr result) {
    if (!result || !result->typeface_data) {
      return std::string();
    }
    sk_sp<SkData> data;
    if (result->typeface_data->is_font_file()) {
      base::File file =
          std::move(result->typeface_data->get_font_file()->file_handle);
      std::vector<uint8_t> bytes(base::checked_cast<size_t>(file.GetLength()));
      if (!file.ReadAndCheck(0, bytes)) {
        return std::string();
      }
      data = SkData::MakeWithCopy(bytes.data(), bytes.size());
    } else {
      auto mapping = result->typeface_data->get_region().Map();
      data = SkData::MakeWithCopy(mapping.memory(), mapping.size());
    }
    sk_sp<SkTypeface> typeface = skia::DefaultFontMgr()->makeFromData(
        std::move(data), result->ttc_index);
    SkString name;
    if (typeface) {
      typeface->getFamilyName(&name);
    }
    return std::string(name.c_str());
  }

  std::string Direct(const std::string& family) {
    mojom::MatchFamilyNameResponsePtr response;
    service_->MatchFamilyName(
        family, Style(),
        base::BindLambdaForTesting(
            [&response](mojom::MatchFamilyNameResponsePtr value) {
              response = std::move(value);
            }));
    if (!response || !response->is_result()) {
      return std::string();
    }
    return Family(std::move(response->get_result()));
  }

  std::string Character(const std::string& family, int32_t character) {
    mojom::MatchFamilyNameResultPtr result;
    service_->MatchFamilyNameCharacter(
        family, Style(), {"en"}, character,
        base::BindLambdaForTesting(
            [&result](mojom::MatchFamilyNameResultPtr value) {
              result = std::move(value);
            }));
    return Family(std::move(result));
  }

  std::string Legacy(const std::string& family) {
    mojom::MatchFamilyNameResultPtr result;
    service_->LegacyMakeTypeface(
        family, Style(),
        base::BindLambdaForTesting(
            [&result](mojom::MatchFamilyNameResultPtr value) {
              result = std::move(value);
            }));
    return Family(std::move(result));
  }

  bool LocalFontFound(const std::string& name) {
    mojom::MatchFamilyNameResultPtr result;
    service_->MatchLocalFont(
        name, base::BindLambdaForTesting(
                  [&result](mojom::MatchFamilyNameResultPtr value) {
                    result = std::move(value);
                  }));
    return !!result;
  }

  std::vector<std::string> Names() {
    std::vector<std::string> names;
    service_->GetAllFamilyNames(base::BindLambdaForTesting(
        [&names](const std::vector<std::string>& value) { names = value; }));
    return names;
  }

 private:
  static mojom::TypefaceStylePtr Style() {
    auto style = mojom::TypefaceStyle::New();
    style->weight = 400;
    style->width = 5;
    style->slant = mojom::TypefaceSlant::kRoman;
    return style;
  }

  // The browser installs its DirectWrite manager before any font service.
  static std::unique_ptr<font_data_service::FontDataServiceImpl> CreateService() {
    static const bool initialized = [] {
      gfx::win::InitializeDirectWrite();
      return true;
    }();
    CHECK(initialized);
    return std::make_unique<font_data_service::FontDataServiceImpl>();
  }

  std::unique_ptr<font_data_service::FontDataServiceImpl> service_;
};

std::string Lower(const std::string& value) {
  return base::ToLowerASCII(value);
}

// The optional families this Windows really has, seen without any account.
std::vector<std::string> InstalledOptionalFamilies() {
  ResetManagedWindowsFontsForTesting();
  ServiceProbe service;
  std::vector<std::string> installed;
  for (const char* family : kOptionalFamilies) {
    if (Lower(service.Direct(family)) == Lower(family)) {
      installed.emplace_back(family);
    }
  }
  return installed;
}

TEST(AccountWindowsFontPolicy, DifferentSeedsSelectDifferentStableSets) {
  std::set<std::set<std::string>> sets;
  for (uint32_t value = 0; value < 64; ++value) {
    const auto hidden = HiddenFamilies(Seed(value));
    EXPECT_EQ(hidden, HiddenFamilies(Seed(value)));
    sets.insert(hidden);
  }
  EXPECT_GT(sets.size(), 32u);
}

TEST(AccountWindowsFontPolicy, HidesAboutHalfOfTheOptionalFamilies) {
  size_t hidden = 0;
  constexpr size_t kSeeds = 512;
  for (uint32_t value = 0; value < kSeeds; ++value) {
    hidden += HiddenFamilies(Seed(value)).size();
  }
  const double average =
      static_cast<double>(hidden) / (kSeeds * kOptionalFamilies.size());
  EXPECT_GT(average, 0.42);
  EXPECT_LT(average, 0.58);
  for (const char* family : kOptionalFamilies) {
    size_t family_hidden = 0;
    for (uint32_t value = 0; value < kSeeds; ++value) {
      family_hidden += !AccountWindowsFontFamilyAllowed(Seed(value), family);
    }
    EXPECT_GT(family_hidden, kSeeds / 4) << family;
    EXPECT_LT(family_hidden, kSeeds * 3 / 4) << family;
  }
}

TEST(AccountWindowsFontPolicy, OptionalNamesNormalizeToOneDecision) {
  const struct {
    const char* base;
    std::vector<const char*> aliases;
  } kCases[] = {
      {"Comic Sans MS", {"COMIC SANS MS", "comic-sans_ms", "ComicSansMS",
                         "Comic Sans MS Bold", "comic sans ms italic"}},
      {"Candara", {"CANDARA", "Candara Light", "candara-light", "Candara Bold"}},
      {"Bahnschrift",
       {"Bahnschrift SemiBold Condensed", "Bahnschrift Light SemiCondensed"}},
      {"Sitka Text",
       {"Sitka", "Sitka Small", "Sitka Subheading", "Sitka Heading",
        "Sitka Display", "Sitka Banner", "Sitka Text Semibold"}},
      {"Segoe Print", {"Segoe-Print", "SEGOE_PRINT", "Segoe Print Bold"}},
      {"Franklin Gothic Medium", {"franklin gothic medium italic"}},
  };
  for (const auto& test : kCases) {
    const auto index = AccountWindowsOptionalFontIndex(test.base);
    ASSERT_TRUE(index) << test.base;
    for (const char* alias : test.aliases) {
      EXPECT_EQ(AccountWindowsOptionalFontIndex(alias), index) << alias;
    }
  }
  EXPECT_FALSE(AccountWindowsOptionalFontIndex("Comic Sans"));
  EXPECT_FALSE(AccountWindowsOptionalFontIndex("Trebuchet"));
  EXPECT_FALSE(AccountWindowsOptionalFontIndex("Segoe"));
  EXPECT_FALSE(AccountWindowsOptionalFontIndex(""));
  EXPECT_FALSE(AccountWindowsFontFamilyAllowed(Seed(1), std::string(513, 'a')));
}

TEST(AccountWindowsFontPolicy, RequiredAndUnknownFamiliesAreAlwaysAllowed) {
  for (uint32_t value = 0; value < 256; ++value) {
    const auto seed = Seed(value);
    for (const char* family : kRequiredFamilies) {
      EXPECT_FALSE(AccountWindowsOptionalFontIndex(family)) << family;
      EXPECT_TRUE(AccountWindowsFontFamilyAllowed(seed, family)) << family;
    }
    EXPECT_TRUE(AccountWindowsFontFamilyAllowed(seed, "Private Added Font"));
  }
}

TEST(AccountWindowsFontPolicy, RendererSelectionMatchesTheBrowserSelection) {
  for (uint32_t value = 0; value < 64; ++value) {
    const auto seed = Seed(value);
    const AccountFingerprint account(seed);
    for (const char* family : kOptionalFamilies) {
      EXPECT_EQ(AccountAllowsSystemFontFamily(account, family),
                AccountWindowsFontFamilyAllowed(seed, family))
          << family;
    }
    for (const char* family : kRequiredFamilies) {
      EXPECT_TRUE(AccountAllowsSystemFontFamily(account, family)) << family;
    }
    EXPECT_FALSE(AccountAllowsSystemFontFamily(account, ""));
    EXPECT_FALSE(AccountAllowsSystemFontFamily(account, std::string(513, 'a')));
  }
}

TEST(AccountWindowsFontPolicy, OnlyDirectChildrenOfTheFontsFolderAreAllowed) {
  constexpr std::wstring_view kFonts = L"C:\\Windows\\Fonts";
  for (const wchar_t* path :
       {L"C:\\Windows\\Fonts\\arial.ttf", L"c:/windows/fonts/ARIAL.TTF",
        L"C:\\WINDOWS\\FONTS\\msyh.ttc"}) {
    EXPECT_TRUE(AccountWindowsFontPathAllowed(path, kFonts)) << path;
  }
  EXPECT_TRUE(AccountWindowsFontPathAllowed(L"C:\\Windows\\Fonts\\arial.ttf",
                                            L"C:\\Windows\\Fonts\\"));
  for (const wchar_t* path : {
           L"",
           L"arial.ttf",
           L"Windows\\Fonts\\arial.ttf",
           L"\\Windows\\Fonts\\arial.ttf",
           L"C:\\Windows\\Fonts",
           L"C:\\Windows\\Fonts\\",
           L"C:\\Windows\\Fonts-private\\arial.ttf",
           L"C:\\Windows\\FontsPrivate.ttf",
           L"C:\\Windows\\arial.ttf",
           L"D:\\Windows\\Fonts\\arial.ttf",
           L"C:\\Windows\\Fonts\\sub\\arial.ttf",
           L"C:\\Windows\\Fonts\\..\\arial.ttf",
           L"C:\\Windows\\Fonts\\.\\arial.ttf",
           L"C:\\Windows\\Fonts\\..",
           L"C:\\Windows\\Fonts\\.",
           L"C:\\Windows\\Fonts\\\\arial.ttf",
           L"C:\\Users\\me\\AppData\\Local\\Microsoft\\Windows\\Fonts\\a.ttf",
           L"C:\\Program Files\\WindowsApps\\Fonts\\a.ttf",
           L"C:\\Windows\\Fonts\\arial.ttf:hidden",
           L"C:\\Windows\\Fonts\\arial.ttf::$DATA",
           L"C:\\Windows\\Fonts\\arial.ttf.",
           L"C:\\Windows\\Fonts\\arial.ttf ",
           L"C:\\Windows\\Fonts\\ARIAL~1.TTF",
           L"C:\\WINDOW~1\\Fonts\\arial.ttf",
           L"C:\\Windows\\FONTS~1\\arial.ttf",
           L"\\\\server\\share\\Windows\\Fonts\\arial.ttf",
           L"\\\\?\\C:\\Windows\\Fonts\\arial.ttf",
           L"\\\\.\\C:\\Windows\\Fonts\\arial.ttf",
           L"\\??\\C:\\Windows\\Fonts\\arial.ttf",
           L"//server/share/Windows/Fonts/arial.ttf",
           L"C:\\Windows\\Fonts\\a*.ttf",
           L"C:\\Windows\\Fonts\\a?.ttf",
       }) {
    EXPECT_FALSE(AccountWindowsFontPathAllowed(path, kFonts)) << path;
  }
  EXPECT_FALSE(AccountWindowsFontPathAllowed(
      std::wstring(L"C:\\Windows\\Fonts\\a\0.ttf", 23), kFonts));
  EXPECT_FALSE(AccountWindowsFontPathAllowed(
      L"C:\\Windows\\Fonts\\" + std::wstring(32768, L'a'), kFonts));
  EXPECT_FALSE(AccountWindowsFontPathAllowed(L"C:\\Windows\\Fonts\\a.ttf", L""));
  EXPECT_FALSE(AccountWindowsFontPathAllowed(L"\\\\s\\Fonts\\a.ttf", L"\\\\s\\Fonts"));
  EXPECT_FALSE(AccountAllowsSystemFontPath(
      "C:\\Users\\me\\AppData\\Local\\Microsoft\\Windows\\Fonts\\a.ttf"));
  EXPECT_TRUE(AccountAllowsSystemFontPath(base::WideToUTF8(
      AccountWindowsFontsDirectory() + L"\\arial.ttf")));
}

TEST(AccountWindowsFontPolicy, RealFilesMustResolveToTheirOwnProtectedPath) {
  base::ScopedTempDir directory;
  ASSERT_TRUE(directory.CreateUniqueTempDir());
  const base::FilePath root = base::MakeLongFilePath(directory.GetPath());
  const base::FilePath fonts = root.AppendASCII("Fonts");
  ASSERT_TRUE(base::CreateDirectory(fonts));
  const base::FilePath outside = root.AppendASCII("outside.ttf");
  ASSERT_TRUE(base::WriteFile(outside, "font"));
  const base::FilePath plain = fonts.AppendASCII("plain.ttf");
  ASSERT_TRUE(base::WriteFile(plain, "font"));
  EXPECT_TRUE(AccountWindowsFontFileAllowed(plain, fonts.value()));
  EXPECT_FALSE(AccountWindowsFontFileAllowed(fonts.AppendASCII("missing.ttf"),
                                             fonts.value()));
  EXPECT_FALSE(AccountWindowsFontFileAllowed(outside, fonts.value()));
  EXPECT_FALSE(AccountWindowsFontFileAllowed(fonts, fonts.value()));
  ASSERT_TRUE(base::CreateDirectory(fonts.AppendASCII("folder.ttf")));
  EXPECT_FALSE(AccountWindowsFontFileAllowed(fonts.AppendASCII("folder.ttf"),
                                             fonts.value()));
  // Without a symlink privilege the creation fails and only the other cases run.
  const base::FilePath linked = fonts.AppendASCII("linked.ttf");
  if (CreateSymbolicLinkW(linked.value().c_str(), outside.value().c_str(),
                          SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE)) {
    EXPECT_FALSE(AccountWindowsFontFileAllowed(linked, fonts.value()));
  }
}

TEST(AccountWindowsFontPolicy, RealDirectWriteSystemFontPathsAreAccepted) {
  Microsoft::WRL::ComPtr<IDWriteFactory> factory;
  ASSERT_TRUE(SUCCEEDED(DWriteCreateFactory(
      DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
      reinterpret_cast<IUnknown**>(factory.GetAddressOf()))));
  Microsoft::WRL::ComPtr<IDWriteFontCollection> collection;
  ASSERT_TRUE(SUCCEEDED(factory->GetSystemFontCollection(&collection)));
  UINT32 index = 0;
  BOOL exists = FALSE;
  ASSERT_TRUE(SUCCEEDED(collection->FindFamilyName(L"Arial", &index, &exists)));
  ASSERT_TRUE(exists);
  Microsoft::WRL::ComPtr<IDWriteFontFamily> family;
  ASSERT_TRUE(SUCCEEDED(collection->GetFontFamily(index, &family)));
  Microsoft::WRL::ComPtr<IDWriteFont> font;
  ASSERT_TRUE(SUCCEEDED(family->GetFont(0, &font)));
  Microsoft::WRL::ComPtr<IDWriteFontFace> face;
  ASSERT_TRUE(SUCCEEDED(font->CreateFontFace(&face)));
  UINT32 files = 1;
  Microsoft::WRL::ComPtr<IDWriteFontFile> file;
  ASSERT_TRUE(SUCCEEDED(face->GetFiles(&files, &file)));
  const void* key = nullptr;
  UINT32 key_size = 0;
  ASSERT_TRUE(SUCCEEDED(file->GetReferenceKey(&key, &key_size)));
  Microsoft::WRL::ComPtr<IDWriteFontFileLoader> loader;
  ASSERT_TRUE(SUCCEEDED(file->GetLoader(&loader)));
  Microsoft::WRL::ComPtr<IDWriteLocalFontFileLoader> local;
  ASSERT_TRUE(SUCCEEDED(loader.As(&local)));
  UINT32 length = 0;
  ASSERT_TRUE(SUCCEEDED(local->GetFilePathLengthFromKey(key, key_size, &length)));
  std::wstring path(length + 1, L'\0');
  ASSERT_TRUE(SUCCEEDED(
      local->GetFilePathFromKey(key, key_size, path.data(), length + 1)));
  path.resize(length);
  EXPECT_TRUE(AccountWindowsFontFileAllowed(base::FilePath(path),
                                            AccountWindowsFontsDirectory()))
      << path;
}

TEST(AccountWindowsFontService, UnmanagedBrowsersKeepTheUnfilteredBehavior) {
  ResetManagedWindowsFontsForTesting();
  EXPECT_FALSE(ManagedWindowsFontsEnabled());
  EXPECT_TRUE(ManagedWindowsFontFamilyAllowed(std::string(600, 'a')));
  EXPECT_TRUE(ManagedWindowsFontFileAllowed(
      base::FilePath(L"\\\\server\\share\\private.ttf")));
  // Every test machine has several; all of them are visible without an account.
  EXPECT_GE(InstalledOptionalFamilies().size(), 8u);
}

TEST(AccountWindowsFontService, DirectMatchesFollowTheAccountSelection) {
  for (const std::string& family : InstalledOptionalFamilies()) {
    {
      ManagedFonts managed(SeedWhere(family.c_str(), /*allowed=*/false));
      ServiceProbe service;
      EXPECT_EQ(service.Direct(family), "") << family;
      EXPECT_EQ(service.Direct(base::ToUpperASCII(family)), "") << family;
    }
    {
      ManagedFonts managed(SeedWhere(family.c_str(), /*allowed=*/true));
      ServiceProbe service;
      EXPECT_EQ(Lower(service.Direct(family)), Lower(family));
    }
  }
}

TEST(AccountWindowsFontService, RequiredFamiliesRemainOnEveryAccount) {
  for (uint32_t value = 0; value < 16; ++value) {
    ManagedFonts managed(Seed(value));
    ServiceProbe service;
    for (const char* family : {"Arial", "Times New Roman", "Courier New",
                               "Segoe UI", "Tahoma", "Verdana", "Consolas",
                               "Georgia"}) {
      EXPECT_EQ(Lower(service.Direct(family)), Lower(family));
    }
  }
}

TEST(AccountWindowsFontService, MaskedFamilyIsNotReachableThroughFallbackBase) {
  for (const std::string& family : InstalledOptionalFamilies()) {
    ManagedFonts managed(SeedWhere(family.c_str(), /*allowed=*/false));
    ServiceProbe service;
    const std::string fallback = service.Character(family, 'A');
    EXPECT_FALSE(fallback.empty()) << family;
    EXPECT_NE(Lower(fallback), Lower(family));
    EXPECT_NE(Lower(service.Legacy(family)), Lower(family));
  }
}

TEST(AccountWindowsFontService, GlyphFallbackSurvivesEveryMaskSelection) {
  constexpr auto kCharacters = std::to_array<int32_t>({
      0x0531,   // Armenian
      0x10D0,   // Georgian
      0x0645,   // Arabic
      0x05D0,   // Hebrew
      0x0915,   // Devanagari
      0x0E01,   // Thai
      0x0F40,   // Tibetan
      0x1000,   // Myanmar
      0x1820,   // Mongolian
      0xA000,   // Yi
      0x13A0,   // Cherokee
      0x1200,   // Ethiopic
      0x3042,   // Hiragana
      0x7E41,   // Han
      0xD55C,   // Hangul
      0x1F600,  // Emoji
  });
  for (uint32_t value = 0; value < 16; ++value) {
    ManagedFonts managed(Seed(value));
    ServiceProbe service;
    for (int32_t character : kCharacters) {
      EXPECT_FALSE(service.Character("", character).empty())
          << value << " " << character;
    }
  }
}

TEST(AccountWindowsFontService, ListsAndLocalLookupsFailClosed) {
  const char* family = "Candara";
  ManagedFonts managed(SeedWhere(family, /*allowed=*/false));
  ServiceProbe service;
  const auto names = service.Names();
  std::set<std::string> lower;
  for (const auto& name : names) {
    lower.insert(Lower(name));
  }
  EXPECT_FALSE(lower.contains("candara"));
  EXPECT_TRUE(lower.contains("arial"));
  EXPECT_FALSE(service.LocalFontFound("Candara"));
  EXPECT_FALSE(service.LocalFontFound("Arial"));
}

}  // namespace
}  // namespace blink
