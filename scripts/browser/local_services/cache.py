"""Fence pending cache callbacks through their final script-visible delivery."""


def function(source, name, change, once):
    marker = name + "("
    if source.count(marker) != 1:
        raise ValueError("Ambiguous cache callback function: " + name)
    start = source.index(marker)
    end = source.index("\n}\n", start) + 3
    before = source[start:end]
    return once(source, before, change(before))


def storage(source, once):
    def permission(text):
        anchor = "  auto wrapped_callback = blink::BindOnce(\n"
        return once(text, anchor,
                    "  callback = CmLocalCacheAccess(context).Guard(\n"
                    "      resolver, std::move(callback));\n" + anchor)
    source = function(source, "CacheStorage::IsCacheStorageAllowed", permission, once)
    for name, initial in (
        ("OpenImpl", "GlobalFetch::ScopedFetcher* fetcher"),
        ("HasImpl", "base::TimeTicks start_time"),
        ("DeleteImpl", "base::TimeTicks start_time"),
        ("KeysImpl", "base::TimeTicks start_time"),
        ("MatchImplHelper", "base::TimeTicks start_time"),
    ):
        def update(text, name=name, initial=initial):
            capture = "  const CmLocalCacheAccess cm_access(resolver->GetExecutionContext());\n"
            if name == "MatchImplHelper":
                capture = ("  const KURL cm_request_url = mojo_request ? mojo_request->url : KURL();\n"
                           "  const CmLocalCacheAccess cm_access(\n"
                           "      resolver->GetExecutionContext(),\n"
                           "      mojo_request ? &cm_request_url : nullptr);\n")
            capture += "  if (!cm_access.Check(resolver)) { return; }\n"
            text = once(text, "  MaybeInit();\n", capture + "  MaybeInit();\n")
            text = once(text, "[](" + initial,
                        "[](CmLocalCacheAccess cm_access, " + initial)
            binding = ("          WrapPersistent(scoped_fetcher_.Get())," if name == "OpenImpl"
                       else "          base::TimeTicks::Now(),")
            text = once(text, binding, binding.replace("          ", "          cm_access, ", 1))
            return once(text, "ProcessCompletion(std::move(complete), start_time,",
                        "ProcessCompletion(cm_access.Guard(resolver, std::move(complete)), start_time,")
        source = function(source, "CacheStorage::" + name, update, once)
    def match_response(text):
        anchor = "    auto& match_response = result.value();\n"
        return once(text, anchor, anchor + _response_guard("    ", "CmLocalCacheAccess(resolver->GetExecutionContext())"))
    source = function(source, "void MatchComplete", match_response, once)
    return source


def cache(source, once):
    for name, operation, result in (
        ("MatchImpl", "Match", "mojom::blink::CacheStorageCache::MatchResult result"),
        ("MatchAllImpl", "MatchAll", "mojom::blink::CacheStorageCache::MatchAllResult result"),
        ("KeysImpl", "Keys", "mojom::blink::CacheStorageCache::KeysResult result"),
        ("DeleteImpl", "Batch", "mojom::blink::CacheStorageVerboseErrorPtr error"),
    ):
        def update(text, operation=operation, result=result):
            anchor = "  cache_remote_->" + operation + "(\n"
            capture = ("  const CmLocalCacheAccess cm_access(ExecutionContext::From(script_state),\n"
                       "                                      request ? &cm_request_url : nullptr);\n"
                       "  if (!cm_access.Check(resolver)) { return promise; }\n")
            text = once(text, anchor, capture + anchor)
            text = once(text, "[](base::TimeTicks start_time,",
                        "[](CmLocalCacheAccess cm_access, base::TimeTicks start_time,")
            text = once(text, result + ") {\n", result + ") {\n"
                        "            if (!cm_access.Check(resolver)) { return; }\n")
            if operation == "Match":
                anchor = "              auto& match_response = result.value();\n"
                text = once(text, anchor, anchor + _response_guard("              ", "cm_access"))
            if operation == "MatchAll":
                text = once(text, "              for (auto& response : result.value()) {\n",
                            "              for (auto& response : result.value()) {\n"
                            "                if (!cm_access.CheckCacheEntry(resolver, response->cm_cache_request_url)) { return; }\n"
                            "                if (!cm_access.CheckURLs(resolver, response->url_list)) { return; }\n")
            if operation == "Keys":
                text = once(text, "              for (auto& request : result.value()) {\n",
                            "              for (auto& request : result.value()) {\n"
                            "                const KURL cm_entry_url = request->url;\n"
                            "                if (!CmLocalCacheAccess(resolver->GetExecutionContext(), &cm_entry_url).Check(resolver)) { return; }\n")
            return once(text, "          base::TimeTicks::Now(), WrapPersistent(options), trace_id,",
                        "          cm_access, base::TimeTicks::Now(), WrapPersistent(options), trace_id,")
        source = function(source, "Cache::" + name, update, once)
    start = source.index("class Cache::BarrierCallbackForPutResponse final")
    end = source.index("\n// Used to get a Response's blob data.", start) if "\n// Used to get a Response's blob data." in source[start:] else source.index("\nclass Cache::ResponseBodyLoader", start)
    before = source[start:end]
    after = once(before, "        cache_(cache),", "        cm_access_(ExecutionContext::From(script_state)),\n        cache_(cache),")
    after = once(after, "    DCHECK(!response_list_[index]);", "    if (!cm_access_.Check(resolver_.Get())) { Stop(); return; }\n\n    DCHECK(!response_list_[index]);")
    after = once(after, "    if (abort_controller_) {\n", "    if (abort_controller_ && resolver_->GetScriptState()->ContextIsValid()) {\n")
    after = once(after, "  Member<ScriptPromiseResolver<IDLUndefined>> resolver_;", "  Member<ScriptPromiseResolver<IDLUndefined>> resolver_;\n  const CmLocalCacheAccess cm_access_;")
    source = once(source, before, after)
    start = source.index("class Cache::BarrierCallbackForPutComplete final")
    end = source.index("\n// Used to handle the GlobalFetch::ScopedFetcher", start)
    before = source[start:end]
    after = once(before, "        trace_id_(trace_id) {", "        trace_id_(trace_id),\n        cm_access_(resolver->GetExecutionContext()) {")
    after = once(after, "[](const String& method_name,", "[](CmLocalCacheAccess cm_access, const String& method_name,")
    after = once(after, "mojom::blink::CacheStorageVerboseErrorPtr error) {\n", "mojom::blink::CacheStorageVerboseErrorPtr error) {\n              if (!cm_access.Check(resolver)) { return; }\n")
    after = once(after, "            method_name_, base::TimeTicks::Now(),", "            cm_access_, method_name_, base::TimeTicks::Now(),")
    after = once(after, "    return true;\n  }", "    if (!cm_access_.Check(resolver_.Get())) { completed_ = true; return false; }\n    return true;\n  }")
    after = once(after, "  const int64_t trace_id_;", "  const int64_t trace_id_;\n  const CmLocalCacheAccess cm_access_;")
    return once(source, before, after)


def _response_guard(indent, access):
    return (indent + "const auto& cm_response = match_response->is_eager_response()\n"
            + indent + "    ? match_response->get_eager_response()->response\n"
            + indent + "    : match_response->get_response();\n"
            + indent + "if (!" + access + ".CheckCacheEntry(resolver, cm_response->cm_cache_request_url)) { return; }\n"
            + indent + "if (!" + access + ".CheckURLs(resolver, cm_response->url_list)) { return; }\n")
