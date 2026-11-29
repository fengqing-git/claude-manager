"""Apply the same local cache grant to new private-CDP cache reads."""

from pathlib import Path
from local_services import cache

PATHS = ("third_party/blink/renderer/modules/cache_storage/inspector_cache_storage_agent.cc",)
HERE = Path(__file__).resolve().parent


def apply(path, source, once):
    if path not in PATHS:
        raise ValueError("Unknown inspector cache source: " + path)
    header = '#include "third_party/blink/renderer/modules/cache_storage/inspector_cache_storage_agent.h"'
    source = once(source, header, header + '''
#include "third_party/blink/renderer/core/loader/cm_local_service_fetch.h"
#include "third_party/blink/renderer/core/loader/cm_local_service_body_access.h"
#include "third_party/blink/renderer/core/dom/abort_signal.h"
#include "third_party/blink/renderer/platform/heap/persistent.h"
''')
    marker = "const char* CacheStorageErrorString("
    source = once(source, marker,
                  (HERE / "cm_local_cache_inspector_helpers.cc").read_text() + "\n" + marker)
    source = once(source, "  void SendSuccess(Args... args) {\n",
                  "  void SendSuccess(Args... args) {\n"
                  "    if (!CheckCmLocalAccess()) { return; }\n")
    source = once(source, "  base::OnceCallback<void(ProtocolResponse)> GetFailureCallback() {\n", '''  bool BindCmContext(ExecutionContext* context) {
    cm_access_ = std::make_shared<CmInspectorCacheAccess>(context);
    return CheckCmLocalAccess();
  }
  bool CheckCmLocalAccess() {
    if (!request_callback_) { return false; }
    if (cm_access_ && !cm_access_->IsAllowed()) {
      SendFailure(ProtocolResponse::ServerError("Local service access is not allowed"));
      return false;
    }
    return true;
  }
  bool CheckCmURL(const KURL& url) {
    if (!CheckCmLocalAccess()) { return false; }
    if (cm_access_ && !cm_access_->AllowsURL(url)) {
      SendFailure(ProtocolResponse::ServerError("Local service access is not allowed"));
      return false;
    }
    return true;
  }
  bool CheckCmResponse(const mojom::blink::FetchAPIResponse& response) {
    if (!CheckCmLocalAccess()) { return false; }
    if (cm_access_ && !cm_access_->AllowsResponse(response)) {
      SendFailure(ProtocolResponse::ServerError("Local service access is not allowed"));
      return false;
    }
    return true;
  }
  CmLocalBodyAccess* CmBodyAccess(const KURL& key) {
    return cm_access_ ? cm_access_->BodyAccess(key) : nullptr;
  }

  base::OnceCallback<void(ProtocolResponse)> GetFailureCallback() {
''')
    source = once(source, "  std::unique_ptr<RequestCallback> request_callback_;\n",
                  "  std::unique_ptr<RequestCallback> request_callback_;\n"
                  "  std::shared_ptr<CmInspectorCacheAccess> cm_access_;\n")
    for name in ("requestEntries", "requestCachedResponse", "deleteCache", "deleteEntry"):
        def bind(text):
            anchor = "  String cache_name;\n"
            return once(text, anchor,
                        "  if (!callback_wrapper->BindCmContext(CmCacheContextForId(frames_, cache_id))) { return; }\n"
                        + anchor)
        source = cache.function(source, "InspectorCacheStorageAgent::" + name, bind, once)
    def names(text):
        anchor = "  auto cache_storage = GetCacheStorageRemote(\n"
        return once(text, anchor,
                    "  auto* cm_frame = frames_->FrameWithStorageKey(storage_key);\n"
                    "  if (!callback_wrapper->BindCmContext(cm_frame ? cm_frame->DomWindow() : nullptr)) { return; }\n"
                    + anchor)
    source = cache.function(source, "InspectorCacheStorageAgent::requestCacheNames", names, once)
    def requested(text):
        return once(text, "  auto request = mojom::blink::FetchAPIRequest::New();\n",
                    "  if (!callback_wrapper->CheckCmURL(KURL(request_url))) { return; }\n"
                    "  auto request = mojom::blink::FetchAPIRequest::New();\n")
    source = cache.function(source, "InspectorCacheStorageAgent::requestCachedResponse", requested, once)
    def remote_scope(text):
        return once(text, "  if (storage_bucket_name.has_value()) {\n",
                    "  if (!CmLocalStateAllowed(frame->DomWindow())) {\n"
                    "    return base::unexpected(ProtocolResponse::ServerError(\n"
                    "        \"Local service access is not allowed\"));\n  }\n"
                    "  if (storage_bucket_name.has_value()) {\n")
    source = cache.function(source, "InspectorCacheStorageAgent::GetCacheStorageRemote", remote_scope, once)
    source = once(source, "    Vector<mojom::blink::FetchAPIRequestPtr> requests;\n",
                  "    if (!callback_wrapper_->CheckCmLocalAccess()) { return; }\n"
                  "    for (const auto& request : old_requests) {\n"
                  "      if (!callback_wrapper_->CheckCmURL(request->url)) { return; }\n"
                  "    }\n"
                  "    Vector<mojom::blink::FetchAPIRequestPtr> requests;\n")
    source = once(source, "    DCHECK_GT(num_responses_left_, 0);\n",
                  "    if (!callback_wrapper_->CheckCmURL(request->url) ||\n"
                  "        !callback_wrapper_->CheckCmResponse(*response)) { return; }\n"
                  "    DCHECK_GT(num_responses_left_, 0);\n")
    source = once(source, "\n              if (!result.has_value()) {\n",
                  "\n              if (!self->callback_wrapper_->CheckCmLocalAccess()) { return; }\n"
                  "              if (!result.has_value()) {\n")
    def response_callback(text):
        anchor = "            if (!result.has_value()) {\n"
        text = once(text, anchor,
                    "            if (!callback_wrapper->CheckCmLocalAccess()) { return; }\n" + anchor)
        anchor = "              std::unique_ptr<protocol::DictionaryValue> headers =\n"
        text = once(text, anchor,
                    "              if (!result.value()->is_response()) {\n"
                    "                callback_wrapper->SendFailure(ProtocolResponse::ServerError(\n"
                    "                    \"Unexpected cache response\"));\n                return;\n              }\n"
                    "              if (!callback_wrapper->CheckCmResponse(*result.value()->get_response())) { return; }\n"
                    + anchor)
        return once(text, "                  callback_wrapper);\n",
                    "                  callback_wrapper,\n"
                    "                  result.value()->get_response()->cm_cache_request_url.value_or(KURL()));\n")
    source = cache.function(source, "InspectorCacheStorageAgent::requestCachedResponse", response_callback, once)
    start = source.index("class CachedResponseFileReaderLoaderClient final")
    end = source.index("\nInspectorCacheStorageAgent::InspectorCacheStorageAgent", start)
    before = source[start:end]
    text = before.replace("          callback_wrapper) {", "          callback_wrapper, const KURL& cm_key) {")
    text = once(text, "        std::move(task_runner), std::move(blob), callback_wrapper);",
                "        std::move(task_runner), std::move(blob), callback_wrapper, cm_key);")
    text = once(text, "          callback_wrapper)\n", "          callback_wrapper, const KURL& cm_key)\n")
    text = once(text, "    loader_->Start(std::move(blob));\n", '''    cm_body_access_ = callback_wrapper_->CmBodyAccess(cm_key);
    if (cm_body_access_) {
      if (!cm_body_access_->IsAllowed() || cm_body_access_->Signal()->aborted()) {
        CancelCmLocal();
        return;
      }
      cm_abort_handle_ = cm_body_access_->Signal()->AddAlgorithm(
          BindOnce(&CachedResponseFileReaderLoaderClient::CancelCmLocal, WrapWeakPersistent(this)));
    }
    if (!callback_wrapper_->CheckCmLocalAccess()) { dispose(); return; }
    loader_->Start(std::move(blob));
''')
    text = once(text, "  void DidFinishLoading() override {\n", "  void DidFinishLoading() override {\n"
                "    if (cm_cancelled_ || !callback_wrapper_->CheckCmLocalAccess()) { CancelCmLocal(); return; }\n")
    text = once(text, "  void DidFail(FileErrorCode error) override {\n", "  void DidFail(FileErrorCode error) override {\n"
                "    if (cm_cancelled_) { dispose(); return; }\n")
    text = once(text, "    data_.Append(data);\n", "    if (cm_cancelled_ || !callback_wrapper_->CheckCmLocalAccess()) { CancelCmLocal(); return FileErrorCode::kSecurityErr; }\n"
                "    data_.Append(data);\n")
    text = once(text, "    visitor->Trace(loader_);\n", "    visitor->Trace(loader_);\n"
                "    visitor->Trace(cm_body_access_);\n    visitor->Trace(cm_abort_handle_);\n")
    text = once(text, "  void dispose() {\n", '''  void CancelCmLocal() {
    if (cm_cancelled_) { return; }
    cm_cancelled_ = true;
    Persistent<CachedResponseFileReaderLoaderClient> self(this);
    auto callback = callback_wrapper_;
    if (loader_) { loader_->Cancel(); }
    if (callback) { callback->SendFailure(ProtocolResponse::ServerError("Local service access is not allowed")); }
    data_ = SegmentedBuffer();
    dispose();
  }

  void dispose() {
    cm_abort_handle_ = nullptr;
    cm_body_access_ = nullptr;
    callback_wrapper_ = nullptr;
''')
    text = once(text, "  Member<FileReaderLoader> loader_;\n", "  Member<FileReaderLoader> loader_;\n"
                "  Member<CmLocalBodyAccess> cm_body_access_;\n"
                "  Member<AbortSignal::AlgorithmHandle> cm_abort_handle_;\n"
                "  bool cm_cancelled_ = false;\n")
    return once(source, before, text)
