// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef CONTENT_COMMON_SERVICE_WORKER_CM_LOCAL_SERVICE_BODY_RELAY_H_
#define CONTENT_COMMON_SERVICE_WORKER_CM_LOCAL_SERVICE_BODY_RELAY_H_

#include "base/functional/callback.h"
#include "base/memory/weak_ptr.h"
#include "content/common/content_export.h"
#include "mojo/public/cpp/system/data_pipe.h"
#include "mojo/public/cpp/system/simple_watcher.h"

namespace content {

// The input is read only when the fixed-size output pipe has room.
class CONTENT_EXPORT CmLocalBodyRelay final {
 public:
  CmLocalBodyRelay(mojo::ScopedDataPipeConsumerHandle input,
                   base::RepeatingCallback<bool()> allowed,
                   base::OnceCallback<void(int)> complete);
  ~CmLocalBodyRelay();
  bool valid() const { return consumer_.is_valid(); }
  mojo::ScopedDataPipeConsumerHandle TakeConsumer();
  void Start();
  void Cancel();
  bool eof() const { return eof_; }

 private:
  void Pump();
  void Ready(MojoResult, const mojo::HandleSignalsState&);
  void Finish(int error);
  mojo::ScopedDataPipeConsumerHandle input_;
  mojo::ScopedDataPipeProducerHandle output_;
  mojo::ScopedDataPipeConsumerHandle consumer_;
  mojo::SimpleWatcher readable_;
  mojo::SimpleWatcher writable_;
  base::RepeatingCallback<bool()> allowed_;
  base::OnceCallback<void(int)> complete_;
  bool eof_ = false;
  base::WeakPtrFactory<CmLocalBodyRelay> weak_factory_{this};
};

}  // namespace content
#endif  // CONTENT_COMMON_SERVICE_WORKER_CM_LOCAL_SERVICE_BODY_RELAY_H_
