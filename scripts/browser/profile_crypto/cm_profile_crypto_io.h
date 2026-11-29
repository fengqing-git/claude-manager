// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef CHROME_COMMON_CM_PROFILE_CRYPTO_IO_H_
#define CHROME_COMMON_CM_PROFILE_CRYPTO_IO_H_

#include <optional>
#include <string>
#include <string_view>
#include <vector>

#include "base/files/file_path.h"

namespace cm_browser::profile_crypto {
constexpr size_t kMaxValue = 64 * 1024 * 1024;
constexpr size_t kMaxFile = 256 * 1024 * 1024;
bool SafeRoot(const base::FilePath& root);
bool SafeFile(const base::FilePath& path);
std::optional<std::vector<base::FilePath>> Files(const base::FilePath& root);
std::optional<std::string> Read(const base::FilePath& path, size_t limit);
bool Replace(const base::FilePath& path, std::string_view value);
}  // namespace cm_browser::profile_crypto
#endif
