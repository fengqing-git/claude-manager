// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "net/base/cm_local_service_operation.h"

#include <cstdlib>
#include <memory>
#include <optional>
#include <vector>

#include "base/check.h"
#include "base/functional/bind.h"
#include "base/functional/callback_helpers.h"
#include "base/run_loop.h"
#include "base/synchronization/waitable_event.h"
#include "base/task/sequenced_task_runner.h"
#include "base/test/bind.h"
#include "base/test/task_environment.h"
#include "base/threading/thread.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace net::cm_local_services {
namespace {
Origin Local() {
  return {"http", "localhost", 3000, false, false};
}

void RegistrationAndReenable() {
  base::test::TaskEnvironment environment;
  CHECK(CurrentPolicy().Apply({1, {3000}, {}}));
  bool cancelled = false;
  ScopedOperation operation(
      Local(), std::nullopt,
      base::BindOnce([](bool* flag) { *flag = true; }, &cancelled));
  CHECK(operation.IsAllowed());
  CHECK(CurrentPolicy().Apply({2, {}, {}}));
  CHECK(CurrentPolicy().Apply({3, {3000}, {}}));
  CHECK(!operation.IsAllowed());
  bool acknowledged = false;
  CancelStaleOperations(base::BindOnce(
      [](bool* ack, bool cancelled) {
        CHECK(cancelled);
        *ack = true;
      },
      &acknowledged));
  CHECK(acknowledged && cancelled);
  CHECK(!operation.IsAllowed());
  bool premature_cancel = false;
  ScopedOperation late(
      Local(), std::nullopt,
      base::BindOnce([](bool* flag) { *flag = true; }, &premature_cancel), 1);
  CHECK(!late.IsAllowed());
  CHECK(!premature_cancel);
  ScopedOperation fresh(Local(), std::nullopt, base::DoNothing());
  CHECK(fresh.IsAllowed());
  std::exit(0);
}

void ExternalIsUnaffected() {
  base::test::TaskEnvironment environment;
  CHECK(CurrentPolicy().Apply({1, {3000}, {}}));
  bool cancelled = false;
  ScopedOperation external(
      {"https", "example.com", 443, false, false}, std::nullopt,
      base::BindOnce([](bool* flag) { *flag = true; }, &cancelled));
  CHECK(external.IsAllowed());
  CHECK(CurrentPolicy().Apply({2, {}, {}}));
  CancelStaleOperations(base::BindOnce([](bool allowed) { CHECK(allowed); }));
  CHECK(external.IsAllowed());
  CHECK(!cancelled);
  std::exit(0);
}

void OwnerSequenceBarrier() {
  base::test::TaskEnvironment environment;
  CHECK(CurrentPolicy().Apply({1, {3000}, {}}));
  base::Thread owner("cm-local-operation-owner");
  CHECK(owner.Start());
  base::WaitableEvent registered;
  base::WaitableEvent release;
  base::WaitableEvent cancelled;
  std::unique_ptr<ScopedOperation> operation;
  owner.task_runner()->PostTask(
      FROM_HERE, base::BindLambdaForTesting([&] {
        operation = std::make_unique<ScopedOperation>(
            Local(), std::nullopt, base::BindLambdaForTesting([&] {
              CHECK(owner.task_runner()->RunsTasksInCurrentSequence());
              cancelled.Signal();
            }));
        registered.Signal();
        release.Wait();
      }));
  registered.Wait();
  CHECK(CurrentPolicy().Apply({2, {}, {}}));
  bool acknowledged = false;
  base::RunLoop done;
  CancelStaleOperations(base::BindLambdaForTesting([&](bool valid) {
    CHECK(valid && cancelled.IsSignaled());
    acknowledged = true;
    done.Quit();
  }));
  CHECK(!acknowledged && !cancelled.IsSignaled());
  release.Signal();
  done.Run();
  CHECK(acknowledged);
  operation.reset();
  owner.Stop();
  std::exit(0);
}

void DestructionAndStoppedOwner() {
  base::test::TaskEnvironment environment;
  CHECK(CurrentPolicy().Apply({1, {3000}, {}}));
  base::Thread owner("cm-local-stopped-owner");
  CHECK(owner.Start());
  base::WaitableEvent registered;
  std::unique_ptr<ScopedOperation> operation;
  owner.task_runner()->PostTask(FROM_HERE, base::BindLambdaForTesting([&] {
                                  operation = std::make_unique<ScopedOperation>(
                                      Local(), std::nullopt, base::DoNothing());
                                  registered.Signal();
                                }));
  registered.Wait();
  owner.Stop();
  CHECK(CurrentPolicy().Apply({2, {}, {}}));
  std::optional<bool> result;
  CancelStaleOperations(
      base::BindLambdaForTesting([&](bool valid) { result = valid; }));
  base::RunLoop().RunUntilIdle();
  CHECK(!result.value_or(false));
  operation.reset();
  bool destroyed_ack = false;
  CancelStaleOperations(
      base::BindLambdaForTesting([&](bool valid) { destroyed_ack = valid; }));
  CHECK(destroyed_ack);
  std::exit(0);
}

void CapacityAndRetirement() {
  base::test::TaskEnvironment environment;
  CHECK(CurrentPolicy().Apply({1, {3000}, {}}));
  std::vector<std::unique_ptr<ScopedOperation>> held;
  for (size_t i = 0; i <= 16384; ++i) {
    auto operation = std::make_unique<ScopedOperation>(Local(), std::nullopt,
                                                       base::DoNothing());
    if (!operation->IsAllowed()) {
      break;
    }
    held.push_back(std::move(operation));
  }
  CHECK(held.size() == 16384);
  ScopedOperation external({"https", "example.com", 443, false, false},
                           std::nullopt, base::DoNothing());
  CHECK(external.IsAllowed());
  CHECK(CurrentPolicy().Apply({2, {}, {}}));
  bool acknowledged = false;
  CancelStaleOperations(
      base::BindLambdaForTesting([&](bool valid) { acknowledged = valid; }));
  CHECK(acknowledged);
  CHECK(CurrentPolicy().Apply({3, {3000}, {}}));
  ScopedOperation fresh(Local(), std::nullopt, base::DoNothing());
  CHECK(fresh.IsAllowed());
  for (auto& operation : held) {
    CHECK(!operation->IsAllowed());
  }
  std::exit(0);
}

// A child process isolates the process-wide security policy from other tests.
TEST(CmLocalServiceOperationDeathTest, OldRevisionNeverRevives) {
  ASSERT_EXIT(RegistrationAndReenable(), testing::ExitedWithCode(0), "");
}
TEST(CmLocalServiceOperationDeathTest, ExternalOperationsRemainOpen) {
  ASSERT_EXIT(ExternalIsUnaffected(), testing::ExitedWithCode(0), "");
}
TEST(CmLocalServiceOperationDeathTest, AckWaitsForTheOwnerSequence) {
  ASSERT_EXIT(OwnerSequenceBarrier(), testing::ExitedWithCode(0), "");
}
TEST(CmLocalServiceOperationDeathTest, StoppedOwnerFailsClosedUntilDestroyed) {
  ASSERT_EXIT(DestructionAndStoppedOwner(), testing::ExitedWithCode(0), "");
}
TEST(CmLocalServiceOperationDeathTest, BoundAndRetirementPreserveNewCapacity) {
  ASSERT_EXIT(CapacityAndRetirement(), testing::ExitedWithCode(0), "");
}
}  // namespace
}  // namespace net::cm_local_services
