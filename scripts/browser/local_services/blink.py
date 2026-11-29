"""Gate Blink memory cache, persistent cache and service-worker synthetic replies."""

from local_services import cache, sw

PATHS = (
    "third_party/blink/renderer/core/loader/base_fetch_context.cc",
    "third_party/blink/renderer/modules/cache_storage/cache_storage.cc",
    "third_party/blink/renderer/modules/cache_storage/cache.cc",
    "third_party/blink/renderer/modules/service_worker/service_worker_global_scope.cc",
)
FETCH_HEADER = "third_party/blink/renderer/core/loader/cm_local_service_fetch.h"


def function_guard(source, function, guard, once, after_line=None):
    if source.count(function + "(") != 1:
        raise ValueError("Ambiguous local-service function: " + function)
    start = source.index(function + "(")
    body = source.index("{\n", start) + 2
    if body - start > 2400:
        raise ValueError("Unexpected local-service function signature")
    if after_line:
        body = source.index(after_line, body) + len(after_line)
    return once(source, source[start:body], source[start:body] + guard)


def apply(path, source, once):
    include = '#include "' + path[:-3] + '.h"\n'
    source = once(source, include, include + '#include "' + FETCH_HEADER + '"\n')
    if path.endswith("/base_fetch_context.cc"):
        guard = '''  auto cm_top_frame = GetTopFrameOrigin();
  auto* cm_execution = GetExecutionContext();
  if (!CmLocalRequestAllowed(
          url, cm_execution ? cm_execution->GetSecurityOrigin() : nullptr,
          cm_top_frame.get(), cm_execution &&
              (cm_execution->IsSharedWorkerGlobalScope() ||
               cm_execution->IsServiceWorkerGlobalScope()),
          redirect_info ? &redirect_info->original_url : nullptr)) {
    if (reporting_disposition == ReportingDisposition::kReport) {
      DispatchDidBlockRequest(resource_request, options,
                              ResourceRequestBlockedReason::kOther, type);
    }
    return ResourceRequestBlockedReason::kOther;
  }
'''
        return function_guard(source, "BaseFetchContext::CanRequest", guard, once)
    if path.endswith("/cache_storage.cc"):
        guard = '''  if (!CmLocalStateAllowed(context)) {
    resolver->RejectWithSecurityError("Local service access is not allowed",
                                      "Local service access is not allowed");
    return;
  }
'''
        source = function_guard(source, "CacheStorage::IsCacheStorageAllowed", guard, once)
        guard = '''  if (!CmLocalStateAllowed(resolver->GetExecutionContext())) {
    resolver->RejectWithSecurityError("Local service access is not allowed",
                                      "Local service access is not allowed");
    return;
  }
'''
        source = function_guard(source, "CacheStorage::OnCacheStorageAllowed", guard, once)
        source = function_guard(source, "CacheStorage::MatchImpl", _cache_guard(), once)
        return cache.storage(source, once)
    if path.endswith("/cache.cc"):
        for function in ("Cache::MatchImpl", "Cache::MatchAllImpl", "Cache::KeysImpl", "Cache::DeleteImpl"):
            source = function_guard(source, function, _cache_guard(), once)
        source = function_guard(source, "Cache::AddAllImpl", '''  if (!CmLocalStateAllowed(ExecutionContext::From(script_state))) {
    exception_state.ThrowSecurityError("Local service access is not allowed");
    return EmptyPromise();
  }
  for (const auto& request : request_list) {
    const KURL url(request->url());
    if (!CmLocalCacheRequestAllowed(ExecutionContext::From(script_state), &url)) {
      exception_state.ThrowSecurityError("Local service access is not allowed");
      return EmptyPromise();
    }
  }
''', once)
        source = function_guard(source, "Cache::PutImpl", '''  auto* cm_execution = resolver->GetExecutionContext();
  if (!CmLocalStateAllowed(cm_execution)) {
    resolver->RejectWithSecurityError("Local service access is not allowed",
                                      "Local service access is not allowed");
    return;
  }
  for (const auto& request : requests) {
    const KURL url(request->url());
    if (!CmLocalCacheRequestAllowed(cm_execution, &url)) {
      resolver->RejectWithSecurityError("Local service access is not allowed",
                                        "Local service access is not allowed");
      return;
    }
  }
''', once)
        return cache.cache(source, once)
    if path.endswith("/service_worker_global_scope.cc"):
        return sw.apply(path, source, once)
    raise ValueError("Unknown Blink local-service source: " + path)


def _cache_guard():
    return '''  KURL cm_request_url = request ? KURL(request->url()) : KURL();
  if (!CmLocalCacheRequestAllowed(ExecutionContext::From(script_state),
                                   request ? &cm_request_url : nullptr)) {
    exception_state.ThrowSecurityError("Local service access is not allowed");
    return EmptyPromise();
  }
'''
