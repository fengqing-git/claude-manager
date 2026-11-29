"""The final shared local-service layer, after private DevTools integration."""

from pathlib import Path

from local_services import blink, browser_gate, build, configuration, control
from local_services import cache_backend, cache_bodies, cache_inspector, cache_tests, history, navigation, network, network_updates, revision
from local_services import revoke, sw, sw_browser, sw_build

HERE = Path(__file__).resolve().parent
RECIPES = (navigation, history, configuration, control, network, network_updates, revision,
           browser_gate, blink, sw, sw_browser, cache_backend, cache_bodies,
           cache_inspector, cache_tests, build, revoke, sw_build)
PATHS = tuple(sorted({path for recipe in RECIPES for path in recipe.PATHS}))
ADDITIONS = {}
for directory, names in (
    ("net/base", ("cm_local_service_policy.h", "cm_local_service_policy.cc",
                  "cm_local_service_url.h", "cm_local_service_operation.h",
                  "cm_local_service_operation.cc", "cm_local_service_operation_unittest.cc")),
    ("chrome/common", ("cm_browser_local_service_wire.h", "cm_browser_local_service_wire.cc",
                       "cm_browser_local_service_wire_test.cc", "cm_lan_access_page.h",
                       "cm_lan_access_page.cc", "cm_lan_access_page_test.cc")),
    ("chrome/browser", ("cm_browser_local_services.h", "cm_browser_local_services.cc",
                        "cm_local_service_navigation.h", "cm_local_service_navigation.cc",
                        "cm_lan_access_navigation.h", "cm_lan_access_navigation.cc")),
    ("services/network", ("cm_local_service_request.h", "cm_local_service_request.cc",
                          "cm_local_service_request_unittest.cc", "cm_tcp_connect_job_unittest.cc")),
    ("third_party/blink/renderer/core/loader", ("cm_local_service_fetch.h",
        "cm_local_service_body_access.h", "cm_local_service_body_access.cc")),
    ("content/common/service_worker", ("cm_local_service_body_relay.h",
        "cm_local_service_body_relay.cc", "cm_local_service_body_relay_unittest.cc")),
):
    ADDITIONS.update({directory + "/" + name: HERE / name for name in names})
ADDITIONS.update({"services/network/" + name: HERE.parent / "network" / name for name in (
    "cm_broker_dns.cc", "cm_broker_protocol.cc", "cm_broker_protocol_unittest.cc",
    "cm_client_socket_factory.cc", "cm_client_socket_factory.h",
    "cm_transport_client_socket.cc", "cm_transport_client_socket.h",
    "cm_transport_client_socket_unittest.cc",
)})


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous local-service anchor: " + before[:120])
    return source.replace(before, after, 1)


def apply(path, source):
    if any(marker in source for marker in (
        "cm_local_", "cm_background_worker", "cm_browser_local_service", "CmLocal",
        "cm_lan_access",
        "CmLocalBrowserNavigation", "WithCmLocalNavigation",
        "CreateTransportClientSocketForDestination",
        "cm_cache_request_url",
    )):
        raise ValueError("Local-service source is already registered: " + path)
    if path == "third_party/blink/renderer/core/BUILD.gn" and '"//net",' in source:
        raise ValueError("Local-service core dependency is already registered")
    matched = False
    for recipe in RECIPES:
        if path in recipe.PATHS:
            source = recipe.apply(path, source, once)
            matched = True
    if not matched:
        raise ValueError("Unknown local-service source: " + path)
    return source
