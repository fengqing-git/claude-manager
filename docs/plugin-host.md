# 插件執行程式（`cm-plugin-host`）

每個執行中的 WebAssembly 插件一個程序，由 daemon 啟動。它在標準輸入輸出上講插件通道（`crates/cm-plugin-channel`），用 Wasmtime（48.x，Cranelift）執行插件預先編譯好的元件，並把作業系統的沙箱關在自己身上：就算插件突破了 Wasmtime，也碰不到使用者的檔案、網路、別的程式與鑰匙圈。

程式碼在 `crates/cm-plugin-host`，各部分：

| 檔案 | 內容 |
|---|---|
| `run.rs` | `run`：先送 hello，讀 `.cwasm`、關上沙箱，之後才把它變成程式碼；服務 daemon 的呼叫直到標準輸入關閉 |
| `precompile.rs`、`cache.rs` | `precompile`：在沙箱裡編譯、確認每個 import 都接得上，寫成只有這個執行程式認得的 `.cwasm` |
| `channel/` | 通道：呼叫、訂閱、記錄的上限，回覆只送一次 |
| `link/` | 插件每個 import 的答案：daemon 的方法、宿主服務、宿主自己的 `clock`／`log`／`events`、WASI；這一版沒有的回 `unavailable` |
| `convert/` | WIT 值與 daemon 的 JSON 互換，照名字不照順序 |
| `exports.rs` | daemon 呼叫插件的 export（`lifecycle`、`ui-messages`、`tools`），可以同時進行 |
| `busy.rs`、`limits.rs`、`alloc.rs` | 處理器時間、記憶體與表格的上限 |
| `code/` | macOS 上把編譯好的程式碼放進 `MAP_JIT` 記憶體 |
| `sandbox/` | macOS 的 Seatbelt profile；Windows 的 AppContainer 與 job |

## 命令列

```
cm-plugin-host precompile <component.wasm> <out.cwasm>
cm-plugin-host run --plugin <slug> --version <version> --component <out.cwasm> [--memory-mib <n>]
cm-plugin-host delete-sandbox --plugin <slug>
```

- `precompile` 成功時在標準輸出印一行 JSON：`{"compiled": <bool>, "engine", "source", "size"}`。`out` 已經是這個執行程式從同一份元件編出來的，就不再編（`compiled: false`），所以每次啟動前都可以先呼叫它。寫入時先寫 `<out>.<pid>.partial` 再改名，不會留下一半的檔案。
- `run` 先送 hello，再讀 `.cwasm`、載入插件。`--memory-mib`（16～16384）是插件記憶體的上限；官方插件不給。
- `delete-sandbox` 在插件的資料真的刪掉之後，刪掉沙箱為它留的東西（見 [plugins.md](plugins.md)〈移除〉）：Windows 是它的 AppContainer profile，本來就沒有算已刪掉，刪不掉時再試一次；macOS 沒有要刪的。刪掉了或本來就沒有，以 `0` 結束；刪不掉以 `1` 結束，原因印在標準錯誤。
- 結束碼：`0` 標準輸入關閉；`1` 執行程式無法開始，或通道壞了；`3` `.cwasm` 不是這個執行程式的或已過時，要重新 `precompile`；`4` 插件 trap、超時、超出記憶體，或開始後失敗。daemon 不論結束碼都會依退避重新啟動。

## 預編譯的快取

`.cwasm` 是一個信封：`"cm-cwasm"`、標頭長度、標頭 JSON（格式版本、引擎指紋、元件的 SHA-256、編譯結果的大小與 SHA-256）、編譯結果。引擎指紋是 Wasmtime 的相容性雜湊（版本、編譯設定、CPU 特性）的 SHA-256。

`run` 只載入自己的信封：不是信封、格式不同、引擎不同、大小或雜湊不符，一律以結束碼 `3` 拒絕，並對 `lifecycle.start` 回 `crashed`。被換掉的檔案、別台電腦或別的版本編的檔案都不會直接變成程式碼。App 更新後引擎指紋可能改變，安裝程式看到 `3` 就重新 `precompile`。

## 插件能 import 什麼

- 插件 API（`claude-manager:plugin/*@1.x`）的每一個函式都有答案，包括這一版 App 沒有的：沒有的、或型別對不上的，回 `unavailable`（不用 `define_unknown_imports_as_traps`）。
- WASI：`wasi:cli`、`wasi:clocks`、`wasi:random`（0.2 與 0.3）、`wasi:io`（0.2）、`wasi:filesystem`（0.2 與 0.3，但一個目錄也沒有：QuickJS 不論用不用都會 import 它）。環境變數與參數是空的，標準輸入是空的，標準輸出與標準錯誤逐行送到插件的記錄（info 與 warn）。
- 其他（`wasi:sockets`、`wasi:http` 等）在 `precompile` 就拒絕，插件裝不上。
- 插件必須 export `claude-manager:plugin/lifecycle`。

## 換算

- daemon 的方法照 `api/api.json` 與插件自己的型別換算，欄位與分支都照名字。
- daemon 回來的值裡插件不認得的欄位略過；插件不認得的 enum 或 variant 分支變成它的 `unknown`（沒有 `unknown` 就是型別不合）。
- 插件傳來的值裡有這一版 App 不認得的欄位（不是空的 option）或 `unknown`，回 `invalid`，不送給 daemon。
- 宿主服務（`http`、`storage`、`notify`、`ui`）照參數名稱換算。搬位元組的三個（`http.fetch`、`storage.read-file`、`storage.write-file`）在插件的型別相符時用固定型別，不逐個值轉，免得一個位元組變成幾十個位元組；型別不符（例如插件以別版的介面建成）時照樣能用，只是逐個值轉，並在插件的記錄裡說一聲。

## 上限

| 項目 | 上限 | 超過時 |
|---|---|---|
| 插件的記憶體 | `--memory-mib`（全部線性記憶體合計） | 配置失敗，插件通常 trap |
| 執行程式自己的記憶體 | 插件上限＋192 MiB（有 `--memory-mib` 時） | 程序以 `4` 結束 |
| 不放手的處理器時間 | 30 秒；插件等宿主（呼叫、睡眠、讓出）後重新計算 | trap，回 `crashed`，以 `4` 結束 |
| 同時進行的呼叫 | 64 | `rate-limited`（`retryAfterMs` 100），不送給 daemon |
| 訂閱 | 64 | `invalid` |
| 每個訂閱排隊的事件 | 256 | 結束這個訂閱，通知 daemon |
| 記錄 | 每秒 50 行，最多連續 200 行；每行 8 KiB | 丟掉並計數，以一行 warn 說丟了幾行：每秒最多一行，插件不再寫也會說；這行也算在速率內 |
| 一則訊息 | 通道的 16 MiB | 呼叫與訂閱回 `invalid`，export 的回答改成 `failed`；通道照常 |

`lifecycle.start` 兩秒內結束就照實回覆；超過兩秒先回 `ok`，讓它繼續跑。之後才失敗或 trap，就把原因寫進記錄並結束程序。`start` 進行中，其他 export（`on-message`、`tools`、`stop`）照常回應。

## 沙箱

### macOS

`run` 讀完 `.cwasm`、`precompile` 打開輸出檔之後，就以 `sandbox_init` 套上 Seatbelt profile，之後一直有效：

- `(deny default)`：沒有檔案讀寫、網路（連線與聆聽）、Mach 服務（鑰匙圈就在其中）、啟動程式與 fork。
- `deny default` 之外還有幾樣讀得到，逐項關掉：別的程序的資訊（命令列、路徑）、I/O Registry（序號在裡面）、硬體 UUID（`gethostuuid`）、sysctl（只留 `hw.*` 與系統版本，Cranelift 與標準函式庫要用；電腦名稱、網卡位址都讀不到）、Darwin 通知。
- 只允許：對自己送訊號與查詢、`dynamic-code-generation`（JIT 記憶體）。`precompile` 另外只能寫 `<out>.<pid>.partial` 與 `<out>` 這兩個路徑。
- 已經打開的標準輸入輸出照常可用。

App 以強化執行環境簽章，`cm-plugin-host` 只有 `com.apple.security.cs.allow-jit`（`macos/plugin-host.entitlements`；daemon 與 App 本體沒有）。強化執行環境下，Wasmtime 預設用 `mprotect` 把資料變成可執行，會被系統殺掉；所以載入時先把編譯結果複製到 `MAP_JIT` 的記憶體（`code/jit.rs`），再告訴 Wasmtime 程式碼已經就位。

`src/sandbox/macos_tests.rs` 讓一個原生程式套上同樣的 profile，逐項確認（每一項在沙箱外先確認做得到）：讀使用者檔案、列 `/Users`、讀 `/etc/hosts`、寫檔、TCP 與 Unix socket 連線、聆聽連接埠、鑰匙圈的 Mach 服務、別的程序的命令列與路徑、對別的程序送訊號、啟動 `/usr/bin/true`、fork、序號、硬體 UUID、網卡位址、電腦名稱，全部被拒；JIT 的程式碼照常執行。

### Windows

daemon 啟動的 `cm-plugin-host.exe` 只是啟動器：它打開檔案，把自己在沙箱裡再啟動一次，把標準輸入輸出與檔案以 handle 交過去（`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`，其他 handle 都不繼承），等它結束並轉交結束碼。

- AppContainer：每個插件一個（名稱由 slug 的雜湊而來，插件之間也碰不到），編譯另用一個；沒有任何 capability，所以沒有網路；低完整性。只讀得到明確開放給它或給所有 App 套件的檔案。第一次執行時建立 profile，插件的資料真的刪掉時以 `delete-sandbox` 刪掉。
- Job：只能有一個程序（不能啟動程式）、啟動器結束就結束、未處理的例外直接結束、有 `--memory-mib` 時限制記憶體（插件上限＋512 MiB）、限制剪貼簿、桌面與系統設定等 UI 操作。另以 `PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY` 禁止建立子程序。
- 環境變數只留 `SystemRoot` 與 `LOCALAPPDATA`：Windows 10 少了 `LOCALAPPDATA` 就不讓 AppContainer 裡的程序啟動（錯誤 203），所以 daemon 啟動插件主機時也把它交過去。Windows 會把它改指到容器自己的資料夾，並加上同樣在容器裡的 `TEMP`、`TMP`。插件看不到這些環境變數。沙箱裡的那一份會先確認自己在 AppContainer 裡，否則不做事。
- 以 `DETACHED_PROCESS` 啟動，沒有主控台。用 `CREATE_NO_WINDOW` 時 Windows 10 會為它啟動 `conhost.exe`，沙箱不准，程序一啟動就結束（0xC0000142）。
- 安裝時 `cm-plugin-host.exe` 和 `cm-daemon.exe` 放在一起（daemon 在自己旁邊找它）；`install-acl.ps1` 只對這一個檔案開放「所有 App 套件」讀取與執行（`Grant-PluginHostSandboxRead`）。安裝資料夾裡另外開放給所有 App 套件的只有 Chromium 的 `browser\`（瀏覽器程式本身）。它會載入的 DLL 不能放在安裝資料夾（例如 `vcruntime140.dll`，它用 System32 裡的），否則沙箱裡的那一份讀不到、無法啟動。

## 測試

- `cargo test -p cm-plugin-host`：單元測試、macOS 沙箱的原生探測、不允許的 import 在 `precompile` 被拒、`delete-sandbox` 對沒跑過的插件照樣成功。
- `just test-plugin-host`：先建 `tests/plugin`（以 Rust 1.100.1 建成 `wasm32-wasip3` 元件；它做什麼由 `lifecycle.start` 的設定決定），再連同需要它的測試一起跑：export 與並行、事件、霸占處理器、會讓出的長時間工作、記憶體、呼叫與記錄洪水、標準輸出、WASI、`start` 失敗、一個插件當掉不影響另一個、改過或別的檔案不載入。
- 啟動時間與記憶體：`CM_PLUGIN_HOST_TEST_PLUGIN=<插件> cargo test -p cm-plugin-host --test host -- --ignored --nocapture --exact startup_time_and_memory`；`CM_PLUGIN_HOST_MEASURE` 可以用 `:` 分隔列出更多插件。
