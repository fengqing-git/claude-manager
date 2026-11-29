# Scoped DNS attribution diagnostic

This diagnostic is separate from Core, production routing and packet containment. Its read-only schema receipt (kept in the private repository) records the installed provider and SDK definitions without reading historical DNS events or starting a trace.

`dns-attribution.exe` runs only under the existing owned Rust root, in a fresh `state/dns-<uuid>/` directory. It holds its ordinary image and directory handles, derives `CM-Browser-DNS-<uuid>` and the exact session GUID from that new directory, and uses a real-time session without a log file. It never changes DNS, VPN, services, channels or privileges.

The provider is `Microsoft-Windows-DNS-Client` (`1c95126e-7eea-49a9-a3fe-a378b03ddb4d`). `EnableTraceEx2` receives an inclusion [event-ID filter](https://learn.microsoft.com/en-us/windows/win32/api/evntprov/ns-evntprov-event_filter_event_id) for exactly 3010, 3019, 3020, 3023, 8043 and 8044. Unsupported filters or permissions cause failure; there is no broader fallback. Versions are restricted to the installed schemas listed in the public receipt.

The callback uses TDH to read only the query-name property, then `ClientPID` after the complete name matches one of two new random `.invalid` names. It retains a record only when the PID belongs to a held fixture process and the event falls within its verified creation/exit interval. It stores at most 32 matching records; other names, results, addresses, payloads and activity counts are discarded. It never reads or dereferences the `QueryBlob` property.

The two fixture processes are the same verified native image, created suspended, assigned to separate private Jobs, and then resumed. They call `DnsQuery_W` and `GetAddrInfoW` on their own names through the existing system resolver. These are genuine OS DNS requests and may use the machine's configured resolver. The requests do not use the account proxy and are not Core acceptance evidence.

The retained fields are the fixture's held image path/hash, creation/exit times and API result, plus the matching event's ID/version, `ClientPID`, [emitter `ProcessId`/timestamp/ActivityId](https://learn.microsoft.com/en-us/windows/win32/api/evntcons/ns-evntcons-event_header). A separate service identity is not inferred from its PID. The image-derived WFP AppID is labeled separately from any packet observation; DNS templates do not supply AppID or a process lifetime key for `ClientPID`.

`--contract` uses the installed TDH schema on seven synthetic records: foreign name, wrong PID, unsupported version, wrong provider, before creation, after exit, and a valid own record. It starts no trace and makes no DNS requests. `build_probe.py` first compiles with the pinned Clang/SDK and the existing verified private Job, then runs only this contract. A trace requires the explicit `--acknowledge-owned-dns-test-only` option and a fixed successful compile receipt.

The native shutdown checks the exact session name/GUID before stop and queries again to verify absence. The Python driver reserves `--cleanup` after a trace timeout or native crash. The host `../dns_run.py` also reserves an independent cleanup in `finally`, holding the expected executable and Job bytes open while calling native cleanup. The private Job alone cannot stop an ETW kernel session. No cleanup command stops an unrelated session or service.

Source, compiler diagnostics, contract results and all failures remain under the owned diagnostic directory. Compilation and the no-trace contract must pass review before the first real trace is enabled. Missing events, access denial, trace loss, lifetime mismatch, overflow or incomplete cleanup are failures, not evidence of containment.
