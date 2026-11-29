"""Private, per-generation CDP sessions on the managed control channel.

This final shared layer runs after Windows control I/O, leaving that recipe's
strict anchors intact. It neither enables remote debugging nor changes sandbox
or network policy.
"""

from pathlib import Path

from bootstrap import devtools_session

HERE = Path(__file__).resolve().parent
CONTROL = "chrome/browser/cm_browser_control.cc"
COMMON = "chrome/common/BUILD.gn"
BROWSER = "chrome/browser/BUILD.gn"
CONFIG = "chrome/common/cm_browser_config.cc"
AGENT = "content/browser/devtools/devtools_agent_host_impl.cc"
WORKER = "content/browser/devtools/dedicated_worker_devtools_agent_host.cc"
PATHS = (CONTROL, COMMON, BROWSER, CONFIG, AGENT, WORKER)
ADDITIONS = {
    "chrome/browser/" + name: HERE / name
    for name in ("cm_browser_devtools.h", "cm_browser_devtools.cc")
}
ADDITIONS.update({
    "chrome/common/" + name: HERE / name
    for name in ("cm_browser_devtools_wire.h", "cm_browser_devtools_wire.cc",
                 "cm_browser_devtools_wire_test.cc")
})


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous private DevTools anchor: " + before[:100])
    return source.replace(before, after, 1)


def apply(path, source):
    if path == WORKER:
        if 'MayAttachToRenderFrameHost(' in source:
            raise ValueError("Private DevTools worker permission check is already registered")
        source = once(source, '#include "content/browser/storage_partition_impl.h"',
                      '#include "content/browser/renderer_host/render_frame_host_impl.h"\n'
                      '#include "content/browser/storage_partition_impl.h"')
        source = once(source, '#include "content/browser/worker_host/dedicated_worker_host.h"',
                      '#include "content/browser/worker_host/dedicated_worker_host.h"\n'
                      '#include "content/public/browser/devtools_agent_host_client.h"')
        return once(source, 'bool DedicatedWorkerDevToolsAgentHost::AttachSession(DevToolsSession* session) {\n',
                    'bool DedicatedWorkerDevToolsAgentHost::AttachSession(DevToolsSession* session) {\n'
                    '  auto* worker = GetDedicatedWorkerHost();\n'
                    '  if (!session->GetClient()->MayAttachToRenderFrameHost(\n'
                    '          worker ? worker->GetAncestorRenderFrameHost() : nullptr)) {\n'
                    '    return false;\n'
                    '  }\n')
    if path == AGENT:
        if 'MayAttachToURL(GetURL(), false)' in source:
            raise ValueError("Private DevTools target permission check is already registered")
        source = once(source, '#include "content/public/browser/devtools_external_agent_proxy_delegate.h"',
                      '#include "content/public/browser/devtools_agent_host_client.h"\n'
                      '#include "content/public/browser/devtools_external_agent_proxy_delegate.h"')
        return once(source, '  session->SetAgentHost(this);\n  if (!AttachSession(session)) {',
                    '  if (!session->GetClient()->MayAttachToURL(GetURL(), false)) {\n'
                    '    return false;\n'
                    '  }\n'
                    '  session->SetAgentHost(this);\n  if (!AttachSession(session)) {')
    if path == CONTROL:
        source = devtools_session.apply(source, once)
        source = once(source, '{"v":1,"event":"ready","spawn_broker":1}',
                      '{"v":1,"event":"ready","spawn_broker":1,"devtools":1}')
        if '{"v":1,"event":"ready"}' in source:
            source = once(source, '{"v":1,"event":"ready"}',
                          '{"v":1,"event":"ready","devtools":1}')
            for literal in ('{"v":1,"event":"ready","spawn_broker":1,"devtools":1}',
                            '{"v":1,"event":"ready","devtools":1}'):
                source = once(source, f'    constexpr char kReady[] = R"({literal})";',
                              f'    static constexpr char kReady[] = R"({literal})";')
        return source
    if path == COMMON:
        if '"cm_browser_devtools_wire.cc"' in source:
            raise ValueError("Private DevTools common sources are already registered")
        source = once(source, '    "cm_browser_config.h",',
                      '    "cm_browser_config.h",\n'
                      '    "cm_browser_devtools_wire.cc",\n'
                      '    "cm_browser_devtools_wire.h",')
        return once(source, '    "cm_browser_config_test.cc",',
                    '    "cm_browser_config_test.cc",\n'
                    '    "cm_browser_devtools_wire.cc",\n'
                    '    "cm_browser_devtools_wire_test.cc",')
    if path == BROWSER:
        if '"cm_browser_devtools.cc"' in source:
            raise ValueError("Private DevTools browser sources are already registered")
        return once(source, '    "cm_browser_control.h",',
                    '    "cm_browser_control.h",\n'
                    '    "cm_browser_devtools.cc",\n'
                    '    "cm_browser_devtools.h",')
    if path == CONFIG:
        source = once(source, '!LowerHex(*seed, 64) || !HttpUrlSyntax(url) ||',
                      '!LowerHex(*seed, 64) ||\n'
                      '      !(url && (*url == "about:blank" || HttpUrlSyntax(url))) ||')
        return once(source, '  auto url = HttpUrl(&configuration.raw_url);',
                    '  auto url = configuration.raw_url == "about:blank"\n'
                    '                 ? std::make_optional(GURL("about:blank"))\n'
                    '                 : HttpUrl(&configuration.raw_url);')
    raise ValueError("Unknown private DevTools source: " + path)
