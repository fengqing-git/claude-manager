"""Keep local worker loaders and their bounded body pipes revocable."""

from local_services import sw

PATHS = (
    "content/common/BUILD.gn",
    "content/test/BUILD.gn",
    "content/browser/service_worker/service_worker_main_resource_loader.h",
    "content/browser/service_worker/service_worker_main_resource_loader.cc",
    "content/renderer/service_worker/service_worker_subresource_loader.h",
    "content/renderer/service_worker/service_worker_subresource_loader.cc",
)


def apply(path, source, once):
    if path == "content/common/BUILD.gn":
        return once(source, '    "service_worker/race_network_request_read_buffer_manager.h",',
                    '    "service_worker/race_network_request_read_buffer_manager.h",\n'
                    '    "service_worker/cm_local_service_body_relay.h",\n'
                    '    "service_worker/cm_local_service_body_relay.cc",')
    if path == "content/test/BUILD.gn":
        return once(source, '    "../common/service_worker/race_network_request_read_buffer_manager_unittest.cc",',
                    '    "../common/service_worker/race_network_request_read_buffer_manager_unittest.cc",\n'
                    '    "../common/service_worker/cm_local_service_body_relay_unittest.cc",')
    main = "/browser/" in path
    name = "ServiceWorkerMainResourceLoader" if main else "ServiceWorkerSubresourceLoader"
    if path.endswith(".h"):
        anchor = '#include "base/memory/weak_ptr.h"'
        source = once(source, anchor, anchor + '\n'
                      '#include "net/base/cm_local_service_operation.h"\n'
                      '#include "content/common/service_worker/cm_local_service_body_relay.h"')
        return once(source, "  std::unique_ptr<StreamWaiter> stream_waiter_;\n",
                    "  std::unique_ptr<StreamWaiter> stream_waiter_;\n"
                    "  bool CmLocalOperationAllowed() const;\n"
                    "  void CmLocalCancel();\n"
                    "  void CmLocalBodyFinished(int error);\n"
                    "  std::unique_ptr<net::cm_local_services::ScopedOperation> cm_local_operation_;\n"
                    "  std::unique_ptr<CmLocalBodyRelay> cm_local_body_relay_;\n"
                    "  bool cm_local_cancelled_ = false;\n"
                    "  bool cm_local_completion_sent_ = false;\n"
                    "  bool cm_local_pending_success_ = false;\n")
    anchor = '#include "' + path[:-3] + '.h"'
    source = once(source, anchor, anchor + '\n#include "net/base/cm_local_service_url.h"')
    fields = "    fetch_dispatcher_.reset();\n" if main else ""
    methods = '''bool NAME::CmLocalOperationAllowed() const {
  namespace local = net::cm_local_services;
  if (!cm_local_operation_) { return true; }
  if (!cm_local_operation_->IsAllowed()) { return false; }
  auto destination = local::FromUrl(resource_request_.url);
  if (local::ClassifyHost(destination.host) == local::HostKind::kExternal ||
      !local::CurrentPolicy().Required()) { return true; }
  auto endpoint = local::LocalEndpoint(destination);
  return endpoint && local::CurrentPolicy().Allows(*endpoint) &&
         cm_local_operation_->IsAllowed();
}

void NAME::CmLocalCancel() {
  if (cm_local_cancelled_) { return; }
  cm_local_cancelled_ = true;
  cm_local_pending_success_ = false;
  if (cm_local_body_relay_) { cm_local_body_relay_->Cancel(); }
  body_as_blob_.reset();
  stream_waiter_.reset();
FIELDS  if (url_loader_client_.is_bound() && !cm_local_completion_sent_) {
    CommitCompleted(net::ERR_NETWORK_ACCESS_DENIED,
                    "Local service access is not allowed");
  }
}

void NAME::CmLocalBodyFinished(int error) {
  if (cm_local_cancelled_ || cm_local_completion_sent_) { return; }
  if (!CmLocalOperationAllowed()) { CmLocalCancel(); return; }
  if (error != net::OK || cm_local_pending_success_) {
    cm_local_pending_success_ = false;
    CommitCompleted(error, "Local service body relay completed");
  }
}

'''.replace("NAME", name).replace("FIELDS", fields)
    source = once(source, "void " + name + "::StartRequest(",
                  methods + "void " + name + "::StartRequest(")
    def start(text):
        anchor = "  TransitionToStatus(Status::kStarted);\n"
        return once(text, anchor, anchor + '''  if (!cm_local_operation_ || cm_local_operation_->revision() == 0) {
    cm_local_operation_ = std::make_unique<net::cm_local_services::ScopedOperation>(
        net::cm_local_services::FromUrl(resource_request_.url), std::nullopt,
        base::BindOnce(&NAME::CmLocalCancel, weak_factory_.GetWeakPtr()),
        net::cm_local_services::ClassifyHost(resource_request_.url.host()) ==
                net::cm_local_services::HostKind::kExternal
            ? std::nullopt : resource_request_.cm_local_revision);
    if (cm_local_operation_->revision() != 0) {
      resource_request_.cm_local_revision = cm_local_operation_->revision();
    }
  }
  if (cm_local_cancelled_ || !CmLocalOperationAllowed()) {
    CmLocalCancel();
    return;
  }
'''.replace("NAME", name))
    source = sw.function(source, name + "::StartRequest", start, once)
    check = '''  if (cm_local_cancelled_ || cm_local_completion_sent_) { return; }
  if (!CmLocalOperationAllowed()) { CmLocalCancel(); return; }
'''
    names = ("DidDispatchFetchEvent", "StartResponse", "HandleRedirect") if main else (
        "OnResponse", "OnResponseStream", "OnFallback", "StartResponse", "HandleRedirect")
    for method in names:
        def fence(text):
            brace = text.index("{\n") + 2
            return text[:brace] + check + text[brace:]
        source = sw.function(source, name + "::" + method, fence, once)
    if main:
        def fallback(text):
            brace = text.index("{\n") + 2
            return text[:brace] + '''  if (cm_local_cancelled_) { return; }
  if (!CmLocalOperationAllowed()) { CmLocalCancel(); return; }
''' + text[brace:]
        source = sw.function(source, name + "::Fallback", fallback, once)
    def body(text):
        brace = text.index("{\n") + 2
        text = text[:brace] + check + '''  if (cm_local_operation_ && cm_local_operation_->revision() != 0 &&
      response_body.is_valid()) {
    cm_local_body_relay_ = std::make_unique<CmLocalBodyRelay>(
        std::move(response_body),
        base::BindRepeating([](base::WeakPtr<NAME> self) {
          return self && self->CmLocalOperationAllowed();
        }, weak_factory_.GetWeakPtr()),
        base::BindOnce(&NAME::CmLocalBodyFinished,
                       weak_factory_.GetWeakPtr()));
    if (!cm_local_body_relay_->valid()) {
      CommitCompleted(net::ERR_INSUFFICIENT_RESOURCES,
                      "Cannot create local service body relay");
      return;
    }
    response_body = cm_local_body_relay_->TakeConsumer();
  }
'''.replace("NAME", name) + text[brace:]
        anchor = "      std::move(head), std::move(response_body), std::move(cached_metadata));\n"
        return once(text, anchor, anchor + "  if (cm_local_body_relay_) { cm_local_body_relay_->Start(); }\n")
    source = sw.function(source, name + "::CommitResponseBody", body, once)
    def complete(text):
        brace = text.index("{\n") + 2
        text = text[:brace] + '''  const bool cm_local = cm_local_operation_ &&
      cm_local_operation_->revision() != 0;
  if (cm_local) {
    if (cm_local_completion_sent_) { return; }
    if (!cm_local_cancelled_ && !CmLocalOperationAllowed()) {
      CmLocalCancel();
      return;
    }
    if (error_code == net::OK && cm_local_body_relay_ &&
        !cm_local_body_relay_->eof()) {
      cm_local_pending_success_ = true;
      return;
    }
    cm_local_completion_sent_ = true;
    if (error_code != net::OK && cm_local_body_relay_) {
      cm_local_body_relay_->Cancel();
    }
  }
''' + text[brace:]
        return once(text, "  TransitionToStatus(Status::kCompleted);\n",
                    "  if (!cm_local || status_ != Status::kCompleted) {\n"
                    "    TransitionToStatus(Status::kCompleted);\n  }\n")
    return sw.function(source, name + "::CommitCompleted", complete, once)
