// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "content/common/service_worker/cm_local_service_body_relay.h"

#include <algorithm>
#include <utility>

#include "base/functional/bind.h"
#include "base/location.h"
#include "base/task/sequenced_task_runner.h"
#include "net/base/net_errors.h"

namespace content {

CmLocalBodyRelay::CmLocalBodyRelay(mojo::ScopedDataPipeConsumerHandle input,
                                   base::RepeatingCallback<bool()> allowed,
                                   base::OnceCallback<void(int)> complete)
    : input_(std::move(input)),
      readable_(FROM_HERE, mojo::SimpleWatcher::ArmingPolicy::MANUAL),
      writable_(FROM_HERE, mojo::SimpleWatcher::ArmingPolicy::MANUAL),
      allowed_(std::move(allowed)),
      complete_(std::move(complete)) {
  MojoCreateDataPipeOptions options{
      sizeof(options), MOJO_CREATE_DATA_PIPE_FLAG_NONE, 1, 64 * 1024};
  if (!input_.is_valid() ||
      mojo::CreateDataPipe(&options, output_, consumer_) != MOJO_RESULT_OK) {
    Cancel();
    return;
  }
  MojoResult read_watch = readable_.Watch(
      input_.get(),
      MOJO_HANDLE_SIGNAL_READABLE | MOJO_HANDLE_SIGNAL_PEER_CLOSED,
      MOJO_WATCH_CONDITION_SATISFIED,
      base::BindRepeating(&CmLocalBodyRelay::Ready, base::Unretained(this)));
  MojoResult write_watch = writable_.Watch(
      output_.get(),
      MOJO_HANDLE_SIGNAL_WRITABLE | MOJO_HANDLE_SIGNAL_PEER_CLOSED,
      MOJO_WATCH_CONDITION_SATISFIED,
      base::BindRepeating(&CmLocalBodyRelay::Ready, base::Unretained(this)));
  if (read_watch != MOJO_RESULT_OK || write_watch != MOJO_RESULT_OK) {
    Cancel();
  }
}

CmLocalBodyRelay::~CmLocalBodyRelay() {
  Cancel();
}

mojo::ScopedDataPipeConsumerHandle CmLocalBodyRelay::TakeConsumer() {
  return std::move(consumer_);
}

void CmLocalBodyRelay::Start() {
  if (!base::SequencedTaskRunner::GetCurrentDefault()->PostTask(
          FROM_HERE, base::BindOnce(&CmLocalBodyRelay::Pump,
                                    weak_factory_.GetWeakPtr()))) {
    Finish(net::ERR_ABORTED);
  }
}

void CmLocalBodyRelay::Cancel() {
  weak_factory_.InvalidateWeakPtrs();
  readable_.Cancel();
  writable_.Cancel();
  input_.reset();
  output_.reset();
  consumer_.reset();
  complete_.Reset();
}

void CmLocalBodyRelay::Ready(MojoResult, const mojo::HandleSignalsState&) {
  Pump();
}

void CmLocalBodyRelay::Pump() {
  if (!complete_) {
    return;
  }
  size_t budget = 64 * 1024;
  while (budget) {
    if (!allowed_.Run()) {
      Finish(net::ERR_NETWORK_ACCESS_DENIED);
      return;
    }
    base::span<const uint8_t> input;
    MojoResult read =
        input_->BeginReadData(MOJO_BEGIN_READ_DATA_FLAG_NONE, input);
    if (read == MOJO_RESULT_SHOULD_WAIT) {
      readable_.ArmOrNotify();
      return;
    }
    if (read == MOJO_RESULT_FAILED_PRECONDITION) {
      eof_ = true;
      Finish(net::OK);
      return;
    }
    if (read != MOJO_RESULT_OK) {
      Finish(net::ERR_FAILED);
      return;
    }
    base::span<uint8_t> output;
    MojoResult write =
        output_->BeginWriteData(1, MOJO_BEGIN_WRITE_DATA_FLAG_NONE, output);
    if (write != MOJO_RESULT_OK) {
      input_->EndReadData(0);
      if (write == MOJO_RESULT_SHOULD_WAIT) {
        writable_.ArmOrNotify();
      } else {
        Finish(net::ERR_ABORTED);
      }
      return;
    }
    size_t count = std::min({budget, input.size(), output.size()});
    output.first(count).copy_from(input.first(count));
    MojoResult written = output_->EndWriteData(count);
    MojoResult consumed = input_->EndReadData(count);
    if (written != MOJO_RESULT_OK || consumed != MOJO_RESULT_OK) {
      Finish(net::ERR_FAILED);
      return;
    }
    budget -= count;
  }
  Start();
}

void CmLocalBodyRelay::Finish(int error) {
  auto complete = std::move(complete_);
  Cancel();
  if (complete) {
    std::move(complete).Run(error);
  }
}

}  // namespace content
