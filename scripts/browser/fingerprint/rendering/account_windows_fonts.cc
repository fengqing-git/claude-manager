// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/public/common/fingerprinting/account_windows_fonts.h"

#include <windows.h>

#include <algorithm>
#include <atomic>
#include <iterator>

#include "base/check.h"
#include "base/containers/span.h"
#include "base/no_destructor.h"
#include "base/strings/string_util.h"
#include "base/synchronization/lock.h"
#include "base/win/scoped_handle.h"
#include "third_party/blink/public/common/fingerprinting/account_profile_seed.h"

namespace blink {
namespace {

constexpr size_t kMaximumFamilyBytes = 512;
constexpr size_t kMaximumPathCharacters = 32767;

// Append-only: an entry's position selects its account bit.
constexpr auto kOptionalFamilies = std::to_array<std::string_view>({
    "bahnschrift",
    "candara",
    "cascadia code",
    "cascadia mono",
    "comic sans ms",
    "constantia",
    "corbel",
    "franklin gothic medium",
    "gabriola",
    "impact",
    "ink free",
    "palatino linotype",
    "segoe print",
    "segoe script",
    "sitka",
    "sylfaen",
    "trebuchet ms",
});

// DirectWrite exposes GDI faces and Sitka's optical sizes as separate families.
constexpr auto kStyleWords = std::to_array<std::string_view>({
    "banner",   "black",      "bold",     "condensed", "display",
    "extra",    "heading",    "italic",   "light",     "medium",
    "oblique",  "regular",    "semi",     "semibold",  "semicondensed",
    "semilight", "small",     "subheading", "text",    "ultra",
});

std::string Normalize(std::string_view value) {
  std::string result;
  result.reserve(value.size());
  for (unsigned char character : value) {
    if (character == '-' || character == '_' || character == ' ') {
      continue;
    }
    result.push_back(character >= 'A' && character <= 'Z'
                         ? static_cast<char>(character + ('a' - 'A'))
                         : static_cast<char>(character));
  }
  return result;
}

const std::array<std::string, kOptionalFamilies.size()>& NormalizedFamilies() {
  static const base::NoDestructor<
      std::array<std::string, kOptionalFamilies.size()>>
      families([] {
        std::array<std::string, kOptionalFamilies.size()> result;
        std::ranges::transform(kOptionalFamilies, result.begin(), Normalize);
        return result;
      }());
  return *families;
}

bool RemoveStyleWord(std::string& name) {
  const std::string_view* longest = nullptr;
  for (const auto& word : kStyleWords) {
    if (name.size() > word.size() && name.ends_with(word) &&
        (!longest || word.size() > longest->size())) {
      longest = &word;
    }
  }
  if (!longest) {
    return false;
  }
  name.resize(name.size() - longest->size());
  return true;
}

std::wstring NormalizedPath(std::wstring_view value) {
  std::wstring result;
  result.reserve(value.size());
  for (wchar_t character : value) {
    if (character == L'/') {
      character = L'\\';
    } else if (character >= L'A' && character <= L'Z') {
      character = static_cast<wchar_t>(character + (L'a' - L'A'));
    }
    result.push_back(character);
  }
  return result;
}

bool ShortNameAlias(std::wstring_view segment) {
  const size_t tilde = segment.find(L'~');
  return tilde != std::wstring_view::npos && tilde + 1 < segment.size() &&
         segment[tilde + 1] >= L'0' && segment[tilde + 1] <= L'9';
}

bool PlainSegment(std::wstring_view segment) {
  if (segment.empty() || segment == L"." || segment == L".." ||
      segment.back() == L'.' || segment.back() == L' ' ||
      ShortNameAlias(segment)) {
    return false;
  }
  return std::ranges::none_of(segment, [](wchar_t character) {
    return character < 32 || character == L':' || character == L'<' ||
           character == L'>' || character == L'"' || character == L'|' ||
           character == L'?' || character == L'*';
  });
}

struct ManagedState {
  base::Lock lock;
  std::optional<std::array<uint8_t, 32>> seed;
};

ManagedState& State() {
  static base::NoDestructor<ManagedState> state;
  return *state;
}

std::atomic<bool> g_managed{false};

std::wstring FinalPath(HANDLE file) {
  std::wstring buffer(kMaximumPathCharacters + 1, L'\0');
  const DWORD length =
      GetFinalPathNameByHandleW(file, buffer.data(),
                                static_cast<DWORD>(buffer.size()),
                                FILE_NAME_NORMALIZED | VOLUME_NAME_DOS);
  if (length == 0 || length >= buffer.size()) {
    return std::wstring();
  }
  buffer.resize(length);
  return buffer;
}

}  // namespace

std::optional<uint32_t> AccountWindowsOptionalFontIndex(
    std::string_view family) {
  std::string name = Normalize(family);
  const auto& families = NormalizedFamilies();
  do {
    const auto match = std::ranges::find(families, name);
    if (match != families.end()) {
      return static_cast<uint32_t>(std::distance(families.begin(), match));
    }
  } while (RemoveStyleWord(name));
  return std::nullopt;
}

bool AccountWindowsFontFamilyAllowed(const std::array<uint8_t, 32>& seed,
                                     std::string_view family) {
  if (family.size() > kMaximumFamilyBytes) {
    return false;
  }
  const auto index = AccountWindowsOptionalFontIndex(family);
  return !index ||
         (AccountProfileWord(seed, kAccountWindowsFontDomain, *index) & 1U) != 0;
}

std::wstring AccountWindowsFontsDirectory() {
  std::array<wchar_t, MAX_PATH + 1> buffer = {};
  const UINT length =
      GetSystemWindowsDirectoryW(buffer.data(), static_cast<UINT>(buffer.size()));
  if (length == 0 || length >= buffer.size()) {
    return std::wstring();
  }
  std::wstring directory(buffer.data(), length);
  if (!directory.ends_with(L'\\')) {
    directory.push_back(L'\\');
  }
  return directory + L"Fonts";
}

bool AccountWindowsFontPathAllowed(std::wstring_view path,
                                   std::wstring_view fonts_directory) {
  if (path.empty() || path.size() > kMaximumPathCharacters ||
      fonts_directory.empty() ||
      fonts_directory.size() > kMaximumPathCharacters) {
    return false;
  }
  const std::wstring candidate = NormalizedPath(path);
  std::wstring root = NormalizedPath(fonts_directory);
  while (root.ends_with(L'\\')) {
    root.pop_back();
  }
  // Rejects UNC, device and rooted-without-drive spellings before comparing.
  if (root.size() < 4 || root[0] < L'a' || root[0] > L'z' || root[1] != L':' ||
      root[2] != L'\\' || candidate.size() <= root.size() + 1 ||
      !candidate.starts_with(root) || candidate[root.size()] != L'\\') {
    return false;
  }
  const std::wstring_view name =
      std::wstring_view(candidate).substr(root.size() + 1);
  if (!PlainSegment(name) || name.find(L'\\') != std::wstring_view::npos) {
    return false;
  }
  const std::wstring_view directories = std::wstring_view(root).substr(3);
  size_t start = 0;
  while (start <= directories.size()) {
    const size_t end = directories.find(L'\\', start);
    const size_t stop = end == std::wstring_view::npos ? directories.size() : end;
    if (!PlainSegment(directories.substr(start, stop - start))) {
      return false;
    }
    start = stop + 1;
  }
  return true;
}

bool AccountWindowsFontFileAllowed(const base::FilePath& path,
                                   std::wstring_view fonts_directory) {
  if (!AccountWindowsFontPathAllowed(path.value(), fonts_directory)) {
    return false;
  }
  base::win::ScopedHandle file(CreateFileW(
      path.value().c_str(), FILE_READ_ATTRIBUTES,
      FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr,
      OPEN_EXISTING, FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
      nullptr));
  FILE_ATTRIBUTE_TAG_INFO information = {};
  if (!file.is_valid() ||
      !GetFileInformationByHandleEx(file.get(), FileAttributeTagInfo,
                                    &information, sizeof(information)) ||
      (information.FileAttributes &
       (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS |
        FILE_ATTRIBUTE_RECALL_ON_OPEN))) {
    return false;
  }
  // CompactOS stores system files behind WOF, which redirects nothing by name.
  if ((information.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) &&
      information.ReparseTag != IO_REPARSE_TAG_WOF) {
    return false;
  }
  // The final path resolves every 8.3 alias and any junction in a parent folder.
  std::wstring final_path = FinalPath(file.get());
  constexpr std::wstring_view kDevicePrefix = L"\\\\?\\";
  if (!std::wstring_view(final_path).starts_with(kDevicePrefix)) {
    return false;
  }
  final_path.erase(0, kDevicePrefix.size());
  return AccountWindowsFontPathAllowed(final_path, fonts_directory) &&
         NormalizedPath(final_path) == NormalizedPath(path.value());
}

void ConfigureManagedWindowsFonts(const std::array<uint8_t, 32>& seed) {
  auto& state = State();
  base::AutoLock lock(state.lock);
  CHECK(!state.seed || *state.seed == seed);
  state.seed = seed;
  g_managed.store(true, std::memory_order_release);
}

void ResetManagedWindowsFontsForTesting() {
  auto& state = State();
  base::AutoLock lock(state.lock);
  state.seed.reset();
  g_managed.store(false, std::memory_order_release);
}

bool ManagedWindowsFontsEnabled() {
  return g_managed.load(std::memory_order_acquire);
}

bool ManagedWindowsFontFamilyAllowed(std::string_view family) {
  if (!ManagedWindowsFontsEnabled()) {
    return true;
  }
  auto& state = State();
  base::AutoLock lock(state.lock);
  return !state.seed || AccountWindowsFontFamilyAllowed(*state.seed, family);
}

bool ManagedWindowsFontFileAllowed(const base::FilePath& path) {
  if (!ManagedWindowsFontsEnabled()) {
    return true;
  }
  static const base::NoDestructor<std::wstring> fonts_directory(
      AccountWindowsFontsDirectory());
  return AccountWindowsFontFileAllowed(path, *fonts_directory);
}

}  // namespace blink
