# 內建 Chrome DevTools MCP

兩平台固定使用官方 Node 22.23.4 與 `chrome-devtools-mcp` 1.12.0。
Node 釘點包含 [2026-10-21 官方安全修補](https://nodejs.org/en/blog/release/v22.23.4/)；此更新本身不修正同字首目錄的誤擋，仍需下述可信目錄驗證。
不執行 npm 安裝腳本，也不在使用者執行時下載 Node、npm 套件或 Chrome。
官方套件保持原樣，CM 的帳號傳輸與安全限制位於外層的 `cm-*.mjs`。
外層保留官方 CLI 的 `utils/polyfill.js` 初始化，先封鎖主機網路，再載入該模組與官方伺服器。
啟動時確認 `DisposableStack`、`AsyncDisposableStack` 與 `SuppressedError` 均可用，避免 Node 22 在實際工具操作時才失敗。

`chrome-devtools-lock.json` 保留官方下載 URL、Node SHA-256、npm SHA-256／SHA-512 SRI、版本與授權資訊。
`check-upstream` 會比對 Node 官方 `SHASUMS256.txt` 及 npm registry metadata；下載與重新導向只接受列入清單的官方 HTTPS 來源。
這不是上游 PGP 簽章驗證。

```sh
python3 -B scripts/mcp/stage.py check-upstream
python3 -B scripts/mcp/stage.py stage --platform macos-arm64 \
  --output target/mcp-stage/macos-arm64/mcp/chrome-devtools
python3 -B scripts/mcp/stage.py stage --platform windows-x64 \
  --output target/mcp-stage/windows-x64/mcp/chrome-devtools
```

加上 `--offline` 可只使用已核對的下載快取。
擷取只保留 Node 程式及其 LICENSE；MCP 套件保留完整官方內容、Apache-2.0 LICENSE 與第三方授權聲明。
有連結、路徑穿越、大小寫碰撞、不符架構、授權或相依套件變更時會拒絕產出。
既有輸出須符合本次鎖定版本與完整 manifest 才能取代；升級釘點時須保留舊 stage，另建新輸出；夾有額外檔案或曾被修改的資料夾會拒絕覆寫。

輸出 `manifest.json` 包含版本、平台、上游來源及每個檔案的相對路徑、大小、SHA-256，沒有建置時間欄位。
manifest 本身不列入自己的檔案清單，且由正式安裝／App 簽章的資源清單保護。

| 平台 | 安裝位置 |
| --- | --- |
| macOS arm64 | `Claude Manager.app/Contents/Resources/mcp/chrome-devtools` |
| Windows x64 | `<安裝根目錄>\mcp\chrome-devtools` |

Mac 打包會先核對檔案，再以 App 的身分重簽 Node，保留官方 entitlements、hardened-runtime flags 與 runtime version。
`refresh-signed-node` 只允許 Node 因簽章改變，核對簽章後更新 inventory；其他檔案變動會拒絕。
最後才簽整個 App。獨立修改 Node 後不能沿用舊 manifest。
Mac production browser staging 也要求核心 manifest 的 `devtools_ipc: 1`，避免與沒有 CM 私有 CDP 的舊核心一起出廠。

## 執行限制

註冊名稱是 `cm-chrome-devtools`，內建 ID 是 `builtin:chrome-devtools`。
既有使用者設定的 `chrome-devtools` 保留原樣；UI 將帳號瀏覽器與 `builtin:hostctl` 的主機操作分開，帳號瀏覽器預設逐帳號停用且不能刪除內建項目。

daemon 以一般參數陣列傳入可信任的 `--state-dir` 與 `--roots-json`，不經 shell，也不由 guest 選擇。
Node 使用 `--experimental-permission`，只讀取套件、帳號 state 與已授權分享路徑，只能寫入該帳號 state；不開放 child process、worker 或 inspector 權限。
`TMPDIR`／`TEMP`／`TMP` 指向此連線自己的帳號暫存目錄。

傳輸僅使用 stdio JSON 行：

```json
{"v":1,"channel":"mcp","message":{"jsonrpc":"2.0","id":1,"method":"tools/list"}}
```

CDP 使用 `channel: "cdp"`。共用目錄身分驗證使用固定的 `channel: "roots"`：Node 只送遞增的安全整數 `id`，daemon 只回同一個 `id` 與布林值 `valid`，不接受 Node 或 guest 指定目錄。每條連線保留實際啟動時的共用目錄快照，daemon 核對核心回報的正規路徑、目錄類型、檔案編號與建立時間；不從其他連線的歷史授權合併推導。
Node 在工具準備前及檔案複製後等待此驗證；私有 state／artifacts／tmp 仍保留原有 `lstat` 與身分檢查。這避免 Node 22 對 `project` 與 `project-backend` 這類同字首目錄的裸目錄檢查誤擋，也不增加父目錄或其他兄弟目錄的存取權限。
目錄檢查全程序最多八個，連等待工作名額在內最多五秒；工作若已進入作業系統檔案呼叫，仍占用名額直到結束。Node 最多八個等待中的驗證，180 秒上限涵蓋原本最長 120 秒的瀏覽器啟動；EOF、取消與錯誤會立即拒絕等待，不留下連線。
核心連線中斷（核心送出 detach、daemon 的待送訊息超過位元組預算、帳號瀏覽器關閉或打不開）時，daemon 送 `{"v":1,"channel":"closed","message":{}}` 給 Node，只讓進行中的工具呼叫失敗。
Node 關閉當次 CDP 後回同一個 `closed` 確認；daemon 丟棄確認前收到的 CDP（它們屬於已中斷的連線），下一次工具呼叫再建立新的核心連線。沒有發送過 `closed` 卻收到確認時視為協定錯誤。
guest EOF 則先關閉 Node stdin、收取結束前輸出。
MCP 行上限 32 MiB、CDP 上限 16 MiB。Node 的輸出佇列以 64 MiB 為上限，daemon 每條核心連線的待送訊息以 32 MiB 位元組預算為準（另有 16,384 則的寬鬆上限），不以少量則數截斷：頁面在 `Runtime.enable` 時會一次重播最多 1,000 則已存的 console 訊息。
核心自己的 DevTools 輸出佇列仍只容 128 則（`kDevToolsOutputPackets`，計數在 UI 執行緒寫完後才遞減）：一次送達超過約 128 則時核心以 `limit` 中斷連線。
為了不讓重播撞上這個上限，daemon 在 Node 送出某個 session 的 `Runtime.enable`／`Log.enable` 前，先在同一個 session 送 `Runtime.discardConsoleEntries`／`Log.clear`（id 從 2³¹−1 往下數，不與 Node 的 id 重疊），收到回覆才送出 enable；同一 session 之後的指令排在後面，順序不變，其他 session 不受影響。清除失敗或 5 秒沒回覆時照樣送出 enable 並記 warn；清除的回覆不轉給 Node。頁面載入時一次印出上百則訊息仍會讓當次呼叫失敗；放寬上限要重建核心。
initialize 與 tools/list 不附加瀏覽器；第一次工具需要 CDP 時，才交由 daemon 處理已綁定帳號的受管瀏覽器。
包裝器不能選擇 WebSocket URL、瀏覽器路徑或其他帳號，失敗時不啟動一般 Chrome；結束時只 disconnect，不關閉帳號瀏覽器。

Puppeteer 的 `targetFilter` 會略過已知不支援的 URL，避免初始 tab 等待流程卡在內建頁面。
它保留空 URL、HTTP(S)、data 及 `about:blank`（含尾斜線、query、fragment）；blob 僅允許有效 HTTP(S) 來源或含識別碼的 `blob:null/`。
WebUI、extension、DevTools、檔案、巢狀或無效來源的 blob 等其他 URL 都會略過。
這是可靠性篩選，不是安全邊界：回呼不會在每次 URL 更新時重跑，部分 worker 另有處理流程。
核心的 URL／WebUI 與帳號 profile 檢查才負責拒絕存取；不能用這項篩選宣稱新核心的真實連線已通過。
所有分頁都沿用本帳號既有的 browser context；`new_page` 的 `isolatedContext` 在啟動瀏覽器或送出 CDP 前直接拒絕，並提示省略這個參數。
核心也拒絕建立或移除 browser context，避免以 CDP 改寫帳號代理或儲存隔離。

### 本機網站管理工具

CM 在同一個官方伺服器保留原有 32 個工具，另外註冊三個工具，共 35 個；其中 `screencast_start`／`screencast_stop` 由 daemon 從清單移除並拒絕呼叫（見 `docs/mcp.md`），Claude Code 實際看到 33 個：

| 工具 | 參數 | 回傳 |
|---|---|---|
| `list_local_services` | `{}` | `{services: [...]}` |
| `set_local_service` | `{target: "guest" 或 "host", port: 1..65535, enabled: boolean}` | 本次規則 |
| `remove_local_service` | `{target: "guest" 或 "host", port: 1..65535}` | `{removed: true}` |

規則沿用 `BrowserLocalService`：`instanceId`、`target`、`port`、`enabled`、`url`。
參數不接受 `instance`、`instanceId`、任意位址或其他未知欄位；帳號由既有 MCP 連線決定。
這三個工具不會開啟瀏覽器，也不會要求共用檔案系統根目錄驗證。

Claude 可先執行 `set_local_service({target: "guest", port: 8765, enabled: true})`，
再用 `new_page({url: "http://localhost:8765"})` 操作該帳號 Linux 的網站，不必請使用者逐次手動開 port。
主機網站使用 `host.cm.localhost`；每個帳號都能控制這台電腦（2026-11-19 起），`host` 規則和 `guest` 規則一樣只需要開啟帳號瀏覽器。
規則變動會讓同帳號的所有本機網站連線短暫重連，外網及其他帳號不受影響。

工具使用 `local_services` 通道：

```json
{"v":1,"channel":"local_services","message":{"id":1,"method":"list","params":{}}}
```

`method` 只接受 `list`、`set`、`remove`，回覆為 `{id, result}` 或 `{id, error: {code, message}}`。
每條連線使用遞增正安全整數 ID，最多八筆未回覆操作，30 秒逾時；請求上限 1 KiB、通道回覆上限 32 KiB。
取消或逾時的 ID 仍占有界名額直到 daemon 回覆，以免將晚到的回覆誤配到新操作；已送出的變更可能完成，應重新列出規則確認。
EOF／傳輸錯誤立即拒絕未完成操作。權限或參數錯誤以 MCP `isError` 回傳固定文案，正常連線可繼續使用。
官方套件未改檔；包裝器保留其原工具 handler，只有上述三個名稱走新增的 dispatcher。

官方 telemetry、CrUX、source maps、file navigation 與設定檔監看都停用。
匯入官方套件前，會封鎖 fetch、HTTP(S)／CONNECT、HTTP/2、TCP、TLS、UDP、DNS（含自訂 Resolver）與子程序入口，再同步 Node 的 ESM exports。
這是程式層封鎖，不能宣稱 Node 已受 WFP 或 Seatbelt 網路隔離；直接主機下載、source map 等需要主機請求的功能目前不可用。

檔案輸入只接受授權分享根目錄或自己的 artifacts／tmp，使用檔案身分與變動檢查建立私有快照；輸出只允許自己的 artifacts／tmp。
Windows 支援 `/mnt/cm-host/<drive>/...` 與本機磁碟的 `\\?\` 路徑，拒絕 UNC、裝置路徑、ADS、`..`、保留名稱及越界連結。
guest 宣告的 MCP roots 不會擴大授權。
核心不授予 DevTools 本機檔案讀寫權限，因此 `upload_file` 在讀取指定檔案或送出 CDP 前明確拒絕，不能以私有複製當成上傳驗收通過。

## 驗證

```sh
python3 -B -m unittest discover -s scripts/mcp/tests -p 'test_*.py' -v
target/mcp-stage/macos-arm64/mcp/chrome-devtools/node \
  --test scripts/mcp/tests/runtime.test.mjs
target/mcp-stage/macos-arm64/mcp/chrome-devtools/node \
  --test scripts/mcp/tests/local-services.test.mjs
target/mcp-stage/macos-arm64/mcp/chrome-devtools/node \
  scripts/mcp/check-runtime.mjs \
  --runtime target/mcp-stage/macos-arm64/mcp/chrome-devtools
target/mcp-stage/macos-arm64/mcp/chrome-devtools/node \
  scripts/mcp/check-local-services.mjs \
  --runtime target/mcp-stage/macos-arm64/mcp/chrome-devtools \
  --output /absolute/path/to/a/new/private-fixture
```

`check-runtime.mjs` 對真正的固定版套件執行 initialize、tools/list、上傳／越界拒絕與 EOF，子程序使用正式 permission flags。
可選 `--probe-attach` 只讀第一次 CDP 請求；它不提供 CDP 回應，也不會開啟實際瀏覽器。
`check-local-services.mjs` 使用真正的固定版官方 SDK 與正式 Node 權限，檢查 35 工具清單、嚴格參數、回傳格式、取消及既有工具的拒絕行為。
其中 local-service daemon 回覆為測試替身，僅證明 JS／官方 SDK 契約；真正 guest 自行授權與瀏覽器導覽仍需另做產品實測。
網路防護測試只使用自己的 loopback TCP／UDP 正控制，確認封鎖後未收到請求。

Windows 的 Node-only 原生測試須使用全新、來源不可由 Limited 使用者寫入的私有資料夾；不能取代已安裝的 App 或開啟瀏覽器。
只執行 `--test-name-pattern="guest drive|host URL|script inputs|managed target|browser cleanup"` 可避免執行含合成 CDP 回應的傳輸單元測試。
保存來源 archive／manifest SHA、Limited task receipt、完整 stdout 與退出碼。
Mac 也需對重簽後的 Node 執行相同握手，確認保留 hardened runtime 後仍能執行 V8。
這些驗證不代表受管 Chrome 的工具操作或完整產品流程已通過；實際帳號、私有 CDP、代理及生命週期另由產品驗收確認。
