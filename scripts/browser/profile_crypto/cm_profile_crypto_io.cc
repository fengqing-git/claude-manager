// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "chrome/common/cm_profile_crypto_io.h"

#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>

#include "base/files/file_enumerator.h"
#include "base/files/file.h"
#include "base/files/file_util.h"
#include "base/files/scoped_file.h"
#include "base/posix/eintr_wrapper.h"
#include "base/rand_util.h"
#include "base/strings/string_number_conversions.h"

namespace cm_browser::profile_crypto {
namespace {
bool Private(const struct stat& info) {
  return info.st_uid == geteuid() && !(info.st_mode & (S_IWGRP | S_IWOTH));
}
bool Same(const struct stat& a, const struct stat& b) {
  return a.st_dev == b.st_dev && a.st_ino == b.st_ino &&
         a.st_size == b.st_size && a.st_mtimespec.tv_sec == b.st_mtimespec.tv_sec &&
         a.st_mtimespec.tv_nsec == b.st_mtimespec.tv_nsec &&
         a.st_ctimespec.tv_sec == b.st_ctimespec.tv_sec &&
         a.st_ctimespec.tv_nsec == b.st_ctimespec.tv_nsec;
}
}  // namespace

bool SafeRoot(const base::FilePath& root) {
  struct stat info;
  return root.IsAbsolute() && base::MakeAbsoluteFilePath(root) == root &&
         lstat(root.value().c_str(), &info) == 0 && S_ISDIR(info.st_mode) &&
         Private(info);
}

bool SafeFile(const base::FilePath& path) {
  struct stat info;
  return lstat(path.value().c_str(), &info) == 0 && S_ISREG(info.st_mode) &&
         info.st_nlink == 1 && info.st_size >= 0 && Private(info);
}

std::optional<std::vector<base::FilePath>> Files(const base::FilePath& root) {
  if (!SafeRoot(root)) { return std::nullopt; }
  std::vector<base::FilePath> result;
  base::FileEnumerator walk(root, true, base::FileEnumerator::FILES |
      base::FileEnumerator::DIRECTORIES | base::FileEnumerator::SHOW_SYM_LINKS);
  for (auto path = walk.Next(); !path.empty(); path = walk.Next()) {
    struct stat info;
    if (lstat(path.value().c_str(), &info)) { return std::nullopt; }
    const auto name = path.BaseName().value();
    if (path.DirName() == root && (name == "SingletonLock" ||
        name == "SingletonCookie" || name == "SingletonSocket")) {
      if (info.st_uid != geteuid() || (!S_ISLNK(info.st_mode) &&
          !S_ISREG(info.st_mode) && !S_ISSOCK(info.st_mode))) { return std::nullopt; }
      continue;
    }
    if (!Private(info) ||
        (!S_ISREG(info.st_mode) && !S_ISDIR(info.st_mode))) {
      return std::nullopt;
    }
    if (S_ISREG(info.st_mode)) {
      if (info.st_nlink != 1 || info.st_size < 0 || result.size() >= 100000) {
        return std::nullopt;
      }
      result.push_back(std::move(path));
    }
  }
  if (walk.GetError() != base::File::FILE_OK) { return std::nullopt; }
  return result;
}

std::optional<std::string> Read(const base::FilePath& path, size_t limit) {
  if (!SafeFile(path)) { return std::nullopt; }
  base::ScopedFD fd(HANDLE_EINTR(open(path.value().c_str(), O_RDONLY | O_NOFOLLOW | O_CLOEXEC)));
  struct stat before, after, final;
  if (!fd.is_valid() || fstat(fd.get(), &before) || !S_ISREG(before.st_mode) ||
      before.st_nlink != 1 || !Private(before) || before.st_size < 0 ||
      static_cast<uint64_t>(before.st_size) > limit) { return std::nullopt; }
  std::string value(static_cast<size_t>(before.st_size), '\0');
  base::File input(fd.release());
  size_t offset = 0;
  while (offset < value.size()) {
    auto read = input.ReadAtCurrentPos(base::as_writable_byte_span(value).subspan(offset));
    if (!read || *read == 0) { return std::nullopt; }
    offset += *read;
  }
  if (fstat(input.GetPlatformFile(), &after) || lstat(path.value().c_str(), &final) ||
      !Same(before, after) || !Same(before, final)) { return std::nullopt; }
  return value;
}

bool Replace(const base::FilePath& path, std::string_view value) {
  struct stat before;
  const bool existed = lstat(path.value().c_str(), &before) == 0;
  if (existed && !SafeFile(path)) { return false; }
  if (!existed && errno != ENOENT) { return false; }
  auto temporary = path.AddExtensionASCII("cm-rekey-" + base::HexEncode(base::RandBytesAsVector(16)));
  base::ScopedFD fd(HANDLE_EINTR(open(temporary.value().c_str(),
      O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0600)));
  if (!fd.is_valid()) { return false; }
  base::File output(fd.release());
  size_t offset = 0;
  while (offset < value.size()) {
    auto count = output.WriteAtCurrentPos(base::as_byte_span(value).subspan(offset));
    if (!count || *count == 0) { unlink(temporary.value().c_str()); return false; }
    offset += *count;
  }
  struct stat current;
  bool valid = output.Flush() &&
      (existed ? !lstat(path.value().c_str(), &current) && Same(before, current)
               : lstat(path.value().c_str(), &current) && errno == ENOENT);
  if (!valid || rename(temporary.value().c_str(), path.value().c_str())) {
    unlink(temporary.value().c_str());
    return false;
  }
  base::ScopedFD parent(HANDLE_EINTR(open(path.DirName().value().c_str(), O_RDONLY | O_DIRECTORY | O_CLOEXEC)));
  return parent.is_valid() && !fsync(parent.get());
}
}  // namespace cm_browser::profile_crypto
