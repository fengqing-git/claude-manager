// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "chrome/browser/cm_browser_local_services.h"

#include <utility>
#include <vector>

#include "base/functional/bind.h"
#include "base/memory/ref_counted.h"
#include "base/timer/timer.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/common/renderer_configuration.mojom.h"
#include "content/public/browser/browser_thread.h"
#include "content/public/browser/network_service_instance.h"
#include "content/public/browser/render_process_host.h"
#include "ipc/ipc_channel_proxy.h"
#include "mojo/public/cpp/bindings/associated_remote.h"
#include "net/base/cm_local_service_operation.h"
#include "services/network/public/mojom/network_service.mojom.h"

namespace cm_browser {
namespace {

class Application : public base::RefCounted<Application> {
 public:
  explicit Application(base::OnceCallback<void(bool)> done)
      : done_(std::move(done)) {}

  void Start(Profile* profile, net::cm_local_services::Snapshot snapshot) {
    DCHECK_CURRENTLY_ON(content::BrowserThread::UI);
    CHECK(profile);
    if (!net::cm_local_services::CurrentPolicy().Apply(snapshot)) {
      Finish(false);
      return;
    }
    for (auto it = content::RenderProcessHost::AllHostsIterator();
         !it.IsAtEnd(); it.Advance()) {
      auto* process = it.GetCurrentValue();
      auto* channel = process->GetChannel();
      if (!channel) {
        if (process->IsInitializedAndNotDead()) {
          Finish(false);
          return;
        }
        continue;
      }
      mojo::AssociatedRemote<chrome::mojom::RendererConfiguration> renderer;
      channel->GetRemoteAssociatedInterface(&renderer);
      renderers_.push_back(std::move(renderer));
    }
    remaining_ = renderers_.size() + 2;
    timer_.Start(FROM_HERE, base::Seconds(4),
                 base::BindOnce(&Application::Finish,
                                base::WrapRefCounted(this), false));
    for (auto& renderer : renderers_) {
      renderer.set_disconnect_handler(base::BindOnce(
          &Application::Reply, base::WrapRefCounted(this), false));
      renderer->SetCmLocalServicesPolicy(
          LocalServicesMojoSnapshot(),
          base::BindOnce(&Application::Reply, base::WrapRefCounted(this)));
    }
    content::GetNetworkService()->SetCmLocalServicesPolicy(
        LocalServicesMojoSnapshot(),
        base::BindOnce(&Application::Reply, base::WrapRefCounted(this)));
    net::cm_local_services::CancelStaleOperations(
        base::BindOnce(&Application::Reply, base::WrapRefCounted(this)));
  }

 private:
  friend class base::RefCounted<Application>;
  ~Application() = default;

  void Reply(bool applied) {
    if (!done_) {
      return;
    }
    if (!applied) {
      Finish(false);
    } else if (--remaining_ == 0) {
      Finish(true);
    }
  }

  void Finish(bool applied) {
    if (!done_) {
      return;
    }
    timer_.Stop();
    if (!applied) {
      net::cm_local_services::CurrentPolicy().Revoke();
    }
    auto callback = std::move(done_);
    renderers_.clear();
    std::move(callback).Run(applied);
  }

  size_t remaining_ = 0;
  base::OnceCallback<void(bool)> done_;
  std::vector<mojo::AssociatedRemote<chrome::mojom::RendererConfiguration>>
      renderers_;
  base::OneShotTimer timer_;
};

}  // namespace

network::mojom::CmLocalServicesPolicyPtr LocalServicesMojoSnapshot() {
  auto snapshot = net::cm_local_services::CurrentPolicy().Read();
  return network::mojom::CmLocalServicesPolicy::New(
      snapshot.revision, std::move(snapshot.guest_ports),
      std::move(snapshot.host_ports));
}

void ApplyLocalServicesPolicy(Profile* profile,
                              net::cm_local_services::Snapshot snapshot,
                              base::OnceCallback<void(bool)> applied) {
  DCHECK_CURRENTLY_ON(content::BrowserThread::UI);
  base::MakeRefCounted<Application>(std::move(applied))
      ->Start(profile, std::move(snapshot));
}

}  // namespace cm_browser
