// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_PUBLIC_COMMON_FINGERPRINTING_ACCOUNT_WINDOWS_FONTS_H_
#define THIRD_PARTY_BLINK_PUBLIC_COMMON_FINGERPRINTING_ACCOUNT_WINDOWS_FONTS_H_

#include <array>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>

#include "base/files/file_path.h"
#include "third_party/blink/public/common/common_export.h"

namespace blink {

inline constexpr uint32_t kAccountWindowsFontDomain = 0x464e5457;

// Append-only index of a masked family, after case, separator and style
// normalization. Families outside the optional list return nullopt.
BLINK_COMMON_EXPORT std::optional<uint32_t> AccountWindowsOptionalFontIndex(
    std::string_view family);
BLINK_COMMON_EXPORT bool AccountWindowsFontFamilyAllowed(
    const std::array<uint8_t, 32>& seed,
    std::string_view family);

// The protected Fonts folder of this Windows, from the system directory rather
// than the environment or a per-user shell folder.
BLINK_COMMON_EXPORT std::wstring AccountWindowsFontsDirectory();
// Lexical check: one direct child of `fonts_directory`, without a device, UNC,
// NTFS stream, 8.3 alias, dot segment or trailing-dot spelling.
BLINK_COMMON_EXPORT bool AccountWindowsFontPathAllowed(
    std::wstring_view path,
    std::wstring_view fonts_directory);
// Lexical check plus the real file: not a reparse point or folder, and its
// final path is the same protected path.
BLINK_COMMON_EXPORT bool AccountWindowsFontFileAllowed(
    const base::FilePath& path,
    std::wstring_view fonts_directory);

// Browser-process state, set once from the private account configuration.
// Unmanaged browsers never configure it and every check below then passes.
BLINK_COMMON_EXPORT void ConfigureManagedWindowsFonts(
    const std::array<uint8_t, 32>& seed);
BLINK_COMMON_EXPORT void ResetManagedWindowsFontsForTesting();
BLINK_COMMON_EXPORT bool ManagedWindowsFontsEnabled();
BLINK_COMMON_EXPORT bool ManagedWindowsFontFamilyAllowed(
    std::string_view family);
BLINK_COMMON_EXPORT bool ManagedWindowsFontFileAllowed(
    const base::FilePath& path);

}  // namespace blink

#endif  // THIRD_PARTY_BLINK_PUBLIC_COMMON_FINGERPRINTING_ACCOUNT_WINDOWS_FONTS_H_
