// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "chrome/common/cm_profile_crypto_guard_leveldb.h"

#include <algorithm>
#include <memory>
#include <string_view>
#include <utility>

#include "base/files/file_enumerator.h"
#include "base/strings/string_util.h"
#include "chrome/common/cm_profile_crypto_io.h"
#include "third_party/leveldatabase/src/db/dbformat.h"
#include "third_party/leveldatabase/src/db/log_reader.h"
#include "third_party/leveldatabase/src/db/write_batch_internal.h"
#include "third_party/leveldatabase/src/include/leveldb/env.h"
#include "third_party/leveldatabase/src/include/leveldb/iterator.h"
#include "third_party/leveldatabase/src/include/leveldb/options.h"
#include "third_party/leveldatabase/src/include/leveldb/table.h"

namespace cm_browser::profile_crypto {
namespace {
class MemoryFile final : public leveldb::RandomAccessFile, public leveldb::SequentialFile {
 public:
  explicit MemoryFile(std::string bytes) : bytes_(std::move(bytes)) {}
  size_t size() const { return bytes_.size(); }
  leveldb::Status Read(uint64_t offset, size_t size, leveldb::Slice* out, char*) const override {
    if (offset > bytes_.size()) { return leveldb::Status::Corruption("invalid offset"); }
    const auto view = std::string_view(bytes_).substr(static_cast<size_t>(offset), size);
    *out = leveldb::Slice(view.data(), view.size());
    return leveldb::Status::OK();
  }
  leveldb::Status Read(size_t size, leveldb::Slice* out, char* scratch) override {
    auto status = Read(offset_, size, out, scratch);
    if (status.ok()) { offset_ += out->size(); }
    return status;
  }
  leveldb::Status Skip(uint64_t size) override {
    offset_ += std::min(size, static_cast<uint64_t>(bytes_.size() - offset_));
    return leveldb::Status::OK();
  }
 private:
  std::string bytes_;
  size_t offset_ = 0;
};

class Checker final : public leveldb::WriteBatch::Handler {
 public:
  explicit Checker(bool gcm) : gcm_(gcm) {}
  void Put(const leveldb::Slice& key, const leveldb::Slice& value) override {
    Delete(key);
    std::string_view name(key.data(), key.size());
    const bool encrypted = gcm_ ? name == "device_token_key" :
        (name.starts_with("autofill_entity_suppression-dt-") ||
         name.starts_with("A-autofill_entity_suppression-dt-"));
    if (value.size() > kMaxValue || (encrypted && value.starts_with("cm1"))) { valid = false; }
  }
  void Delete(const leveldb::Slice& key) override {
    if (++count_ > 10000000 || key.size() > 8192) { valid = false; }
  }
  bool valid = true;
 private:
  const bool gcm_;
  size_t count_ = 0;
};

class Reporter final : public leveldb::log::Reader::Reporter {
 public:
  void Corruption(size_t, const leveldb::Status&) override { valid = false; }
  bool valid = true;
};

bool ReadLog(MemoryFile& file, Checker& checker) {
  Reporter reporter;
  leveldb::log::Reader reader(&file, &reporter, true, 0);
  leveldb::Slice record;
  std::string scratch;
  while (reader.ReadRecord(&record, &scratch)) {
    if (record.size() < 12) { return false; }
    leveldb::WriteBatch batch;
    leveldb::WriteBatchInternal::SetContents(&batch, record);
    if (!batch.Iterate(&checker).ok() || !checker.valid) { return false; }
  }
  return reporter.valid;
}

bool ReadTable(MemoryFile& file, Checker& checker) {
  leveldb::InternalKeyComparator comparator(leveldb::BytewiseComparator());
  leveldb::Options options;
  options.comparator = &comparator;
  options.paranoid_checks = true;
  leveldb::Table* raw = nullptr;
  if (!leveldb::Table::Open(options, &file, file.size(), &raw).ok()) { return false; }
  std::unique_ptr<leveldb::Table> table(raw);
  leveldb::ReadOptions read;
  read.verify_checksums = true;
  std::unique_ptr<leveldb::Iterator> iterator(table->NewIterator(read));
  for (iterator->SeekToFirst(); iterator->Valid(); iterator->Next()) {
    leveldb::ParsedInternalKey key;
    if (!leveldb::ParseInternalKey(iterator->key(), &key)) { return false; }
    if (key.type == leveldb::kTypeValue) { checker.Put(key.user_key, iterator->value()); }
    else { checker.Delete(key.user_key); }
    if (!checker.valid) { return false; }
  }
  return iterator->status().ok();
}
}  // namespace

bool LegacyLevelDatabase(const base::FilePath& directory) {
  if (!SafeRoot(directory)) { return false; }
  Checker checker(directory.BaseName().value() == "GCM Store");
  base::FileEnumerator walk(directory, false, base::FileEnumerator::FILES |
      base::FileEnumerator::DIRECTORIES | base::FileEnumerator::SHOW_SYM_LINKS);
  size_t count = 0;
  for (auto path = walk.Next(); !path.empty(); path = walk.Next()) {
    const auto name = path.BaseName().value();
    const auto dot = name.find('.');
    if (dot == std::string::npos || !dot || !std::ranges::all_of(name.substr(0, dot),
          [](char c) { return base::IsAsciiDigit(c); })) { continue; }
    const auto suffix = name.substr(dot);
    if (suffix != ".log" && suffix != ".ldb" && suffix != ".sst") { continue; }
    if (++count > 100000) { return false; }
    auto bytes = Read(path, kMaxFile);
    if (!bytes) { return false; }
    MemoryFile file(std::move(*bytes));
    if (!(suffix == ".log" ? ReadLog(file, checker) : ReadTable(file, checker))) { return false; }
  }
  return walk.GetError() == base::File::FILE_OK;
}
}  // namespace cm_browser::profile_crypto
