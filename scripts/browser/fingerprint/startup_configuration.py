"""Configure the account fingerprint before a renderer runs its first task.

The seed used to reach renderers only through the channel-associated
RendererConfiguration.SetInitialConfiguration message. A navigation commit uses
other pipes and task queues, so a renderer could lay out text first and abort in
CurrentAccountFingerprint(). Renderers now read the configuration with a sync
Mojo call inside RenderThreadStarted(), before RenderThreadImpl::Init() returns
and before any document, worker or worklet can exist. The initial
configuration message still carries the same value; applying it again is a
no-op, and readers use a neutral profile if the startup read ever fails.
"""

MOJOM = "chrome/common/renderer_configuration.mojom"
BINDERS = "chrome/browser/chrome_content_browser_client_receiver_bindings.cc"
CLIENT = "chrome/renderer/chrome_content_renderer_client.cc"
OBSERVER = "chrome/renderer/chrome_render_thread_observer.cc"
PATHS = (MOJOM, BINDERS, CLIENT, OBSERVER)
# Only this recipe edits the upstream binder file; keep its formatting intact.
PRESERVE_FORMATTING = (BINDERS,)

INTERFACE = """// Claude Manager: a managed renderer reads its account fingerprint with this
// call before its first task, so no document, worker or worklet runs before
// the account profile is applied.
interface CmRendererStartup {
  [Sync, NoInterrupt]
  GetAccountFingerprint() => (array<uint8, 32> seed, uint32 algorithm);
};

"""

RESPONDER = """class CmRendererStartupImpl : public chrome::mojom::CmRendererStartup {
 public:
  CmRendererStartupImpl(const std::array<uint8_t, 32>& seed, uint32_t algorithm)
      : seed_(seed), algorithm_(algorithm) {}

  void GetAccountFingerprint(GetAccountFingerprintCallback callback) override {
    std::move(callback).Run(std::vector<uint8_t>(seed_.begin(), seed_.end()),
                            algorithm_);
  }

 private:
  const std::array<uint8_t, 32> seed_;
  const uint32_t algorithm_;
};

void BindCmRendererStartup(
    const std::array<uint8_t, 32>& seed,
    uint32_t algorithm,
    mojo::PendingReceiver<chrome::mojom::CmRendererStartup> receiver) {
  mojo::MakeSelfOwnedReceiver(
      std::make_unique<CmRendererStartupImpl>(seed, algorithm),
      std::move(receiver));
}

"""

REGISTRATION = """  // No task runner: this binds and replies on the IO thread, so a starting
  // renderer never waits for the UI thread.
  if (cm_browser::IsManaged()) {
    registry->AddInterface<chrome::mojom::CmRendererStartup>(
        base::BindRepeating(&BindCmRendererStartup,
                            cm_browser::FingerprintSeed(),
                            cm_browser::FingerprintAlgorithm()));
  }
"""

STARTUP = """namespace {

// Runs inside RenderThreadStarted(), before the renderer's run loop starts.
void ConfigureCmAccountFingerprintAtStartup(RenderThread* thread) {
  mojo::Remote<chrome::mojom::CmRendererStartup> startup;
  thread->BindHostReceiver(startup.BindNewPipeAndPassReceiver());
  std::vector<uint8_t> seed;
  uint32_t algorithm = 0;
  if (!startup->GetAccountFingerprint(&seed, &algorithm) ||
      seed.size() != 32u || (algorithm != 1u && algorithm != 2u)) {
    // Readers use the neutral profile until SetInitialConfiguration arrives.
    return;
  }
  std::array<uint8_t, 32> value;
  std::ranges::copy(seed, value.begin());
  if (blink::WebAccountFingerprint::Configure(value, algorithm)) {
    blink::FontCache::Get().Invalidate();
  }
}

}  // namespace

"""


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous renderer startup anchor: " + before[:60])
    return source.replace(before, after, 1)


def include(source, anchor, headers):
    for header in headers:
        if '#include ' + header + '\n' in source:
            raise ValueError("Renderer startup include already present: " + header)
    return once(source, anchor, anchor + "".join("#include " + header + "\n" for header in headers))


def apply(path, source):
    if "CmRendererStartup" in source:
        raise ValueError("Renderer startup configuration is already applied")
    if path == MOJOM:
        anchor = "// Configures the renderer.\ninterface RendererConfiguration {\n"
        return once(source, anchor, INTERFACE + anchor)
    if path == BINDERS:
        source = once(source, '#include "base/feature_list.h"\n',
                      "#include <array>\n#include <memory>\n#include <vector>\n\n"
                      '#include "base/feature_list.h"\n')
        source = include(source, '#include "chrome/common/chrome_features.h"\n',
                         ('"chrome/common/cm_browser_mode.h"',
                          '"chrome/common/renderer_configuration.mojom.h"'))
        source = include(source, '#include "mojo/public/cpp/bindings/binder_map.h"\n',
                         ('"mojo/public/cpp/bindings/self_owned_receiver.h"',))
        source = once(source, "}  // namespace\n\nvoid ChromeContentBrowserClient::ExposeInterfacesToRenderer(\n",
                      RESPONDER + "}  // namespace\n\n"
                      "void ChromeContentBrowserClient::ExposeInterfacesToRenderer(\n")
        anchor = ("  registry->AddInterface<metrics::mojom::CallStackProfileCollector>(\n"
                  "      base::BindRepeating(&metrics::CallStackProfileCollector::Create));\n")
        return once(source, anchor, anchor + REGISTRATION)
    if path == CLIENT:
        source = include(source,
                         '#include "third_party/blink/public/platform/web_account_fingerprint.h"\n',
                         ('"chrome/common/renderer_configuration.mojom.h"',
                          '"third_party/blink/renderer/platform/fonts/font_cache.h"'))
        source = once(source, "#include <functional>\n", "#include <algorithm>\n#include <array>\n#include <functional>\n")
        source = once(source, "void ChromeContentRendererClient::RenderThreadStarted() {\n",
                      STARTUP + "void ChromeContentRendererClient::RenderThreadStarted() {\n")
        return once(source, "  blink::WebAccountFingerprint::RequireConfiguration();\n",
                    "  blink::WebAccountFingerprint::RequireConfiguration();\n"
                    "  ConfigureCmAccountFingerprintAtStartup(RenderThread::Get());\n")
    if path == OBSERVER:
        return once(source,
                    "  blink::WebAccountFingerprint::Configure(seed, cm_browser_algorithm);\n"
                    "  blink::FontCache::Get().Invalidate();\n",
                    "  // Usually a no-op: the renderer applied the same value at startup.\n"
                    "  if (blink::WebAccountFingerprint::Configure(seed, cm_browser_algorithm)) {\n"
                    "    blink::FontCache::Get().Invalidate();\n"
                    "  }\n")
    raise ValueError("Unknown renderer startup source: " + path)
