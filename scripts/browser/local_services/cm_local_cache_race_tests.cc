// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

class CmDeferredCache final : public NotImplementedErrorCache {
 public:
  explicit CmDeferredCache(const KURL& key, bool include_key = true)
      : key_(key), include_key_(include_key) {}
  void Match(mojom::blink::FetchAPIRequestPtr,
             mojom::blink::CacheQueryOptionsPtr,
             bool, bool, int64_t, MatchCallback callback) override {
    match_ = std::move(callback);
  }
  void MatchAll(mojom::blink::FetchAPIRequestPtr,
                mojom::blink::CacheQueryOptionsPtr,
                int64_t, MatchAllCallback callback) override {
    all_ = std::move(callback);
  }
  void Keys(mojom::blink::FetchAPIRequestPtr,
            mojom::blink::CacheQueryOptionsPtr,
            int64_t, KeysCallback callback) override {
    keys_ = std::move(callback);
  }
  bool pending() const { return match_ && all_ && keys_; }
  bool all_pending() const { return !all_.is_null(); }
  static mojom::blink::FetchAPIResponsePtr ResponseValue(
      const std::optional<KURL>& key = std::nullopt) {
    auto response = mojom::blink::FetchAPIResponse::New();
    response->response_type = network::mojom::FetchResponseType::kDefault;
    response->status_code = 200;
    response->status_text = "OK";
    response->cm_cache_request_url = key;
    return response;
  }
  void Release() {
    std::move(match_).Run(base::ok(
        mojom::blink::MatchResponse::NewResponse(ResponseValue(key_))));
    ReleaseAll();
    Vector<mojom::blink::FetchAPIRequestPtr> requests;
    auto request = mojom::blink::FetchAPIRequest::New();
    request->url = key_;
    request->method = "GET";
    requests.push_back(std::move(request));
    std::move(keys_).Run(base::ok(std::move(requests)));
  }
  void ReleaseAll() {
    Vector<mojom::blink::FetchAPIResponsePtr> responses;
    responses.push_back(ResponseValue(include_key_ ? std::make_optional(key_) : std::nullopt));
    std::move(all_).Run(base::ok(std::move(responses)));
  }
 private:
  const KURL key_;
  const bool include_key_;
  MatchCallback match_;
  MatchAllCallback all_;
  KeysCallback keys_;
};

class CmDeferredStorage final : public mojom::blink::CacheStorage {
 public:
  void Open(const String&, int64_t, OpenCallback callback) override {
    open_ = std::move(callback);
  }
  void Has(const String&, int64_t, HasCallback callback) override {
    has_ = std::move(callback);
  }
  void Delete(const String&, int64_t, DeleteCallback callback) override {
    delete_ = std::move(callback);
  }
  void Keys(int64_t, KeysCallback callback) override {
    keys_ = std::move(callback);
  }
  void Match(mojom::blink::FetchAPIRequestPtr,
             mojom::blink::MultiCacheQueryOptionsPtr,
             bool, bool, int64_t, MatchCallback callback) override {
    match_ = std::move(callback);
  }
  bool pending() const { return open_ && has_ && delete_ && keys_ && match_; }
  void Release() {
    std::move(open_).Run(base::unexpected(mojom::CacheStorageError::kErrorStorage));
    std::move(has_).Run(mojom::CacheStorageError::kSuccess);
    std::move(delete_).Run(mojom::CacheStorageError::kSuccess);
    std::move(keys_).Run(Vector<String>{"owned-cache"});
    std::move(match_).Run(base::ok(mojom::blink::MatchResponse::NewResponse(
        CmDeferredCache::ResponseValue())));
  }
 private:
  OpenCallback open_;
  HasCallback has_;
  DeleteCallback delete_;
  KeysCallback keys_;
  MatchCallback match_;
};

class CmLocalCacheRaceTest : public CacheStorageTest {
 public:
  void SetUp() override {
    CacheStorageTest::SetUp();
    Configure(true);
    NavigateTo(KURL("http://host.cm.localhost:3000/"));
  }
  void TearDown() override {
    net::cm_local_services::CurrentPolicy().Revoke();
    CacheStorageTest::TearDown();
  }
  void Configure(bool enabled) {
    auto& policy = net::cm_local_services::CurrentPolicy();
    const uint32_t revision = policy.Read().revision + 1;
    ASSERT_TRUE(policy.Apply(
        {revision, {}, enabled ? std::vector<uint16_t>{3000}
                               : std::vector<uint16_t>{}}));
  }
  void CheckDeferredCache(bool reenable, bool external) {
    if (external) {
      NavigateTo(KURL("https://external.invalid/"));
    }
    ScriptState::Scope scope(GetScriptState());
    NonThrowableExceptionState exception_state;
    auto* fetcher = MakeGarbageCollected<ScopedFetcherForTests>(*GetExecutionContext());
    const String url = external ? "https://external.invalid/held"
                                : "http://host.cm.localhost:3000/held";
    auto remote = std::make_unique<CmDeferredCache>(KURL(url));
    auto* backend = remote.get();
    Cache* cache = CreateCache(fetcher, std::move(remote));
    auto match = cache->match(GetScriptState(), StringToRequestInfo(url),
                              CacheQueryOptions::Create(), exception_state);
    auto all = cache->matchAll(GetScriptState(), exception_state);
    auto keys = cache->keys(GetScriptState(), exception_state);
    test::RunPendingTasks();
    ASSERT_TRUE(backend->pending());
    Configure(false);
    if (reenable) {
      Configure(true);
    }
    backend->Release();
    if (external) {
      GetResolveValue(match);
      GetResolveValue(all);
      GetResolveValue(keys);
    } else {
      EXPECT_EQ(0u, GetRejectString(match).find("SecurityError:"));
      EXPECT_EQ(0u, GetRejectString(all).find("SecurityError:"));
      EXPECT_EQ(0u, GetRejectString(keys).find("SecurityError:"));
    }
  }
  void CheckStoredKey(const KURL& key, bool include_key, bool denied) {
    ScriptState::Scope scope(GetScriptState());
    NonThrowableExceptionState exception_state;
    auto* fetcher = MakeGarbageCollected<ScopedFetcherForTests>(*GetExecutionContext());
    auto remote = std::make_unique<CmDeferredCache>(key, include_key);
    auto* backend = remote.get();
    Cache* cache = CreateCache(fetcher, std::move(remote));
    auto all = cache->matchAll(GetScriptState(), exception_state);
    test::RunPendingTasks();
    ASSERT_TRUE(backend->all_pending());
    backend->ReleaseAll();
    if (denied) {
      EXPECT_EQ(0u, GetRejectString(all).find("SecurityError:"));
    } else {
      GetResolveValue(all);
    }
  }
};

TEST_F(CmLocalCacheRaceTest, PendingCacheReadsAreRejectedAfterRevocation) {
  CheckDeferredCache(false, false);
}

TEST_F(CmLocalCacheRaceTest, ReenableCannotRevivePendingCacheReads) {
  CheckDeferredCache(true, false);
}

TEST_F(CmLocalCacheRaceTest, ExternalPendingCacheReadsSurviveLocalPolicyChange) {
  CheckDeferredCache(false, true);
}

TEST_F(CmLocalCacheRaceTest, GrantedSyntheticMatchAllUsesTheRealCacheKey) {
  CheckStoredKey(KURL("http://host.cm.localhost:3000/held"), true, false);
}

TEST_F(CmLocalCacheRaceTest, RevokedOtherPortCannotBeReadThroughSyntheticMatchAll) {
  auto& policy = net::cm_local_services::CurrentPolicy();
  ASSERT_TRUE(policy.Apply({policy.Read().revision + 1, {}, {3000, 4000}}));
  Configure(true);
  CheckStoredKey(KURL("http://host.cm.localhost:4000/held"), true, true);
}

TEST_F(CmLocalCacheRaceTest, LocalMatchAllWithoutATrustedKeyFailsClosed) {
  CheckStoredKey(KURL("http://host.cm.localhost:3000/held"), false, true);
}

TEST_F(CmLocalCacheRaceTest, PendingStorageRepliesAreRejectedAfterReenable) {
  ScriptState::Scope scope(GetScriptState());
  NonThrowableExceptionState exception_state;
  auto* fetcher = MakeGarbageCollected<ScopedFetcherForTests>(*GetExecutionContext());
  CmDeferredStorage backend;
  mojo::Remote<mojom::blink::CacheStorage> remote;
  mojo::Receiver<mojom::blink::CacheStorage> receiver(
      &backend, remote.BindNewPipeAndPassReceiver());
  auto* storage = MakeGarbageCollected<CacheStorage>(
      GetExecutionContext(), fetcher, remote.Unbind());
  auto open = storage->open(GetScriptState(), "owned-cache", exception_state);
  auto has = storage->has(GetScriptState(), "owned-cache", exception_state);
  auto remove = storage->Delete(GetScriptState(), "owned-cache", exception_state);
  auto keys = storage->keys(GetScriptState(), exception_state);
  auto match = storage->match(
      GetScriptState(), StringToRequestInfo("http://host.cm.localhost:3000/held"),
      MultiCacheQueryOptions::Create(), exception_state);
  test::RunPendingTasks();
  ASSERT_TRUE(backend.pending());
  Configure(false);
  Configure(true);
  backend.Release();
  EXPECT_EQ(0u, GetRejectString(open).find("SecurityError:"));
  EXPECT_EQ(0u, GetRejectString(has).find("SecurityError:"));
  EXPECT_EQ(0u, GetRejectString(remove).find("SecurityError:"));
  EXPECT_EQ(0u, GetRejectString(keys).find("SecurityError:"));
  EXPECT_EQ(0u, GetRejectString(match).find("SecurityError:"));
}
