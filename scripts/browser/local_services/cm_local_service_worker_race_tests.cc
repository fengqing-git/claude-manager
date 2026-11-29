// Appended inside namespace blink in service_worker_global_scope_test.cc.

class CmLocalServiceWorkerRaceTest final : public ServiceWorkerGlobalScopeTest {
 public:
  void TestBody() override {}

  class Callback final
      : public mojom::blink::ServiceWorkerFetchResponseCallback {
   public:
    int status = -1;
    bool error = false;
    void OnResponse(mojom::blink::FetchAPIResponsePtr response,
                    mojom::blink::ServiceWorkerFetchEventTimingPtr,
                    mojom::blink::ServiceWorkerFetchHandlerErrorsPtr) override {
      status = response->status_code;
      EXPECT_FALSE(response->status_text.IsNull());
      EXPECT_EQ(response->status_text, status == 0 ? "" : "OK");
      error =
          response->response_type == network::mojom::FetchResponseType::kError;
    }
    void OnResponseStream(
        mojom::blink::FetchAPIResponsePtr,
        mojom::blink::ServiceWorkerStreamHandlePtr,
        mojom::blink::ServiceWorkerFetchEventTimingPtr,
        mojom::blink::ServiceWorkerFetchHandlerErrorsPtr) override {
      status = 998;
    }
    void OnFallback(std::optional<network::DataElementChunkedDataPipe>,
                    mojom::blink::ServiceWorkerFetchEventTimingPtr,
                    mojom::blink::ServiceWorkerFetchHandlerErrorsPtr) override {
      status = 999;
    }
  };

  static void Responses(WorkerThread* thread, base::RunLoop* done) {
    namespace local = net::cm_local_services;
    auto* scope = To<ServiceWorkerGlobalScope>(thread->GlobalScope());
    const KURL url("http://localhost:3000/own-response");
    EXPECT_TRUE(local::CurrentPolicy().Apply({1, {3000}, {}}));
    for (int id = 1; id <= 4; ++id) {
      scope->CmLocalTrackFetchEvent(id, url);
    }
    EXPECT_TRUE(local::CurrentPolicy().Apply({2, {}, {}}));
    EXPECT_TRUE(local::CurrentPolicy().Apply({3, {3000}, {}}));
    scope->CmLocalTrackFetchEvent(5, url);
    for (int id = 1; id <= 5; ++id) {
      Callback result;
      mojo::Receiver<mojom::blink::ServiceWorkerFetchResponseCallback> receiver(
          &result);
      HeapMojoRemote<mojom::blink::ServiceWorkerFetchResponseCallback> remote(
          scope);
      remote.Bind(receiver.BindNewPipeAndPassRemote(),
                  scope->GetThread()->GetTaskRunner(TaskType::kNetworking));
      scope->fetch_response_callbacks_.Set(id,
                                           WrapDisallowNew(std::move(remote)));
      auto request = mojom::blink::FetchAPIRequest::New();
      request->url = url;
      if (id != 4) {
        scope->NoteNewFetchEvent(*request);
      }
      auto response = mojom::blink::FetchAPIResponse::New();
      response->status_text = "OK";
      response->status_code = 200;
      response->response_type = network::mojom::FetchResponseType::kDefault;
      const auto now = base::TimeTicks::Now();
      if (id == 2) {
        scope->RespondToFetchEventWithResponseStream(
            id, url, false, std::move(response), nullptr, now, now, nullptr);
      } else if (id == 3) {
        scope->RespondToFetchEventWithNoResponse(
            id, nullptr, url, false, std::nullopt, now, now, nullptr);
      } else if (id == 4) {
        auto params = mojom::blink::DispatchFetchEventParams::New();
        params->request = std::move(request);
        scope->StartFetchEvent(std::move(params), nullptr, now, id);
      } else {
        scope->RespondToFetchEvent(id, url, false, std::move(response), now,
                                   now, nullptr);
      }
      receiver.FlushForTesting();
      EXPECT_EQ(result.status, id == 5 ? 200 : 0);
      EXPECT_EQ(result.error, id != 5);
      scope->DidHandleFetchEvent(id,
                                 mojom::ServiceWorkerEventStatus::COMPLETED);
      EXPECT_EQ(scope->CmLocalFetchEventRevision(id), 2147483648u);
    }
    done->Quit();
  }

  void Exercise() {
    security_origin_ = SecurityOrigin::Create(KURL("http://localhost:3000/"));
    const KURL script_url("http://localhost:3000/own-sw.js");
    worker_thread_->Start(GlobalScopeCreationParams::CreateForWorkerForTesting(
                              security_origin_.get(), script_url),
                          WorkerBackingThreadStartupData::CreateDefault(),
                          std::make_unique<WorkerDevToolsParams>());
    worker_thread_->EvaluateClassicScript(script_url, "// owned test worker",
                                          nullptr,
                                          v8_inspector::V8StackTraceId());
    base::RunLoop done;
    PostCrossThreadTask(
        *worker_thread_->GetWorkerBackingThread()
             .BackingThread()
             .GetTaskRunner(),
        FROM_HERE,
        CrossThreadBindOnce(&CmLocalServiceWorkerRaceTest::Responses,
                            CrossThreadUnretained(worker_thread_.get()),
                            CrossThreadUnretained(&done)));
    done.Run();
  }
};

TEST(CmLocalServiceWorkerDeathTest, LateResponsesCannotReviveAfterReenable) {
  ASSERT_EXIT(
      {
        CmLocalServiceWorkerRaceTest fixture;
        fixture.SetUp();
        fixture.Exercise();
        fixture.TearDown();
        std::exit(testing::Test::HasFailure() ? 1 : 0);
      },
      testing::ExitedWithCode(0), "");
}
