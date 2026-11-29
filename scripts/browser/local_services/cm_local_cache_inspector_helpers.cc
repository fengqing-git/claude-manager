// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

class CmInspectorCacheAccess {
 public:
  explicit CmInspectorCacheAccess(ExecutionContext* context)
      : context_(context), access_(context) {}
  bool IsAllowed() const { return access_.IsAllowed(context_.Get()); }
  bool AllowsURL(const KURL& url) const {
    return access_.AllowsURL(context_.Get(), url);
  }
  bool AllowsResponse(const mojom::blink::FetchAPIResponse& response) const {
    if (!access_.AllowsCacheEntry(context_.Get(), response.cm_cache_request_url)) {
      return false;
    }
    for (const KURL& url : response.url_list) {
      if (!AllowsURL(url)) { return false; }
    }
    return IsAllowed();
  }
  CmLocalBodyAccess* BodyAccess(const KURL& key) const {
    return CmLocalBodyAccess::Create(context_.Get(), key, access_.revision());
  }
 private:
  WeakPersistent<ExecutionContext> context_;
  CmLocalCacheAccess access_;
};

ExecutionContext* CmCacheContextForId(InspectedFrames* frames, const String& id) {
  String storage_key;
  String cache_name;
  std::optional<String> bucket;
  if (!ParseCacheId(id, &storage_key, &bucket, &cache_name).IsSuccess()) {
    return nullptr;
  }
  auto* frame = frames->FrameWithStorageKey(storage_key);
  return frame ? frame->DomWindow() : nullptr;
}
