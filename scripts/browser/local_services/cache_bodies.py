"""Bind cache bodies and all clone/tee branches to revocable local grants."""

from local_services import cache

PATHS = (
    "third_party/blink/renderer/core/fetch/body_stream_buffer.h",
    "third_party/blink/renderer/core/fetch/body_stream_buffer.cc",
    "third_party/blink/renderer/core/fetch/response.cc",
    "third_party/blink/renderer/core/fetch/fetch_manager.cc",
    "third_party/blink/renderer/modules/cache_storage/cache_utils.cc",
)
HEADER = "third_party/blink/renderer/core/loader/cm_local_service_body_access.h"


def apply(path, source, once):
    if path.endswith("/body_stream_buffer.h"):
        source = once(source, "class CachedMetadataHandler;\n",
                      "class CachedMetadataHandler;\nclass CmLocalBodyAccess;\n")
        source = once(source, '#include "third_party/blink/renderer/platform/heap/garbage_collected.h"',
                      '#include "third_party/blink/renderer/platform/heap/garbage_collected.h"\n'
                      '#include "third_party/blink/renderer/platform/heap/collection_support/heap_vector.h"')
        source = once(source, "  ReadableStream* Stream() { return stream_.Get(); }\n",
                      "  ReadableStream* Stream() { return stream_.Get(); }\n"
                      "  void BindCmLocalServiceAccess(CmLocalBodyAccess* access);\n")
        source = once(source, "  void Abort();\n", "  void Abort();\n"
                      "  bool CheckCmLocalServiceAccess();\n"
                      "  void AbortCmLocalService();\n")
        return once(source, "  Member<AbortSignal> signal_;\n",
                    "  Member<AbortSignal> signal_;\n"
                    "  HeapVector<Member<CmLocalBodyAccess>> cm_local_accesses_;\n"
                    "  HeapVector<Member<AbortSignal::AlgorithmHandle>> cm_local_abort_handles_;\n"
                    "  Member<FetchDataLoader::Client> cm_local_loader_client_;\n"
                    "  bool cm_local_aborted_ = false;\n")
    include = '#include "' + path[:-3] + '.h"\n'
    source = once(source, include, include + '#include "' + HEADER + '"\n')
    if path.endswith("/body_stream_buffer.cc"):
        return _body(source, once)
    if path.endswith("/fetch_manager.cc"):
        source = once(source, "  void NotifyFinished();\n", "  void NotifyFinished();\n"
                      "  bool CheckCmLocalServiceAccess();\n")
        source = once(source, "  Member<PlaceHolderBytesConsumer> place_holder_body_;\n",
                      "  Member<PlaceHolderBytesConsumer> place_holder_body_;\n"
                      "  Member<CmLocalBodyAccess> cm_local_body_access_;\n")
        source = once(source, "  url_list_.push_back(fetch_request_data->Url());\n", '''  url_list_.push_back(fetch_request_data->Url());
  if (net::cm_local_services::ClassifyHost(
          net::cm_local_services::FromUrl(GURL(fetch_request_data->Url())).host) !=
      net::cm_local_services::HostKind::kExternal) {
    cm_local_body_access_ = CmLocalBodyAccess::Create(
        execution_context, fetch_request_data->Url());
  }
''')
        source = once(source, "  visitor->Trace(place_holder_body_);\n", "  visitor->Trace(place_holder_body_);\n"
                      "  visitor->Trace(cm_local_body_access_);\n")
        source = once(source, '#include "' + HEADER + '"', '#include "' + HEADER + '"\n'
                      '#include "net/base/cm_local_service_url.h"')
        def received(text):
            brace = text.index("{\n") + 2
            text = text[:brace] + "  if (!CheckCmLocalServiceAccess()) { return; }\n" + text[brace:]
            anchor = "                               cached_metadata_handler_));\n"
            return once(text, anchor, anchor + "  response_data->InternalBuffer()->BindCmLocalServiceAccess(cm_local_body_access_);\n")
        source = cache.function(source, "FetchManager::Loader::DidReceiveResponse", received, once)
        def redirect(text):
            brace = text.index("{\n") + 2
            return text[:brace] + "  if (!CheckCmLocalServiceAccess()) { return false; }\n" + text[brace:]
        source = cache.function(source, "FetchManager::Loader::WillFollowRedirect", redirect, once)
        method = '''bool FetchManager::Loader::CheckCmLocalServiceAccess() {
  if (!cm_local_body_access_ || cm_local_body_access_->IsAllowed()) {
    return true;
  }
  if (threadable_loader_) {
    auto loader = threadable_loader_;
    threadable_loader_ = nullptr;
    loader->Cancel();
  }
  Failed("Local service access was revoked", nullptr);
  return false;
}

'''
        return once(source, "void FetchManager::Loader::NotifyFinished() {\n",
                    method + "void FetchManager::Loader::NotifyFinished() {\n")
    if path.endswith("/response.cc"):
        anchor = "        fetch_api_response.side_data_blob));\n"
        return once(source, anchor, anchor + '''    if (fetch_api_response.cm_cache_request_url) {
      response->InternalBuffer()->BindCmLocalServiceAccess(
          CmLocalBodyAccess::Create(ExecutionContext::From(script_state),
                                   *fetch_api_response.cm_cache_request_url));
    }
''')
    if path.endswith("/cache_utils.cc"):
        anchor = "      std::move(response->side_data_blob)));\n"
        return once(source, anchor, anchor + '''  if (response->cm_cache_request_url) {
    fetch_data->InternalBuffer()->BindCmLocalServiceAccess(
        CmLocalBodyAccess::Create(context, *response->cm_cache_request_url));
  }
''')
    raise ValueError("Unknown revocable cache body source: " + path)


def _body(source, once):
    source = once(source, '#include "third_party/blink/renderer/core/streams/readable_stream.h"',
                  '#include "third_party/blink/renderer/core/streams/readable_stream.h"\n'
                  '#include "third_party/blink/renderer/core/streams/readable_stream_default_controller.h"')
    source = once(source, '#include "third_party/blink/renderer/platform/heap/garbage_collected.h"',
                  '#include "third_party/blink/renderer/platform/heap/garbage_collected.h"\n'
                  '#include "third_party/blink/renderer/platform/heap/persistent.h"')
    start = source.index("class BodyStreamBuffer::LoaderClient final")
    end = source.index("\n// Use a Create() method", start)
    before = source[start:end]
    after = before.replace("    buffer_->EndLoading();\n", "    if (!buffer_->CheckCmLocalServiceAccess()) { return; }\n    buffer_->EndLoading();\n")
    after = once(after, "    client_->DidFetchDataStartedDataPipe(std::move(data_pipe),\n",
                 "    if (!buffer_->CheckCmLocalServiceAccess()) { return; }\n"
                 "    client_->DidFetchDataStartedDataPipe(std::move(data_pipe),\n")
    if after == before:
        raise ValueError("The body loader completion paths were not updated")
    source = once(source, before, after)
    for name in ("DrainAsBlobDataHandle", "DrainAsFormData"):
        def guard(text):
            brace = text.index("{\n") + 2
            return text[:brace] + ("  if (!CheckCmLocalServiceAccess() || !cm_local_accesses_.empty()) { return nullptr; }\n") + text[brace:]
        source = cache.function(source, "BodyStreamBuffer::" + name, guard, once)
    for name in ("DrainAsChunkedDataPipeGetter", "OnStateChange", "ProcessData"):
        def guard(text):
            brace = text.index("{\n") + 2
            return text[:brace] + "  if (!CheckCmLocalServiceAccess()) { return; }\n" + text[brace:]
        source = cache.function(source, "BodyStreamBuffer::" + name, guard, once)
    def loading(text):
        return once(text, "  loader_ = loader;\n",
                    "  cm_local_loader_client_ = cm_local_accesses_.empty() ? nullptr : client;\n"
                    "  if (!CheckCmLocalServiceAccess()) { return; }\n"
                    "  loader_ = loader;\n")
    source = cache.function(source, "BodyStreamBuffer::StartLoading", loading, once)
    def tee(text):
        text = once(text, "  *branch2 = nullptr;\n", "  *branch2 = nullptr;\n"
                    "  if (!CheckCmLocalServiceAccess()) {\n"
                    "    exception_state.ThrowSecurityError(\n"
                    "        \"Local service access is not allowed\");\n"
                    "    return;\n  }\n")
        text = once(text, "    return;\n  }\n  BytesConsumer* dest1 = nullptr;",
                    "    for (auto& access : cm_local_accesses_) {\n"
                    "      (*branch1)->BindCmLocalServiceAccess(access);\n"
                    "      (*branch2)->BindCmLocalServiceAccess(access);\n"
                    "    }\n    return;\n  }\n  BytesConsumer* dest1 = nullptr;")
        end = "  *branch2 = BodyStreamBuffer::Create(script_state_, dest2, signal_,\n                                      cached_metadata_handler, side_data_blob);\n"
        return once(text, end, end + "  for (auto& access : cm_local_accesses_) {\n"
                    "    (*branch1)->BindCmLocalServiceAccess(access);\n"
                    "    (*branch2)->BindCmLocalServiceAccess(access);\n"
                    "  }\n")
    source = cache.function(source, "BodyStreamBuffer::Tee", tee, once)
    def proxy(text):
        # "Create a proxy" hands the same body to a new buffer.
        text = once(text, "  BytesConsumer* consumer = ReleaseHandle(exception_state);\n",
                    "  if (!CheckCmLocalServiceAccess()) {\n"
                    "    exception_state.ThrowSecurityError(\n"
                    "        \"Local service access is not allowed\");\n"
                    "    return nullptr;\n  }\n"
                    "  BytesConsumer* consumer = ReleaseHandle(exception_state);\n")
        text = once(text, "  if (!made_from_readable_stream_) {\n    return proxy;\n",
                    "  for (auto& access : cm_local_accesses_) {\n"
                    "    proxy->BindCmLocalServiceAccess(access);\n  }\n"
                    "  if (!made_from_readable_stream_) {\n    return proxy;\n")
        return once(text, "  return MakeGarbageCollected<BodyStreamBuffer>(\n"
                    "      script_state_, proxy->Stream(), /*cached_metadata_handler=*/nullptr);\n",
                    "  auto* stream_proxy = MakeGarbageCollected<BodyStreamBuffer>(\n"
                    "      script_state_, proxy->Stream(), /*cached_metadata_handler=*/nullptr);\n"
                    "  for (auto& access : cm_local_accesses_) {\n"
                    "    stream_proxy->BindCmLocalServiceAccess(access);\n  }\n"
                    "  return stream_proxy;\n")
    source = cache.function(source, "BodyStreamBuffer::CreateProxy", proxy, once)
    def pull(text):
        brace = text.index("{\n") + 2
        return text[:brace] + "  if (!CheckCmLocalServiceAccess()) { return ToResolvedUndefinedPromise(GetScriptState()); }\n" + text[brace:]
    source = cache.function(source, "BodyStreamBuffer::Pull", pull, once)
    source = once(source, "        if (array || byob_view) {\n",
                  "        if (!CheckCmLocalServiceAccess()) { return; }\n"
                  "        if (array || byob_view) {\n")
    source = once(source, "  visitor->Trace(signal_);\n", "  visitor->Trace(signal_);\n"
                  "  visitor->Trace(cm_local_accesses_);\n"
                  "  visitor->Trace(cm_local_abort_handles_);\n"
                  "  visitor->Trace(cm_local_loader_client_);\n")
    source = once(source, "void BodyStreamBuffer::EndLoading() {\n",
                  "void BodyStreamBuffer::EndLoading() {\n  cm_local_loader_client_ = nullptr;\n")
    source = once(source, "void BodyStreamBuffer::ContextDestroyed() {\n",
                  "void BodyStreamBuffer::ContextDestroyed() {\n"
                  "  cm_local_loader_client_ = nullptr;\n"
                  "  cm_local_abort_handles_.clear();\n"
                  "  cm_local_accesses_.clear();\n")
    methods = '''void BodyStreamBuffer::BindCmLocalServiceAccess(CmLocalBodyAccess* access) {
  if (!access) { return; }
  for (auto& existing : cm_local_accesses_) {
    if (existing == access) { return; }
  }
  cm_local_accesses_.push_back(access);
  side_data_blob_.reset();
  cached_metadata_handler_ = nullptr;
  if (!access->IsAllowed() || access->Signal()->aborted()) {
    AbortCmLocalService();
    return;
  }
  cm_local_abort_handles_.push_back(access->Signal()->AddAlgorithm(
      BindOnce(&BodyStreamBuffer::AbortCmLocalService, WrapWeakPersistent(this))));
  CheckCmLocalServiceAccess();
}

bool BodyStreamBuffer::CheckCmLocalServiceAccess() {
  if (cm_local_aborted_) { return false; }
  for (auto& access : cm_local_accesses_) {
    if (!access->IsAllowed() || access->Signal()->aborted()) {
      AbortCmLocalService();
      return false;
    }
  }
  return true;
}

void BodyStreamBuffer::AbortCmLocalService() {
  if (cm_local_aborted_) { return; }
  cm_local_aborted_ = true;
  if (GetExecutionContext() && !GetExecutionContext()->IsContextDestroyed() &&
      script_state_->ContextIsValid()) {
    ScriptState::Scope scope(script_state_);
    const auto reason = V8ThrowDOMException::CreateOrEmpty(
        script_state_->GetIsolate(), DOMExceptionCode::kAbortError,
        "Local service access was revoked");
    Persistent<FetchDataLoader::Client> client(cm_local_loader_client_.Get());
    cm_local_loader_client_ = nullptr;
    if (stream_ && stream_->IsReadable()) {
      auto* controller = stream_->GetController();
      if (controller->IsByteStreamController()) {
        ReadableByteStreamController::Error(script_state_,
            To<ReadableByteStreamController>(controller), reason);
      } else {
        ReadableStreamDefaultController::Error(script_state_,
            To<ReadableStreamDefaultController>(controller), reason);
      }
    }
    if (client) { client->Abort(ScriptValue(script_state_->GetIsolate(), reason)); }
  }
  CancelConsumer();
  StopLoading();
}

'''
    return once(source, "void BodyStreamBuffer::Abort() {\n", methods + "void BodyStreamBuffer::Abort() {\n")
