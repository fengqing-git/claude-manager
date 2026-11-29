// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "chrome/common/cm_profile_crypto_leveldb.h"

#include <algorithm>
#include <memory>
#include <string_view>

#include "base/check.h"
#include "base/functional/bind.h"
#include "base/threading/thread.h"
#include "base/strings/string_util.h"
#include "chrome/common/cm_profile_crypto_io.h"
#include "third_party/leveldatabase/src/include/leveldb/db.h"
#include "third_party/leveldatabase/src/include/leveldb/env.h"
#include "third_party/leveldatabase/src/include/leveldb/write_batch.h"

namespace cm_browser::profile_crypto {
namespace {
class LocalEnv final : public leveldb::EnvWrapper {
 public:
  LocalEnv() : leveldb::EnvWrapper(leveldb::Env::Default()), worker_("CM profile database") {}
  bool Start() { return worker_.Start(); }
  void Schedule(void (*function)(void*), void* argument) override {
    CHECK(worker_.task_runner()->PostTask(FROM_HERE, base::BindOnce(function, argument)));
  }
  void StartThread(void (*function)(void*), void* argument) override {
    Schedule(function, argument);
  }
 private:
  base::Thread worker_;
};
}  // namespace

bool RewriteSyncDatabase(const base::FilePath& directory,
                         const os_crypt_async::Encryptor* source,
                         const os_crypt_async::Encryptor* target, Result& result) {
  if (!source || !target) { return result.Fail("sync_encryptor_missing"); }
  if (!SafeRoot(directory)) { return result.Fail("unsafe_sync_database"); }
  auto current = Read(directory.AppendASCII("CURRENT"), 32);
  if (!current || current->size() < 11 || !current->starts_with("MANIFEST-") ||
      current->back() != '\n') { return result.Fail("unsafe_sync_manifest"); }
  const auto digits = std::string_view(*current).substr(9, current->size() - 10);
  if (digits.size() > 20 || !std::ranges::all_of(digits, [](char c) { return base::IsAsciiDigit(c); }) ||
      !SafeFile(directory.AppendASCII(current->substr(0, current->size() - 1)))) {
    return result.Fail("unsafe_sync_manifest");
  }
  LocalEnv environment;
  if (!environment.Start()) { return result.Fail("sync_worker_unavailable"); }
  leveldb::Options options;
  options.env = &environment;
  options.create_if_missing = false;
  options.paranoid_checks = true;
  leveldb::DB* raw = nullptr;
  auto status = leveldb::DB::Open(options, directory.value(), &raw);
  std::unique_ptr<leveldb::DB> db(raw);
  if (!status.ok()) { return result.Fail("sync_database_open_failed"); }
  leveldb::ReadOptions read;
  read.verify_checksums = true;
  std::unique_ptr<leveldb::Iterator> iterator(db->NewIterator(read));
  leveldb::WriteBatch batch;
  size_t bytes = 0;
  uint64_t records = 0;
  const bool gcm = directory.BaseName().value() == "GCM Store";
  const auto commit = [&]() {
    leveldb::WriteOptions write;
    write.sync = true;
    auto success = db->Write(write, &batch).ok();
    batch.Clear();
    bytes = 0;
    return success;
  };
  for (iterator->SeekToFirst(); iterator->Valid(); iterator->Next()) {
    if (++records > 10000000) { return result.Fail("sync_database_limit"); }
    if (iterator->key().size() > 8192 || iterator->value().size() > kMaxValue) {
      return result.Fail("sync_database_limit");
    }
    const auto key = iterator->key().ToString();
    const auto value = iterator->value().ToString();
    const bool supported = gcm ? key == "device_token_key" :
        (key.starts_with("autofill_entity_suppression-dt-") ||
         key.starts_with("A-autofill_entity_suppression-dt-"));
    if (!supported) {
      if ((value.starts_with("cm1") && value.size() >= 31) ||
          (value.starts_with("v10") && value.size() >= 19 && (value.size() - 3) % 16 == 0)) {
        return result.Fail("unsupported_sync_encryption");
      }
      continue;
    }
    auto encrypted = Reencrypt(value, *source, *target);
    if (!encrypted) { return result.Fail("sync_decrypt_failed"); }
    batch.Put(key, *encrypted);
    bytes += key.size() + encrypted->size();
    result.Count(gcm ? "push_credentials" : "sync_entity_suppression");
    if (bytes >= 8 * 1024 * 1024 && !commit()) { return result.Fail("sync_write_failed"); }
  }
  if (!iterator->status().ok() || (bytes && !commit())) {
    return result.Fail("sync_database_failed");
  }
  return true;
}
}  // namespace cm_browser::profile_crypto
