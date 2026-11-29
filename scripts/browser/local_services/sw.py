"""Fence worker events at enqueue time and retain that epoch on response bodies."""

from pathlib import Path

HERE = Path(__file__).resolve().parent
PATHS = (
    "third_party/blink/renderer/modules/service_worker/service_worker_global_scope.h",
    "third_party/blink/renderer/modules/service_worker/fetch_respond_with_observer.cc",
    "third_party/blink/renderer/modules/service_worker/service_worker_global_scope_test.cc",
)


def function(source, name, change, once):
    start = source.index("void " + name + "(")
    brace = source.index("{\n", start)
    end = source.index("\n}", brace) + 2
    before = source[start:end]
    return once(source, before, change(before))


def guard(source, name, check, once):
    def insert(text):
        return once(text, "  DCHECK(IsContextThread());\n",
                    "  DCHECK(IsContextThread());\n" + check)
    return function(source, name, insert, once)


def apply(path, source, once):
    if path.endswith("/service_worker_global_scope_test.cc"):
        anchor = '#include "base/memory/ptr_util.h"'
        source = once(source, anchor, anchor + '\n#include <cstdlib>\n'
                      '#include "net/base/cm_local_service_policy.h"\n'
                      '#include "mojo/public/cpp/bindings/receiver.h"\n'
                      '#include "third_party/blink/public/mojom/service_worker/service_worker_fetch_response_callback.mojom-blink.h"\n'
                      '#include "third_party/blink/public/mojom/fetch/fetch_api_response.mojom-blink.h"\n'
                      '#include "third_party/blink/public/mojom/service_worker/service_worker_stream_handle.mojom-blink.h"\n'
                      '#include "third_party/blink/public/mojom/fetch/fetch_api_request.mojom-blink.h"\n'
                      '#include "third_party/blink/public/mojom/service_worker/dispatch_fetch_event_params.mojom-blink.h"')
        return once(source, "}  // namespace blink\n",
                    (HERE / "cm_local_service_worker_race_tests.cc").read_text() +
                    "\n}  // namespace blink\n")
    if path.endswith("/service_worker_global_scope.h"):
        return once(source, " private:\n  void importScripts(\n", " private:\n"
                    "  friend class FetchRespondWithObserver;\n"
                    "  friend class CmLocalServiceWorkerRaceTest;\n"
                    "  void CmLocalTrackFetchEvent(int event_id, const KURL& url);\n"
                    "  uint32_t CmLocalFetchEventRevision(int event_id) const;\n"
                    "  bool CmLocalFetchEventAllowed(int event_id, const KURL& url);\n"
                    "  HashMap<int, uint32_t> cm_local_fetch_event_revisions_;\n"
                    "  void importScripts(\n")
    if path.endswith("/fetch_respond_with_observer.cc"):
        anchor = '#include "third_party/blink/renderer/modules/service_worker/fetch_respond_with_observer.h"'
        source = once(source, anchor, anchor + '\n#include "third_party/blink/renderer/core/loader/cm_local_service_body_access.h"')
        return once(source, "  if (buffer) {\n", "  if (buffer) {\n"
                    "    buffer->BindCmLocalServiceAccess(CmLocalBodyAccess::Create(\n"
                    "        GetExecutionContext(), request_url_,\n"
                    "        service_worker_global_scope->CmLocalFetchEventRevision(event_id_)));\n")
    if not path.endswith("/service_worker_global_scope.cc"):
        raise ValueError("Unknown local-service worker source: " + path)
    helpers = '''void ServiceWorkerGlobalScope::CmLocalTrackFetchEvent(
    int event_id, const KURL& url) {
  namespace local = net::cm_local_services;
  cm_local_fetch_event_revisions_.Set(
      event_id, local::CurrentPolicy().CaptureOperationRevision(
          local::FromOrigin(GetSecurityOrigin()->ToUrlOrigin()),
          local::FromUrl(GURL(url))));
}

uint32_t ServiceWorkerGlobalScope::CmLocalFetchEventRevision(int event_id) const {
  if (!net::cm_local_services::CurrentPolicy().Required()) {
    return 0;
  }
  auto found = cm_local_fetch_event_revisions_.find(event_id);
  return found == cm_local_fetch_event_revisions_.end() ? 2147483648u
                                                       : found->value;
}

bool ServiceWorkerGlobalScope::CmLocalFetchEventAllowed(
    int event_id, const KURL& url) {
  if (!net::cm_local_services::CurrentPolicy().Required()) {
    return true;
  }
  return CmLocalCacheRequestAllowed(this, &url) &&
      net::cm_local_services::CurrentPolicy().CanCompleteOperation(
          CmLocalFetchEventRevision(event_id));
}

'''
    source = once(source, "void ServiceWorkerGlobalScope::StartFetchEvent(\n",
                  helpers + "void ServiceWorkerGlobalScope::StartFetchEvent(\n")
    for name in ("DispatchFetchEventForSubresource", "DispatchFetchEventForMainResource"):
        def track(text):
            anchor = "  const int event_id = event_queue_->NextEventId();\n"
            return once(text, anchor, anchor + "  CmLocalTrackFetchEvent(event_id, params->request->url);\n")
        source = function(source, "ServiceWorkerGlobalScope::" + name, track, once)
    error = '''    auto denied = mojom::blink::FetchAPIResponse::New();
    denied->status_text = "";
    denied->response_type = network::mojom::FetchResponseType::kError;
    denied->status_code = 0;
'''
    source = guard(source, "ServiceWorkerGlobalScope::StartFetchEvent", '''  if (!CmLocalFetchEventAllowed(event_id, params->request->url)) {
''' + error + '''    NoteNewFetchEvent(*params->request);
    const bool range_request = params->request->headers.Contains(http_names::kRange);
    RespondToFetchEvent(event_id, params->request->url, range_request,
                        std::move(denied), base::TimeTicks::Now(),
                        base::TimeTicks::Now(), nullptr);
    DidHandleFetchEvent(event_id, mojom::ServiceWorkerEventStatus::REJECTED);
    return;
  }
''', once)
    source = guard(source, "ServiceWorkerGlobalScope::RespondToFetchEvent", '''  if (!CmLocalFetchEventAllowed(fetch_event_id, request_url)) {
    response = mojom::blink::FetchAPIResponse::New();
    response->status_text = "";
    response->response_type = network::mojom::FetchResponseType::kError;
    response->status_code = 0;
  }
''', once)
    for name in ("RespondToFetchEventWithResponseStream", "RespondToFetchEventWithNoResponse"):
        source = guard(source, "ServiceWorkerGlobalScope::" + name, '''  if (!CmLocalFetchEventAllowed(fetch_event_id, request_url)) {
''' + error + '''    RespondToFetchEvent(fetch_event_id, request_url, range_request,
                        std::move(denied), event_dispatch_time,
                        respond_with_settled_time, std::move(errors));
    return;
  }
''', once)
    source = guard(source, "ServiceWorkerGlobalScope::DidHandleFetchEvent",
                   "  cm_local_fetch_event_revisions_.erase(event_id);\n", once)
    def abort(text):
        brace = text.index("{\n") + 2
        return text[:brace] + "  cm_local_fetch_event_revisions_.erase(event_id);\n" + text[brace:]
    return function(source, "ServiceWorkerGlobalScope::AbortCallbackForFetchEvent", abort, once)
