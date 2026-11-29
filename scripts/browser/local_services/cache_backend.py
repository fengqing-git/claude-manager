"""Stamp each cache response with its browser-owned request key."""

from local_services import cache

PATHS = (
    "third_party/blink/public/mojom/fetch/fetch_api_response.mojom",
    "content/browser/cache_storage/cache_storage_cache.cc",
    "content/common/background_fetch/background_fetch_types.cc",
    "content/browser/cache_storage/cache_storage_manager_unittest.cc",
    "content/browser/cache_storage/cache_storage_cache_unittest.cc",
)


def apply(path, source, once):
    if path.endswith("/fetch_api_response.mojom"):
        return once(source, "  bool timing_allow_passed = true;\n", '''  bool timing_allow_passed = true;

  // Browser-owned cache key; never copied from a renderer-supplied response or
  // persisted. CacheStorage fills it from the actual entry on every read.
  url.mojom.Url? cm_cache_request_url;
''')
    if path.endswith("/background_fetch_types.cc"):
        return once(source, "response->request_include_credentials, response->timing_allow_passed);",
                    "response->request_include_credentials, response->timing_allow_passed,\n"
                    "      /*cm_cache_request_url=*/std::nullopt);")
    if path.endswith("_unittest.cc"):
        source = once(source, "        /*timing_allow_passed=*/true);",
                      "        /*timing_allow_passed=*/true,\n"
                      "        /*cm_cache_request_url=*/std::nullopt);")
        if path.endswith("/cache_storage_cache_unittest.cc"):
            marker = "INSTANTIATE_TEST_SUITE_P(CacheStorageCacheTest,\n"
            test = '''TEST_F(CacheStorageCacheTest, CmCacheKeyAlwaysComesFromTheStoredRequest) {
  auto first = CreateNoBodyResponse();
  first->url_list.clear();
  first->cm_cache_request_url = GURL("http://forged.invalid/not-the-key");
  ASSERT_TRUE(Put(no_body_request_, std::move(first)));
  auto second = CreateNoBodyResponse();
  second->url_list.clear();
  second->cm_cache_request_url = no_body_request_->url;
  ASSERT_TRUE(Put(body_request_, std::move(second)));
  std::vector<blink::mojom::FetchAPIResponsePtr> responses;
  ASSERT_TRUE(MatchAll(&responses));
  ASSERT_EQ(2u, responses.size());
  ASSERT_TRUE(responses[0]->cm_cache_request_url);
  ASSERT_TRUE(responses[1]->cm_cache_request_url);
  EXPECT_EQ(no_body_request_->url, *responses[0]->cm_cache_request_url);
  EXPECT_EQ(body_request_->url, *responses[1]->cm_cache_request_url);
  EXPECT_TRUE(responses[0]->url_list.empty());
  EXPECT_TRUE(responses[1]->url_list.empty());
  EXPECT_FALSE(BackgroundFetchSettledFetch::CloneResponse(responses[0])->cm_cache_request_url);
}

'''
            source = once(source, marker, test + marker)
        return source
    if not path.endswith("/cache_storage_cache.cc"):
        raise ValueError("Unknown browser cache provenance source: " + path)
    source = once(source, "      request_include_credentials, timing_allow_passed);",
                  "      request_include_credentials, timing_allow_passed,\n"
                  "      /*cm_cache_request_url=*/std::nullopt);")
    source = once(source, "  size += response.status_text.size();",
                  "  if (response.cm_cache_request_url) {\n"
                  "    size += response.cm_cache_request_url->spec().size();\n"
                  "  }\n  size += response.status_text.size();")
    source = once(source, "  auto put_context = cache_entry_handler_->CreatePutContext(\n",
                  "  response->cm_cache_request_url.reset();\n"
                  "  auto put_context = cache_entry_handler_->CreatePutContext(\n")
    def populate(text):
        anchor = "  if (query_cache_context->request &&\n"
        return once(text, anchor,
                    "  match->response->cm_cache_request_url = match->request->url;\n\n" + anchor)
    source = cache.function(source, "CacheStorageCache::QueryCacheDidReadMetadata", populate, once)
    anchor = "  for (auto& result : *query_cache_results) {\n    out_responses.push_back(std::move(result.response));"
    return once(source, anchor, "  for (auto& result : *query_cache_results) {\n"
                "    CHECK(result.request);\n    CHECK(result.response);\n"
                "    result.response->cm_cache_request_url = result.request->url;\n"
                "    out_responses.push_back(std::move(result.response));")
