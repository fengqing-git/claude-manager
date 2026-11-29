// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "chrome/browser/cm_browser_devtools.h"

#include <utility>

#include "base/containers/span.h"
#include "base/functional/bind.h"
#include "base/memory/raw_ptr.h"
#include "base/strings/string_view_util.h"
#include "base/task/single_thread_task_runner.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/common/cm_browser_mode.h"
#include "content/public/browser/browser_thread.h"
#include "content/public/browser/devtools_agent_host.h"
#include "content/public/browser/devtools_agent_host_client.h"
#include "content/public/browser/render_frame_host.h"
#include "url/gurl.h"

namespace cm_browser {

class DevToolsBridge::Client : public content::DevToolsAgentHostClient {
 public:
  Client(DevToolsBridge* owner, std::string generation, base::FilePath profile)
      : owner_(owner),
        generation_(std::move(generation)),
        profile_(std::move(profile)),
        cancelled_(
            base::MakeRefCounted<base::RefCountedData<base::AtomicFlag>>()) {}
  ~Client() override {
    Cancel();
    if (host_) {
      host_->DetachClient(this);
    }
  }
  bool Attach() {
    host_ = content::DevToolsAgentHost::CreateForBrowser(
        nullptr, content::DevToolsAgentHost::CreateServerSocketCallback());
    return host_ && host_->AttachClient(this);
  }
  void Dispatch(std::string message) {
    if (cancelled_->data.IsSet()) {
      return;
    }
    if (auto error = DevToolsRequestError(message)) {
      owner_->Message(generation_, *error);
      return;
    }
    host_->DispatchProtocolMessage(this, base::as_byte_span(message));
  }
  void Cancel() { cancelled_->data.Set(); }
  auto token() const { return cancelled_; }
  DevToolsAssembler& assembler() { return assembler_; }

 private:
  void DispatchProtocolMessage(content::DevToolsAgentHost* host,
                               base::span<const uint8_t> message) override {
    if (host_.get() == host && !cancelled_->data.IsSet()) {
      owner_->Message(generation_, base::as_string_view(message));
    }
  }
  void AgentHostClosed(content::DevToolsAgentHost* host) override {
    if (host_.get() == host) {
      host_.reset();
      owner_->ScheduleDetach(generation_, "closed");
    }
  }
  bool MayAttachToURL(const GURL& url, bool is_webui) override {
    return DevToolsMayAttachToURL(url, is_webui);
  }
  bool MayAttachToRenderFrameHost(content::RenderFrameHost* frame) override {
    return frame &&
           DevToolsMayAttachToURL(frame->GetLastCommittedURL(),
                                  frame->GetWebUI() != nullptr) &&
           Profile::FromBrowserContext(frame->GetBrowserContext())
                   ->GetOriginalProfile()
                   ->GetPath() == profile_;
  }
  bool IsTrusted() override { return true; }
  bool MayReadLocalFiles() override { return false; }
  bool MayWriteLocalFiles() override { return false; }
  bool AllowUnsafeOperations() override { return false; }

  const raw_ptr<DevToolsBridge> owner_;
  const std::string generation_;
  const base::FilePath profile_;
  const scoped_refptr<base::RefCountedData<base::AtomicFlag>> cancelled_;
  scoped_refptr<content::DevToolsAgentHost> host_;
  DevToolsAssembler assembler_;
};

DevToolsBridge::DevToolsBridge(base::FilePath profile, Output output)
    : profile_(std::move(profile)), output_(std::move(output)) {}

DevToolsBridge::~DevToolsBridge() {
  Reset();
}

bool DevToolsBridge::Handle(std::string_view frame) {
  DCHECK_CURRENTLY_ON(content::BrowserThread::UI);
  auto command = ParseDevToolsCommand(frame);
  if (!command) {
    return false;
  }
  if (command->operation == DevToolsOperation::kInvalid || !IsManaged()) {
    if (!command->generation.empty()) {
      Reply(command->generation, "invalid_frame");
    }
    return true;
  }
  if (command->operation == DevToolsOperation::kAttach) {
    Attach(command->generation);
    return true;
  }
  auto found = clients_.find(command->generation);
  if (found == clients_.end()) {
    Reply(command->generation, "unknown_generation");
    return true;
  }
  if (command->operation == DevToolsOperation::kDetach) {
    Detach(command->generation, "requested");
    return true;
  }
  auto result = found->second->assembler().Push(
      *command, kDevToolsInputBudget - Buffered());
  switch (result) {
    case DevToolsAssembler::Result::kComplete:
      found->second->Dispatch(found->second->assembler().TakeMessage());
      break;
    case DevToolsAssembler::Result::kInvalid:
      Detach(command->generation, "invalid_message");
      break;
    case DevToolsAssembler::Result::kLimit:
      Detach(command->generation, "limit");
      break;
    case DevToolsAssembler::Result::kIncomplete:
      break;
  }
  return true;
}

void DevToolsBridge::Attach(const std::string& generation) {
  if (clients_.contains(generation)) {
    Reply(generation, "already_attached");
    return;
  }
  if (generations_.contains(generation)) {
    Reply(generation, "generation_reused");
    return;
  }
  if (clients_.size() >= kDevToolsConnections ||
      generations_.size() >= kDevToolsGenerations) {
    Reply(generation, "capacity");
    return;
  }
  generations_.insert(generation);
  auto client = std::make_unique<Client>(this, generation, profile_);
  auto* raw = client.get();
  clients_.emplace(generation, std::move(client));
  if (!raw->Attach()) {
    clients_.erase(generation);
    Reply(generation, "attach_failed");
    return;
  }
  if (!output_.Run({generation, "devtools_attached", {}, raw->token()})) {
    Detach(generation, "limit");
  }
}

void DevToolsBridge::Detach(const std::string& generation,
                            std::string_view reason) {
  auto found = clients_.find(generation);
  if (found == clients_.end()) {
    return;
  }
  clients_.erase(found);
  output_.Run({generation, "devtools_detached", std::string(reason), nullptr});
}

void DevToolsBridge::ScheduleDetach(const std::string& generation,
                                    std::string reason) {
  auto found = clients_.find(generation);
  if (found == clients_.end() || found->second->token()->data.IsSet()) {
    return;
  }
  found->second->Cancel();
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
      FROM_HERE,
      base::BindOnce(&DevToolsBridge::Detach, weak_factory_.GetWeakPtr(),
                     generation, std::move(reason)));
}

void DevToolsBridge::Reply(const std::string& generation,
                           std::string_view reason) {
  output_.Run({generation, "devtools_error", std::string(reason), nullptr});
}

void DevToolsBridge::Message(const std::string& generation,
                             std::string_view message) {
  auto found = clients_.find(generation);
  if (found == clients_.end()) {
    return;
  }
  if (message.empty() || message.size() > kDevToolsOutputBytes ||
      !output_.Run({generation, "devtools", std::string(message),
                    found->second->token()})) {
    ScheduleDetach(generation, "limit");
  }
}

size_t DevToolsBridge::Buffered() const {
  size_t total = 0;
  for (const auto& [generation, client] : clients_) {
    total += client->assembler().buffered();
  }
  return total;
}

void DevToolsBridge::Reset() {
  DCHECK_CURRENTLY_ON(content::BrowserThread::UI);
  weak_factory_.InvalidateWeakPtrs();
  clients_.clear();
}

}  // namespace cm_browser
