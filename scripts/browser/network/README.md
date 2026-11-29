# Native account-network prototype

This directory contains the source for the browser core gate. It does not alter
the installed App or automatically apply anything to the Chromium checkout.

## Source pins and patch generation

The generator accepts only the approved Mac and Windows commits in
`patch_edits.py`, refuses changed input files and unexpected anchors, and creates
an ordinary patch. It checks the patch with `git apply --check`; the source tree
remains unchanged. Use a source checkout with all eight input files still clean:

```sh
python3 scripts/browser/network/generate_patch.py \
  --source target/browser-engine/macos-arm64/src \
  --output /absolute/path/outside/chromium/native-network.patch
python3 -m unittest discover -s scripts/browser/network -p 'test_*.py'
```

On Windows, `scripts/browser/product_patch.py` also applies `windows_p2p.py`: a
managed network service records its mode for the process, and WebRTC UDP sockets
fail before binding, matching the macOS controlled-spawn refusal. `windows_mdns.py`
gives that service no mDNS sockets for `.local` lookups or the WebRTC responder.

The generated patch adds source files to `services/network`, extends the trusted
`NetworkServiceParams` with `cm_browser_managed` and `cm_browser_endpoint`, and
adds `ContentBrowserClient::ConfigureCmBrowserNetworkParams()` with an empty
default implementation. Chrome's implementation supplies its already-connected
account endpoint. No Chrome-specific launcher dependency is added to Content.

Normal Content clients keep their existing behavior. In managed mode a missing
endpoint, an invalid endpoint type, unsupported network binding or attempted
NetworkService reinitialization is fatal. All managed URLRequestContexts receive
the dedicated socket factory immediately before `Build()`. DNS uses the native
system-resolver override, with internal DNS/DoH/upgrade disabled, and QUIC is
disabled. SSL sockets still come from `SSLClientContext`; no TLS verification
override is installed.

## Transport and cancellation

The endpoint must be a connected AF_UNIX byte-stream socket on macOS or a
connected **FILE_FLAG_OVERLAPPED** named-pipe client handle on Windows. Windows
launchers must preserve the overlapped open mode when inheriting/duplicating the
handle. The native channel creates no INET sockets or local listeners. Dedicated
read/write threads keep blocking IPC work off the NetworkService sequence;
Windows I/O waits on a cancellation event, and Unix shutdown interrupts blocked
reads and writes. Completion callbacks are posted to the owner's sequence.

Frames are a four-byte big-endian length followed by UTF-8 JSON, bounded at
65,536 bytes. `v=1` and strictly increasing positive u32 request IDs accompany
resolve/connect/read/write/close operations. IDs and connection IDs never wrap
or reuse; limits are 256 outstanding requests, 64 connections and 16,384 data
bytes per operation. Canceled requests retain a bounded tombstone until their
reply arrives.

Chromium does not know about the 64-connection limit on its own, so the socket
factory lowers its pool soft caps to 24 normal and 6 WebSocket sockets (size
randomization can at most double them). A full pool then stalls requests and
closes idle sockets instead of failing navigations. A connect that still finds
every broker connection in use retries every 50 ms until one is released, or
until Chromium abandons the connect job, instead of failing with
`ERR_INSUFFICIENT_RESOURCES`. Each connected socket keeps one broker read
outstanding, so an idle pooled socket learns that the peer closed or sent data,
stops reporting itself idle, and is discarded by the pool's next cleanup. Closing a connection wakes its pending peer operations. Malformed,
unknown or duplicate replies, pipe EOF and write failures close the endpoint and
fail every pending operation; there is no native TCP fallback.

The reply schema has only plain field names, base64, IPv4 strings and a fixed
error vocabulary. Escaped strings/keys, duplicate keys and nested objects are
rejected before conversion to a dictionary, including escaped-key aliases such
as `\u0069d`. Full u32 identifiers are represented exactly and emitted with
Chromium's integer-double JSON option, never as floating-point JSON tokens.

A failed reply is exactly `{"v":1,"id":N,"ok":false,"error":NAME}`, and each
name maps to one Chromium error:

| Name | Chromium error |
|---|---|
| `unavailable` | `ERR_PROXY_CONNECTION_FAILED` |
| `rejected` | `ERR_NETWORK_ACCESS_DENIED` |
| `lan_off` | `ERR_BLOCKED_BY_LOCAL_NETWORK_ACCESS_CHECKS` (-385) |
| `refused` | `ERR_CONNECTION_REFUSED` |
| `unreachable` | `ERR_ADDRESS_UNREACHABLE` |
| `timeout` | `ERR_TIMED_OUT` |
| `closed` | `ERR_CONNECTION_CLOSED` |
| `invalid` | `ERR_INVALID_ARGUMENT` |

Any other name is a malformed reply and closes the endpoint. `lan_off` means a
local-network address while the account's LAN switch is off; in a primary main
frame the browser then shows its own explanatory page
(`chrome/common/cm_lan_access_page.cc`, from `scripts/browser/local_services/`)
instead of Chromium's generic one. A failed lookup reaches that page as
`ERR_NAME_NOT_RESOLVED` with -385 kept as its resolve error. `lan_off`,
`refused` and `unreachable` arrived with that page, so the daemon sends them
only to a core whose manifest declares `"lan_access": 1`; an older core would
close the channel on them.

## Validation status and required native gate

The offline Python tests cover pin/anchor safety and source preservation. The
Chromium gtests cover framing, limits, out-of-order replies, cancellation, EOF,
partial transfers and rejected datagrams. They are added to the existing network
service test source set; after a real GN build, run:

```sh
autoninja -C out/CmBrowser services_unittests
out/CmBrowser/services_unittests \
  --gtest_filter='CmBroker*:BrokerClientTest.*:CmTransportSocketTest.*'
```

Passing patch generation is not C++ compilation or browser-runtime proof. The
real core gate must additionally verify the visible managed browser, unchanged
renderer/GPU sandboxing, native TLS/certificate failures, proxy-only HTTPS,
WebSocket and account isolation on macOS and Windows. Raw sockets, WebRTC,
platform URLSession and other auxiliary paths still require OS-level outbound
denial; the URLRequestContext factory alone does not prove whole-process
containment. Native execution remains pending until those tests actually run.
