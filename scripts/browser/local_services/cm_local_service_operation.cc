// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "net/base/cm_local_service_operation.h"

#include <atomic>
#include <limits>
#include <map>
#include <mutex>
#include <utility>
#include <vector>

#include "base/check.h"
#include "base/functional/bind.h"
#include "base/location.h"
#include "base/memory/ref_counted.h"
#include "base/no_destructor.h"
#include "base/task/sequenced_task_runner.h"

namespace net::cm_local_services {
namespace {
constexpr size_t kMaxLiveLocalOperations = 16384;
void RetireOperation(uint64_t id);
}  // namespace

class OperationEntry final : public base::RefCountedThreadSafe<OperationEntry> {
 public:
  OperationEntry(uint64_t id,
                 uint32_t revision,
                 scoped_refptr<base::SequencedTaskRunner> runner,
                 base::OnceClosure cancel)
      : id(id),
        revision(revision),
        runner(std::move(runner)),
        cancel_(std::move(cancel)) {}

  void Cancel() {
    DCHECK(runner->RunsTasksInCurrentSequence());
    if (alive.load() && !cancelled.exchange(true)) {
      std::move(cancel_).Run();
    }
    RetireOperation(id);
  }

  const uint64_t id;
  const uint32_t revision;
  const scoped_refptr<base::SequencedTaskRunner> runner;
  std::atomic<bool> alive{true};
  std::atomic<bool> cancelled{false};

 private:
  friend class base::RefCountedThreadSafe<OperationEntry>;
  ~OperationEntry() = default;
  base::OnceClosure cancel_;
};

namespace {

struct Registry {
  std::mutex lock;
  uint64_t next_id = 0;
  std::map<uint64_t, scoped_refptr<OperationEntry>> entries;
};

Registry& Operations() {
  static base::NoDestructor<Registry> registry;
  return *registry;
}

void RetireOperation(uint64_t id) {
  auto& registry = Operations();
  std::lock_guard guard(registry.lock);
  registry.entries.erase(id);
}

class Barrier final : public base::RefCountedThreadSafe<Barrier> {
 public:
  Barrier(size_t remaining,
          scoped_refptr<base::SequencedTaskRunner> caller,
          base::OnceCallback<void(bool)> done)
      : remaining_(remaining),
        caller_(std::move(caller)),
        done_(std::move(done)) {}

  void Reply(bool success) {
    base::OnceCallback<void(bool)> done;
    bool complete = false;
    {
      std::lock_guard guard(lock_);
      success_ &= success;
      if (--remaining_ != 0) {
        return;
      }
      complete = success_;
      done = std::move(done_);
    }
    if (caller_->RunsTasksInCurrentSequence()) {
      std::move(done).Run(complete);
    } else {
      // A dead caller cannot receive a success ACK; its existing timeout fails.
      caller_->PostTask(FROM_HERE, base::BindOnce(std::move(done), complete));
    }
  }

 private:
  friend class base::RefCountedThreadSafe<Barrier>;
  ~Barrier() = default;
  std::mutex lock_;
  size_t remaining_;
  bool success_ = true;
  const scoped_refptr<base::SequencedTaskRunner> caller_;
  base::OnceCallback<void(bool)> done_;
};

}  // namespace

ScopedOperation::ScopedOperation(Origin scope,
                                 std::optional<Origin> destination,
                                 base::OnceClosure cancel,
                                 std::optional<uint32_t> expected_revision) {
  auto& registry = Operations();
  std::lock_guard guard(registry.lock);
  auto& policy = CurrentPolicy();
  const uint32_t captured = policy.CaptureOperationRevision(scope, destination);
  revision_ = expected_revision.value_or(captured);
  if (revision_ != captured || !policy.CanCompleteOperation(revision_)) {
    return;
  }
  if (revision_ == 0) {
    allowed_ = true;
    return;
  }
  if (!cancel || !base::SequencedTaskRunner::HasCurrentDefault() ||
      registry.next_id == std::numeric_limits<uint64_t>::max() ||
      registry.entries.size() >= kMaxLiveLocalOperations) {
    return;
  }
  entry_ = base::MakeRefCounted<OperationEntry>(
      ++registry.next_id, revision_,
      base::SequencedTaskRunner::GetCurrentDefault(), std::move(cancel));
  registry.entries.emplace(entry_->id, entry_);
  allowed_ = true;
}

ScopedOperation::~ScopedOperation() {
  if (!entry_) {
    return;
  }
  entry_->alive.store(false);
  auto& registry = Operations();
  std::lock_guard guard(registry.lock);
  registry.entries.erase(entry_->id);
}

bool ScopedOperation::IsAllowed() const {
  return allowed_ &&
         (!entry_ || (entry_->alive.load() && !entry_->cancelled.load())) &&
         CurrentPolicy().CanCompleteOperation(revision_);
}

void CancelStaleOperations(base::OnceCallback<void(bool)> done) {
  DCHECK(base::SequencedTaskRunner::HasCurrentDefault());
  std::vector<scoped_refptr<OperationEntry>> stale;
  {
    auto& registry = Operations();
    std::lock_guard guard(registry.lock);
    for (const auto& [id, entry] : registry.entries) {
      if (!CurrentPolicy().CanCompleteOperation(entry->revision)) {
        stale.push_back(entry);
      }
    }
  }
  if (stale.empty()) {
    std::move(done).Run(true);
    return;
  }
  auto barrier = base::MakeRefCounted<Barrier>(
      stale.size(), base::SequencedTaskRunner::GetCurrentDefault(),
      std::move(done));
  for (auto entry : stale) {
    if (entry->runner->RunsTasksInCurrentSequence()) {
      entry->Cancel();
      barrier->Reply(true);
    } else if (!entry->runner->PostTask(
                   FROM_HERE, base::BindOnce(
                                  [](scoped_refptr<OperationEntry> entry,
                                     scoped_refptr<Barrier> barrier) {
                                    entry->Cancel();
                                    barrier->Reply(true);
                                  },
                                  entry, barrier))) {
      barrier->Reply(!entry->alive.load());
    }
  }
}

}  // namespace net::cm_local_services
