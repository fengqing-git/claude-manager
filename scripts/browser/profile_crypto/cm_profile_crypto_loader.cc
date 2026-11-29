// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "chrome/common/cm_profile_crypto_loader.h"

#include <atomic>
#include <memory>
#include <utility>

#include "base/functional/bind.h"
#include "base/no_destructor.h"
#include "base/run_loop.h"
#include "base/synchronization/waitable_event.h"
#include "base/threading/thread.h"
#include "base/timer/timer.h"
#include "components/os_crypt/async/browser/os_crypt_async.h"

namespace cm_browser {
namespace {
struct Request {
  base::WaitableEvent complete;
  std::atomic<bool> cancelled{false};
  scoped_refptr<os_crypt_async::Encryptor> result;
};

class Worker {
 public:
  Worker() : thread_("CM profile encryption") {
    base::Thread::Options options;
    options.message_pump_type = base::MessagePumpType::DEFAULT;
    if (thread_.StartWithOptions(std::move(options))) {
      runner_ = thread_.task_runner();
    }
  }
  scoped_refptr<base::SingleThreadTaskRunner> runner() const { return runner_; }
 private:
  base::Thread thread_;
  scoped_refptr<base::SingleThreadTaskRunner> runner_;
};

void Load(ProfileProviderFactory providers, base::TimeDelta timeout,
          std::shared_ptr<Request> request) {
  if (request->cancelled.load()) { return; }
  {
    base::RunLoop loop(base::RunLoop::Type::kNestableTasksAllowed);
    os_crypt_async::OSCryptAsync factory(
        std::move(providers).Run(base::SingleThreadTaskRunner::GetCurrentDefault()));
    factory.GetInstance(base::BindOnce(
        [](std::shared_ptr<Request> request, base::RepeatingClosure quit,
           scoped_refptr<os_crypt_async::Encryptor> encryptor) {
          if (!request->cancelled.load()) { request->result = std::move(encryptor); }
          quit.Run();
        }, request, loop.QuitClosure()));
    base::OneShotTimer deadline;
    deadline.Start(FROM_HERE, timeout, loop.QuitClosure());
    if (!request->result) { loop.Run(); }
  }
  request->complete.Signal();
}
}  // namespace

scoped_refptr<os_crypt_async::Encryptor> LoadProfileEncryptor(
    ProfileProviderFactory providers, base::TimeDelta timeout) {
  if (timeout <= base::TimeDelta()) { return nullptr; }
  // One process-owned worker keeps a blocked Keychain call from blocking shutdown.
  static base::NoDestructor<Worker> worker;
  auto runner = worker->runner();
  auto request = std::make_shared<Request>();
  if (!runner || !runner->PostTask(FROM_HERE, base::BindOnce(
          &Load, std::move(providers), timeout, request))) { return nullptr; }
  if (!request->complete.TimedWait(timeout)) {
    request->cancelled.store(true);
    return nullptr;
  }
  return request->result;
}
}  // namespace cm_browser
