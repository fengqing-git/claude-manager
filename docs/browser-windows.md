# 帳號瀏覽器 Windows 版規劃

最新狀態見文末的「2026-11-04 Windows 對等驗收」。

狀態（2026-11-01）：里程碑 3 的本輪接受標準已通過，M4 下一步待使用者選擇。`6b088c33…` 核心與 service 重綁修正完成建置、原生測試與新包安裝，新版 994 檔案及完整 ACL／控制程式／SCM 均已驗證。使用者授權兩個 E610 埠僅更新 Windows 驅動至 `1.9.74.0` 並正常重開一次後，`15:26:13.5Z` 的同一 boot 通過啟動前 WFP current 6／stale 0、真正 daemon 開關、兩項 Chrome smoke／有效擷取及 renderer／cleanup 核對；有效系統事件觀測延伸至 `15:40:51.7730761Z` 無新增 41／1001／6008。舊 AppID 不匹配、`14:45`／`14:51` 的 `0x3D` 與失敗證據照常保留；單次新實驗未證明根因、永久修復或長期穩定性。沒有有效核心時仍回報 `CoreMissing`／`CoreInvalid`，服務未證明隔離時回報 `IsolationUnavailable`，不開啟瀏覽器（`crates/cm-daemon/src/browser/native_windows/session.rs`）。macOS 版的設計與驗證見 `docs/browser.md`。

## 已決定

| 項目 | 決定 | 來源 |
|---|---|---|
| Chromium 版本 | 與 Mac 相同的 `156.0.8078.48`（`d0c02bfa…`）；`source-lock.json` 的 Windows 157 改回 156，之後兩平台一起升級；2026-12-02 鎖定檔升到 `158.0.8127.108`，Windows 尚未建置，待辦見 `docs/browser-chromium-158.md` | 使用者，2026-10-31、2026-12-02 |
| 建置地點 | Windows 測試機（16 核、64 GB、D: 可用約 133 GB）原生建置；Chromium 不能交叉編譯 | 使用者，2026-10-31 |
| 網路隔離 | 系統服務加 WFP 阻擋，瀏覽器所有流量經私人 named pipe 交給 daemon，再走帳號代理；保留 Chromium 原生沙盒 | 使用者，2026-10-31 |
| 範圍 | 分兩階段：先能開、只走代理、基本指紋、語言／時區／定位、登入 Claude；再補 Windows 專屬的指紋部分 | 使用者，2026-10-31 |
| 本機檔案網址 | Windows 受管模式完整封鎖 `file://`，包含直接本機檔案；保留上傳／下載檔案對話框，未受管模式與 Mac 不變 | 使用者，2026-11-01 |
| 重新開機後 AppID | service 啟動時依已驗證核心的當次 AppID 自動重綁，只移除失效自有規則；保留每次產品開啟前的隔離核對 | 使用者，2026-11-01 |
| 沿用 | 主機原生、強制代理、固定指紋；自動驗證不造訪 Claude 官網，登入由使用者驗證；螢幕解析度與 DPR 維持主機原值 | `docs/browser.md` |

## 早期 spike 紀錄（2026-10-25，歷史狀態）

已有紀錄證明的：

- Windows 157 原始碼同步、隔離的 SDK／工具鏈、`gn gen` 成功；3 個原生 gtest 共 42 項通過。完整 `chrome` 建置在約 37k 步時仍在執行，之後沒有結果；測試機上沒有 `chrome.exe`。
- 6 條只以 AppID 為條件的持久 WFP 阻擋規則，在安裝它的程序正常結束或被終止後仍有效，移除時只動自己的規則。
- 私人 handle 傳遞與 4 條 pipe、互動工作階段的可見視窗、named pipe 轉送到 SOCKS 測試伺服器。

當時尚未做過：真正的 Chromium 核心啟動、核心與 helper 的 WFP 封包驗證、DNS 代查、WebRTC、BFE 重啟與重開機、產品程式碼、打包。後續進度依下方各里程碑紀錄，不以這份早期清單描述目前狀態。

## 里程碑 1 結果（2026-11-01）

- 來源：`156.0.8078.48`（`d0c02bfa…`）在 `D:\cmcg-a439552780d64d54`。WebRTC 的 Git 抓取在測試機仍因 Schannel TLS 失敗，改用鎖定的官方封存檔，Git revision 未驗證（`git_revision_verified=false`）。
- Patch：在 Mac 以 `build/apply_patches.py`、`product_patch.py` 對官方封存檔產生合併 patch（SHA-256 `2aa87c46…`，231 個檔案），再由 `native-apply --combined-patch` 核對雜湊後套用。Mac 的合併 patch（`313fa82a…`）與改動前逐檔相同。
- 建置：`native-run --production` 輸出到 `out/CmProd`，58,467 步，`-j 16` 約 12 小時，輸出 12.9 GB；`ninja -n` 沒有待辦。
- 測試：bootstrap 13、fingerprint 45、network 27，共 85 項全過，沒有停用項目。
- 踩到的坑：輸出資料夾名稱不能長。`out/CmProductWindows` 讓一個 Blink 產生檔的完整路徑剛好 260 字元而失敗；V8 metagen 會重新呼叫 `gn desc`，建置前要先執行 `dotfile`，否則它會去找系統 SDK。
- 這些測試不代表瀏覽器能啟動：Windows 專屬的 C++（控制通道寫入、外部程式阻擋、略過 Crashpad、定位）目前只有編譯過，控制通道寫入另有 gtest，其他都沒實際執行。

## 里程碑 2 結果（2026-11-01）

- 程式：`crates/cm-daemon/src/browser/native_windows/`（`bundle.rs` 核對 manifest、`session.rs` 啟動與關閉）；`cm_platform::private_pipe`（只有本人能開、拒絕遠端的 overlapped pipe）與 `spawn_std_child_with_handles`（只在 spawn 鎖內讓兩條 pipe 可繼承，暫停建立、放進 kill-on-close job 後才繼續）。控制訊息的讀寫移到 `browser/control.rs` 與 Mac 共用。
- 封裝：`windows-build/core_package.py` 依 `gn desc … runtime_deps` 複製 790 個檔案（1.49 GB）並產生 manifest。執行檔只留 `chrome.exe`，所以網路規則只需涵蓋這一個程式。
- 實機（`native_windows::smoke_test` 加 `smoke_driver.ps1`，在互動工作階段執行）：manifest 核對 0.9 秒、`ready` 握手 0.7 秒；視窗標題顯示帳號名稱；兩個分頁透過 pipe、daemon broker、`cm-netstack` 與本機 SOCKS 測試伺服器載入（測試伺服器自己回答 DNS 與頁面，不用真實網路，也沒有造訪 Claude 官網）；正常關閉 0.3 秒、profile 記錄 `Normal`、沒有殘留程序。紀錄在 `evidence/2026-11-01-windows-156-first-launch.json`。
- 檢查：Mac 與 Windows 的 clippy（`-D warnings`）皆無問題；Mac Rust 測試 1,838 項全過；Windows 的 daemon 瀏覽器測試 37 項全過。

里程碑 2 的實機發現與後續分工；本輪實作及未驗證部分見下方里程碑 3：

| 發現 | 交給 |
|---|---|
| 核心資料夾要授予 `ALL APPLICATION PACKAGES`（`S-1-15-2-1`）與 `ALL RESTRICTED APPLICATION PACKAGES`（`S-1-15-2-2`）讀取與執行，否則 Chromium 的 AppContainer 沙盒無法啟動子程序，頁面開不出來。`C:\Program Files` 預設有，`D:\Claude Manager` 沒有，安裝程式要設定 | 5 |
| 核心會讀主機登錄檔的 `Software\Google\Chrome\Extensions`：主機上的設定不該影響帳號瀏覽器 | 3 |
| 工具列顯示「Action required」，可能與上一項有關 | 3 |
| 核心向代理要求 `http://wpad/`：它沿用了 Windows 的自動偵測 proxy 設定，主機設定不該影響帳號瀏覽器，要固定成不讀系統 proxy，並和 Mac 比對 | 3 |
| 核心連 `clients2.google.com`、`update.googleapis.com`，也會嘗試更新元件（SODA 等）。這些都走代理，但要決定是否關閉，所有背景連線也要在封包驗證中確認 | 3 |
| 啟動時多一個「新分頁」；控制程式碼與 Mac 共用，要和 Mac 比對 | 4 |
| `blink.mojom.WidgetHost` 的 message 7（`RegisterRenderFrameMetadataObserver`）被拒絕：6 次執行中出現 2 次，附近沒有 validation 錯誤，頁面仍正常，原因未查明 | 4 |
| `is_official_build=false` 下 DCHECK 預設開啟，兩平台皆然。2026-11-16 已關閉：上游 GPU 快取的一個 DCHECK 讓客戶 Mac 的瀏覽器開頁即中止，現在所有建置都帶 `dcheck_always_on = false`，兩個打包程式也拒收開著 DCHECK 編譯的核心 | 5 |
| 測試機的網路會把公共 DNS 查詢回成 `198.18.x.x` 假位址，`cm-netstack` 正確拒絕；實機網路測試不能依賴直連的代理 | 3 |

## 里程碑 3 結果（2026-11-01，本輪接受標準已通過）

### 核心與可重現性

下表分開記錄已編譯快照與最新候選。使用者後續決定完整封鎖受管 Windows 的 `file://`；兩個入口的 recipe、來源檢查與新 patch 已完成，候選也已另行完成 Windows 原生編譯與三組 gtest，紀錄與前一快照分開保留。

| 產物 | SHA-256 |
|---|---|
| 里程碑 1／2 的 Windows 合併 patch | `2aa87c46e7c146799fb5c49631e7996a4b76eda393c329ac6df35631e84ae147` |
| 前一已編譯的 Windows 合併 patch | `921fd5a7a0349dfea91d7794b2e12c36f7f8004966d4c426fc3659fe269b2863` |
| 前一快照從舊樹套用的差異 patch | `2450ede6672077c08f80eed02b8ede7b6e59c1e3fc92d30ed30332d34edc378e` |
| 最新 Windows 候選合併 patch（含完整 file URL guard） | `6b088c33c9a1c5ac3974b944210842fc538c5beab49c864a319b757ddc0d7987` |
| 最新候選從原 `2aa87c46…` 樹套用的累積差異 | `d3b8562614551371a63c3e43778d2e193d6cbfe5cebe2165a6718eb380cdeb4f` |
| 從 `921fd5a7…` 到最新候選的單檔差異 | `f94f3ba08c3db4e55a1974682967ef4b1656d3bfb26d5965492d56347e6d948b` |
| Mac 合併 patch（本輪再次核對，保持逐位元組不變） | `313fa82a6353623c77a70f4bcc6b296fb185e96dd3a686c16fbefc17eeec776f` |

- 最新候選合併 patch 的 263 個檔案通過 pristine 正向與嚴格反向套用檢查。累積差異為 113,625 bytes，只改 37 個 `.cc`，可套到原舊樹並與新樹逐檔相同；檢查後舊驗證樹已恢復。從 `921fd5a7…` 追加的差異只改 1 個 `.cc`，也通過嚴格 roundtrip；紀錄保留在 `target/browser-src-156/evidence/m3-continuation-20261101/`。
- 前一 `921fd5a7…` 快照已在 Windows 的同一份短路徑 checkout 成功建置 `chrome`、`cm_browser_bootstrap_unittests`、`cm_account_fingerprint_unittests`、`cm_browser_network_unittests`。該快照的三組 gtest 合計 85 項全數通過，runner 的 guard／receipt 已完成且 `tool_entry_exit=0`；**最新 `6b088c33…` 候選已套用單檔差異，完成正式設定的原生編譯及 bootstrap 13／fingerprint 45／network 27，共 85 項測試，全數通過且 runner 完整結束，`tool_entry_exit=0`**。M1 的舊結果與本輪結果也分開保留。
- Mac 本次再次通過產品層 189 個檔案的 `product_patch --check`、spawn 層 33 個檔案的檢查，以及 256 個檔案的合併 patch 匯出／反向檢查；精確 SHA-256 仍與上表相同。這些是來源可重現性檢查，不是額外的原生 UI 或硬體實測。
- Rust：Mac 全 workspace 1,838 項通過、25 項略過；Windows 瀏覽器單元測試 38 項通過、2 項略過。兩項略過的真實核心 smoke 已另行以互動工作階段明確執行，各 1 項通過，並有真實 exit code 0、driver 與擷取證據，詳見下方實測。Mac 第一輪因外接磁碟授權等待導致 daemon 啟動逾時，失敗紀錄保留；改用內建磁碟的獨立測試輸出目錄後完成全套，未變更正式 App 或帳號資料。
- Python：新增完整 file URL 阻擋檢查後，product patch 33 項、windows-build 78 項通過；後者以 `windows-build-tests-78.log` 為這次成功紀錄，其他失敗紀錄照常保留。fingerprint 共 270 個不同測試，重新核對來源版本後 269 項通過，另 1 項因驗證 checkout 未生成 `media/media_buildflags.h` 而未通過，不能記為全數通過。

第一個測試安裝包 `cm-windows-0.1.13-m3-6b088c33-20261101` 為 485,174,003 bytes，SHA-256 `ad16f3a6b7c4c1a82d46d443376f27cf97a571e0abf4652ef5fa4d35dcd31de8`。使用者已明確同意關閉／更新 Windows App 與 daemon、備份資料，以及獨占既有 `demo` 帳號做真正 daemon 測試；該包安裝已完成，exit code 0。它尚不包含後述 service 啟動重綁修正。舊程式完整備份 1,682 個檔案、659,412,175 bytes，逐檔雜湊一致；資料庫與 auth 共 4 個檔案也已備份核對，SQLite `quick_check=ok`、schema 12、1 個 instance，備份動作未變更來源內容或 ACL。

### 核心保護與驗證界線

以下核心修改只註冊在 Windows recipe，並以 Windows／受管模式條件保護；Mac 輸出已再次確認逐位元組不變，精確值見上表。

| 項目 | 程式行為與界線 |
|---|---|
| 系統 proxy、外部擴充功能 | 不建立系統 proxy 讀取器，不讀 WPAD／PAC，2026-11-15 起 recipe 另讓網路模組不採用任何代理設定（兩平台共用，見 [帳號瀏覽器](browser.md)的「只走帳號代理」；Windows 核心尚未以此重建）；略過主機登錄檔、原則與預裝位置的外部擴充功能，保留 component extensions 的註冊；其本機磁碟資源仍受下述 file URL guard 限制。本輪兩個全新 smoke profile 的完整視窗均未見 `Action required` |
| Registry／GPO 與雲端管理 | 不建立主機 platform policy loader，不接管主機雲端註冊；早期 `install_static` 的 profile 路徑不套用主機原則，缺少或無法建立指定 profile 時結束，不回退到主機預設 profile。另略過已識別的主機更新原則、強制回報與 IE 企業站台清單入口 |
| Windows SSO | 網路驗證只保留 basic／digest，拒絕 NTLM／Negotiate，避免 SSPI 使用主機身分或由 lsass 代為連網；一般密碼管理與自動填入保留 |
| WebAuthn／passkey | 公開金鑰建立、取得、能力查詢與更新回報在進入 discovery／UI 前拒絕；Windows FIDO API 回傳不可用，密碼管理員的 passkey 列舉／刪除也不進 `webauthn.dll` 或 Windows Hello。密碼型 credential 請求保留；尚未實測原生 UI 不出現 |
| BITS 與區網發現 | 元件下載不交給 BITS；停用 Media Router、mDNS 與受管 WebRTC UDP。本輪兩次有效擷取均無核心直接網路、DNS／服務代查及 mDNS；BITS 前後快照均為 0，觀測界線見下方實測 |
| `file://` | 舊已編譯快照只有 UNC／`.lnk` 限制；後續安全複查發現映射網路磁碟／reparse 的覆蓋不足，使用者已決定完整封鎖受管 Windows 的 `file://`，連直接本機檔案也不載入。最新候選在兩個 file URL 入口內、其 filesystem／file-access 操作之前回覆 `ERR_ACCESS_DENIED`；候選已完成原生編譯與單元測試，實際瀏覽器行為仍待驗證；未受管與 Mac 不變 |
| 外部程式與主機整合 | 程序啟動只允許自己的 `chrome.exe`，拒絕外部協定、檔案／資料夾開啟、native messaging、Web Share、設為預設瀏覽器及查詢已安裝 App。停用 Jump List、PWA provider、profile／桌面捷徑、pinning、背景／開機啟動、Restart Manager 註冊、taskbar migration，以及相關主機狀態改寫入口 |
| 原生通知與匯入 | Windows 通知改用靜默本機 bridge，不退回主機通知；不列舉其他瀏覽器，直接匯入入口也拒絕讀取其 profile。保留使用者自行選取的 HTML 書籤與密碼 CSV 匯入 |
| Crashpad／WER | 在 `chrome_elf` 的早期入口就略過 Crashpad、清除繼承的 handler pipe，並不註冊 WER runtime module；job 加上 `JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION`，`GetErrorMode` 保留繼承旗標並加入 `SEM_NOGPFAULTERRORBOX`。這是來源與建置證據，尚無本輪真實 crash／WER 驗收 |

file URL 的兩個入口是 `FileURLLoaderFactory::CreateLoaderAndStartInternal` 與 `CreateFileURLLoaderBypassingSecurityChecks`，都在入口先拒絕，而非等 helper 內的磁碟路徑解析或 `file_access` 之後才判斷 UNC。由 file URL helper 載入的磁碟型擴充功能資源也會被拒絕；擴充功能路由本身仍可能在呼叫 helper 之前先 `stat`，因此這不是所有 filesystem／reparse 呼叫的全面隔離證明。

列印、既有下載隔離、固定設定頁、Bluetooth／HID／USB／Serial 及上傳／下載檔案對話框入口保留；新的 file URL guard 不作用於這些檔案選擇介面，也不能因此宣稱所有主機外部行為都已實機證明。這些保留功能尚待實機回歸。系統 proxy 的處理已改為兩平台共用（2026-11-15）；Mac 仍有讀取 External Extensions JSON 與主機原則的暴露，後續是否處理由使用者決定。

### 服務、打包與測試工具

- `Request::PrepareBrowser`／`Event::BrowserIsolated` 已接入 `cm-runtime-service`。daemon 的 `availability()` 先驗證核心，再要求 SYSTEM 服務建立並重新核對六層持久 WFP block；規則的 provider、sublayer、layer、AppID 與 block 動作都須相符，否則不啟動核心。現在不是單純的唯讀存在檢查。
- `Role::Browser`、簽章清單核對、`package.py --browser`、`build_windows_test.sh <新名稱> <已封裝核心目錄>` 與 `Grant-BrowserSandboxRead` 已實作；本輪已完成安裝內容、ACL、服務及真正 daemon 的 `PrepareBrowser` 驗證。AppContainer SID `S-1-15-2-1`、`S-1-15-2-2` 只授予讀取／執行。先前管理員測試 `the_rules_block` 的結果仍分開保留，不以它代替本輪產品流程。
- `net_capture.ps1` 只在新資料夾啟動，拒絕既有同名 trace；停止前核對自己的 receipt 與 trace 輸出位置，保留每個 `logman`／`tracerpt`／`netsh` 的輸出、exit code、程序快照、summary／report 與 artifact 雜湊。空擷取、缺程序身分、失敗命令或無法判定的遺失事件都不能成為隔離通過。
- 每次擷取另做唯一 `.invalid` 名稱的 DNS positive control，停止時記錄名稱與發起 PID。報告須同時看到 caller header PID 的 3006 事件及 DNS 服務所帶的 `ClientPID`；不把 DNS 服務的 header PID 當發起者，也不要求主機所有其他 DNS 都為零。歸屬使用時間、PID、建立／結束時間與 process sequence，避免 PID 重用；詳見 `scripts/browser/windows-build/README.md`。
- 擷取工具已完成一次實機 preflight：拒絕既有資料夾／同名 trace 且保留原 trace，完整停止／轉換後 `EventsLost=0`、`BuffersLost=0`，DNS positive control 通過。該次沒有開 Chrome，故唯一限制是 `no_program_process_observed`，`observation_valid=false`、`network_passed=null`；這只驗證擷取工具，紀錄在 `capture-tool-preflight.json`。
- `smoke_driver.ps1` 拒絕正在執行的同核心，僅觀察自己啟動的 test 後代；每次使用新證據資料夾。v3 在啟動後立即保留 process handle，取得真正 exit code；Chrome 的 CIM 路徑暫時為空時，最多短暫重查 3 次同 PID／CreationDate，只有確認程序消失才略過舊資料列，仍存活而不明、查詢失敗或身分改變都拒絕並記錄 PID。Windows Limited 的真實 cmd 0／42 與 48 項辨識行為檢查均通過，沒有從文字 log 推定 exit code。
- 截圖只使用已核對程序身分的 HWND／PrintWindow，沒有桌面 fallback，也不點擊、打字或切換焦點。`sandbox_probe.ps1` v2 只在目前執行緒暫用 per-monitor DPI awareness，於 `finally` 還原；Windows 原生 `Add-Type` 編譯與完整視窗截圖均已通過，未改全域 DPI。任何失敗都在 `finally` 通知 `smoke-close`，只收尾自己持有的 test；測試或殘留失敗回傳非 0。token probe 只查詢 token，要求至少一個 renderer，且每個 renderer 為低完整性或受限 token；AppContainer 另行記錄。

舊 `capture-baseline` 重讀後更正為 20 個 Chrome 程序、24 筆 mDNS send（IPv4／IPv6 各 12）及 912 筆 receive，原先 936 是兩者合計；trace header 的 `EventsLost`、`BuffersLost` 都為 0。該次沒有 DNS provider 事件、完整 capture receipt 或同次 DNS control，不能證明 DNS 代查已受觀測。另一次 `capture-dnscheck` 只確認 schema：3006／3008 的 header PID 是 caller，其餘代查事件帶 `ClientPID`；不能代替新版核心的同次控制。Kernel-Network send 是網路堆疊事件，不等同線路封包；WFP drop 另列為阻擋嘗試，不計為實際送出。

本輪紀錄在 `target/browser-src-156/evidence/m3-continuation-20261101/`；原始 ETW 與 DNS trace 保留於忽略版控的 `windows-build/.build/<run>/`。`network_passed` 只描述一份有效擷取的結果，不能替代安裝、兩項 smoke、renderer token、WFP 持久性或完整里程碑驗收。

### 首個安裝包與核心實機結果（首次重新開機前）

- 安裝清單的 Ed25519 簽章與 994 個成員的實際大小／SHA-256 全部相符，其中 browser role 為 791 檔。核心精確集合為 790 檔加 manifest，僅有 `chrome.exe`；核心 manifest SHA-256 為 `4493d041da176a5a0d57c451b1fc5de77d68db695bdc4f9091032ade7a2dd8ed`，`gate_build=false`、source pin 仍為 `d0c02bfad08ec92a6ffcf989e53cd995e6381a4c`。2702 個程式樹物件 ACL 合格，browser 的 791 檔／7 資料夾均有兩個 AppContainer SID 的 RX、無寫入，未見非信任 owner／writer 或 reparse。唯讀 `--verify-installed-control` 回傳 0，SCM 為 Running／Auto／LocalSystem、image 路徑正確；見 `installed-program-verification.summary.json`。安裝根目錄另保留 1477 個既有額外檔案，精確檔案集合只對 browser 宣稱，未刪除舊資料。
- App 以 `Limited` 啟動；安裝後檢查時 App PID 8996、daemon PID 27496。原帳號、`hasProxy`、`authActive` 保留，VM／session 均為 0。真正 daemon 的 `browser_probe` 開啟得到 Running、關閉得到 Stopped，cleanup 完成且核心無殘留。此前自有 provider 的 browser 規則為 0，此後為精確 6 條 enabled／persistent block，涵蓋 IPv4／IPv6 connect、accept、listen，每條只有同一核心的 AppID 條件；Windows 自動加入的 `INDEXED` 旗標保留。這證明重新開機前的產品入口建立規則；重開後的匹配缺口另列於下方，不以此結果取代，見 `real-daemon-wfp-proof.json`。

| 最終執行 | Rust／driver | 擷取與程序 | renderer 與關閉 |
|---|---|---|---|
| `runtime-open-6b088c33-r3`：`opens_and_closes_the_real_core` | 1 passed，真正 exit 0，driver `passed=true` | 17 個 Chrome 完整 lifecycle，`observation_valid=true`、`network_passed=true` | 11 個 renderer 全部 integrity RID 0 且 restricted，正常關閉／profile `Normal`，cleanup 成功、無殘留 |
| `runtime-offline-6b088c33`：`stays_offline_without_its_proxy` | 1 passed，真正 exit 0，driver `passed=true` | 17 個 Chrome 完整 lifecycle，`observation_valid=true`、`network_passed=true` | 11 個 renderer 全部 integrity RID 0 且 restricted，正常關閉／profile `Normal`，cleanup 成功、無殘留 |

兩次 capture 都已停止，`EventsLost=0`、`BuffersLost=0`，各自唯一 DNS positive control 通過；核心 direct send、receive、connection attempt、DNS／服務代查、mDNS 與 WFP drop 均為 0。這是兩段有效觀測中的結果，不是線路封包證明，也不把主機其他程序的 DNS 算成核心流量。renderer 的 `is_app_container=false` 另有如實記錄；本輪沙盒通過依據是實際低完整性與受限 token，不把讀取／執行 ACL 推定為 AppContainer token。BITS 工作前後均為 0，最後核心殘留為 0。

兩個視窗原始範圍均為 1890×2024，儲存圖最長邊縮至 1000。open r3 頁面正常、右側 UI 完整且沒有 `Action required`；offline 顯示 `ERR_NO_SUPPORTED_PROXIES`，同樣沒有 `Action required`。兩者仍多一個 New Tab，留在 M4 處理，本輪未改動。這些 smoke 使用自己的測試 profile、代理與頁面，沒有複製原帳號 profile，也沒有自動造訪或登入 Claude。

前兩輪失敗完整保留：`runtime-open-6b088c33` 的 Rust 通過但 driver 遺失 exit code（`null`），截圖亦未涵蓋完整右側；`runtime-open-6b088c33-r2` 已取得真正 exit 0，但因短暫 CIM `ExecutablePath=null` 而安全拒絕。兩輪都有有效且無直接流量的擷取，仍不列為完整 smoke 通過；後續工具修正與最終 r3 紀錄分開保留。

### BFE 嘗試與重新開機驗出的 AppID 缺口

使用者已明確授權本次標準、無 Force 的 BFE 停啟嘗試及一次正常 Windows 重新開機，並接受若 OS 拒絕獨立 BFE 停啟，以完整重開機驗證持久性。管理員執行 `sc.exe stop BFE` 回傳 5／`Access is denied`，BFE 保持 Running，獨立 hot restart 沒有完成；11 個相依服務前後狀態與 `CanStop` 相同，包含執行中但 `CanStop=false` 的 `mpssvc`。沒有另外要求停止相依服務，也沒有改權限、服務保護或其他安全設定；見 `bfe-standard-attempt.json`。

正常 `shutdown.exe /r /t 0` 的請求回傳 0，未使用強制關閉 App 參數。該次 boot 為 `2026-11-01T13:39:11.5000000Z`；首次 WFP 匯出前，CM App／daemon／Chrome 與 VM 均為 0，沒有要求任何 App 或瀏覽器啟動。BFE 已重新建立，Running／Auto、PID 4188，程序於 `13:39:26.1252893Z` 啟動；runtime service 為 Running／Auto／LocalSystem、PID 5500。`13:39:35` 快照的 `desktop_user=null`，當時 App／帳號恢復尚待登入；後續恢復紀錄另列下方，不回寫這份快照。見 `reboot-m3-request.json`、`persistence-after-reboot-m3.json`。

獨立比對完整 `wfp-full-state-after-reboot-m3.xml` 與重開前證據，確認原六個 filter key／filter ID、provider、sublayer、六層 layer、block 動作、唯一 AppID equal 條件及 persistent／enabled 狀態全部保留。因此 **WFP 物件保存通過，對目前核心的匹配未通過**：六條條件仍指向 `\device\harddiskvolume5\claude manager\browser\chrome.exe`，但重新呼叫 `FwpmGetAppIdFromFileName0` 成功回傳的目前 AppID 已是 `\device\harddiskvolume7\claude manager\browser\chrome.exe`。以目前 `appid=D:\Claude Manager\browser\chrome.exe` 篩選的首次 XML 沒有自有規則，不是六個物件被刪除；完整 state 保留舊目標，不能證明它們仍隔離目前核心。完整匯出附帶兩個 XML 根節點，僅在記憶體包裝後解析，原始內容不變；見 `persistence-proof-m3.json`、完整 state 及 `current-browser-appid-after-reboot-m3.json`。未呼叫 `browser.open` 補回規則掩蓋結果，重開後沒有網路測試，`network_passed=null`。

`installed-control-after-reboot-m3.json` 另證明 release manifest、runtime service、核心 manifest、`chrome.exe` 四個 pinned 雜湊一致，唯讀 `--verify-installed-control` 回傳 0、SCM 設定正確。這是重開後的四檔控制驗證，不冒充完整 994 檔重驗，也不修復 AppID 匹配；當時桌面使用者仍為 null，App／瀏覽器尚未啟動。

正式 daemon 每次 `availability()` 仍先要求 `isolate` 並核對當下 AppID 的六條規則，未得到隔離證明就不啟動核心。上述負面驗證時未啟動核心，沒有已觀察到的漏連線；重開前兩項 smoke 的通過結果不能補足這個重開機缺口。

使用者已選定 service 啟動時自動重綁並移除失效自有規則，並接受更新服務及再次重新開機驗證。修正程式碼先驗證完整簽章資產及 ACL，再於同一個 transaction 建立／保留當次六條阻擋並清理已確認自有的舊規則；任何 ownership 衝突或驗證失敗都中止，不處理其他 provider。含 browser 的 release 才要求 BFE dependency，保留其他既有相依服務；startup 驗證完成後才回報 Running，進度 checkpoint 涵蓋資產驗證及重綁。新服務包已完成建置與安裝，實機驗證範圍與缺項另列下方；核心的 `6b088c33…`／manifest 雜湊不變。

使用者已登入 `user1`；登入操作期間另一次 boot 為 `13:45:06Z`，與上面的 `13:39` 負面驗證分開。之後 App 以 Limited 恢復，觀測 App PID 9616、daemon PID 26996，原 `demo`、`hasProxy`、auth active 保留，VM／session 均為 0、browser 為 Stopped。這是更換服務前的原安裝版 App／帳號恢復紀錄，不能代替後續修正版驗收。

私有唯讀工具 `target/browser-src-156/evidence/m3-continuation-20261101/verify_wfp_rebind_m3.py` 已備妥：讀取完整 state、當次 API AppID、postboot metadata 與原六個 key；要求只有精確六層的 persistent／enabled block、唯一 equal AppID blob 與目前 API 相同，provider／sublayer／service ownership 及 BFE dependency 正確。它分開回報規則與觀測有效性、stale 數量、舊 key 是否仍在，不固定 key 或 weight，也不把先開瀏覽器修復算成 boot 成功。metadata 必須綁定兩份輸入雜湊、證明新舊 boot 時間順序並記錄啟動前沒有 App／daemon／Chrome；fixture 與保留的真實負面結果均符合預期，不能代替新服務的實機驗收。使用方式見 windows-build README。

### 重綁修正版安裝與 WFP 結果（驅動更新前的歷史結果）

本節的 cold1／reb1 與 `14:51` 結果均早於 E610 驅動更新；當時整體穩定性未通過，原始結果不回寫為成功。最新 nic1 驗收另列下方。

- Production 程式碼已完成。Mac 的 service lib 68 項及 `windows_browser_rebind` 9 項通過，Mac／Windows clippy 與 fmt check 通過；Windows 實機 normal suite 為 80 passed／2 ignored，兩項 ignored 另用獨立隨機 TestOwner 執行：live block 1 項、rollback／rebind 1 項，各 exit 0。最終原生測試執行檔 SHA-256 為 `65c1d01d53375bd54207e12faec70147f1efdf592be0fcb7586b15d20d63993d`，與正式服務執行檔分開；紀錄在 `rebind-source-validation/` 及 `rebind-service-*-fixture4.*`。測試沒有操作產品 provider。
- 原始 baseline 失敗與 fixture3 的失敗均保留。fixture3 把 HTTP body 導向 NUL，卻仍拿 stdout 比對，是測試工具錯誤；fixture4 修正測試觀測，production 程式碼沒有因此修改。不能把舊失敗紀錄覆寫成通過，也不能把獨立 TestOwner 的 live 測試直接當成產品重開機證據。
- 新包 `cm-windows-0.1.13-m3-rebind-20261101` 為 485,121,809 bytes，SHA-256 `413aaad7dcfba2538779e56027f47c412e9b979b22867288762f05636f9dcf7e`，payload 的 Ed25519 簽章與 994 個成員已驗證，installer 仍無 Authenticode。安裝 exit 0；事前另做新的 DB／auth 四檔備份，`quick_check=ok`、schema 12、1 個 instance，並備份舊程式七檔、55,605,576 bytes，雜湊一致。這些是第二輪備份，不取代前述完整舊程式備份；見 `installer-m3-rebind-receipt.json`、`data-backup-pre-rebind-integrity-check.json`、`program-backup-pre-rebind-receipt.json`。
- `installed-rebind-m3-policy-summary.json` 證明新安裝的 service 在 App／daemon／Chrome 都未啟動時，已有 current AppID（Volume7）的六條規則、stale 0，BFE dependency 存在。**這是 fresh startup 證據**：原 installer 的 `--uninstall` 流程會先移除舊 provider，因此不能宣稱那些舊物件是由這次 startup 重綁或清除；`reboot_acceptance_claimed=false` 也保留。後續兩次 boot 的 WFP 證據另列下方，不回寫此安裝快照。
- `installed-rebind-verification/hashes.raw.json` 的新版 994 個實際檔案大小／SHA-256 全部相符，browser 集合仍精確 791 檔且只有 `chrome.exe`。最初約 2.8 MB 的 `security.raw.json` 因 SSH 中斷而截斷，仍保留為無效失敗證據。之後已成功先寫 Windows 完整檔，再由 SCP 取回 `security-complete.raw.json`：3,114,267 bytes，SHA-256 `25cb7cc6aa546a0b4287b82818ef2118481583bfc9d4fb59e8ba39d31999171f`，長度與雜湊一致。完整 2702 個物件、browser 798 個物件的兩個 AppContainer SID RX／無寫入核對通過，control verifier exit 0，SCM Running／Auto／LocalSystem 及 BFE dependency 正確；見 `installed-rebind-verification/summary.json`。這是新版自己的完整驗證，不沿用初版結果。

先前 Windows 失聯時，使用者回覆「已關機或畫面全黑」；`14:17:35Z` 的一次 102-byte WOL 之後仍無回應，當時沒有喚醒成功的證據，也未變更電源／網路設定。使用者後續開機／喚醒後，唯讀確認實際是 `14:36:40.5Z` 的新 boot，不是同 boot 睡眠恢復；這次來源標記為外部使用者開機，並非 Root 的 shutdown 指令。舊斷線與 WOL 紀錄保留，不當成正常重新開機通過。

| WFP 啟動證據 | boot／來源 | 啟動前條件與結果 |
|---|---|---|
| `postboot-rebind-m3-cold1-verification.json` | `14:36:40.5Z`，外部使用者開機／喚醒後確認的新 boot | App／daemon／Chrome 前後皆 0、qemu 0；BFE Running／Auto，runtime service Running／Auto／LocalSystem、BFE dependency 正確；`boot_rebind_passed=true`、current 6／stale 0 |
| `postboot-rebind-m3-reb1-verification.json` | `14:45:25.5Z`，授權的受控正常重新開機指令之後 | 同樣在任何 App／daemon／Chrome 或 Prepare／手動重綁前取得；`policy_valid=true`、`observation_valid=true`、`boot_rebind_passed=true`，current 6／stale 0 |

兩組完整 state、當次 API 與 metadata 的長度／SHA-256 均已核對，六個 layer、persistent／enabled block、唯一 equal AppID blob、provider／sublayer／service ownership 相符。兩次 API 都是 Volume7，原 Volume5 的六個 key 不在；不額外宣稱這兩次都發生了新的 volume 改號或由 startup 刪除了安裝前已移除的物件。這兩份 WFP receipt 的 `network_passed=null`，不涵蓋網路／renderer／真正產品流程；後續獨立產品結果另列下方。

**受控正常重新開機的整體穩定性未通過。** `reboot-rebind-m3-request.json` 記錄 `14:45:01.4399851Z` 的正常 `shutdown.exe /r /t 0` 請求 exit 0；Event 6006 於 `14:45:04.7932368Z` 記錄停止，接著 boot 為 `14:45:25.5Z`。但 `14:45:37.0446630Z` 的新 Event 1001 回報 `0x0000003d` 與 `110126-11609-01.dmp`。`system-normal-reboot-rebind-m3.json` 雖有正常停止／啟動紀錄，`abnormal_events` 仍有 1 筆，不能判定正常重開機穩定。

| Event 1001 回報 UTC | dump | 界線 |
|---|---|---|
| `13:39:25.9266342Z` | `110126-14500-01.dmp` | 重綁修正版安裝前的舊紀錄 |
| `13:45:17.8975975Z` | `110126-11468-01.dmp` | 重綁修正版安裝前的另一筆舊紀錄 |
| `14:45:37.0446630Z` | `110126-11609-01.dmp` | 本輪受控重開機後的新回報，與前兩筆分開 |
| `14:51:32.0267452Z` | `110126-11593-01.dmp` | 後續額外 boot 的另一筆新回報，不併入受控 reb1 |

上述時間是回報事件時間，不當成已定位的核心出錯時刻。`cold1` 的系統事件另有意外關機回報；原因仍未知，不能據相同 `0x3D`、黑畫面或事件先後關係，歸因重綁、睡眠或其他元件。`system-after-rebind-smokes-m3.json` 再確認該次 boot 是 `14:51:20.5Z`，service PID 4984 於 `14:51:32.4246837Z` 啟動，並有 Event 41／6008 與 `11593` 的新回報；dump 檔案時間為 `14:51:29.9894450Z`，也不當成精確出錯時刻。這次額外 boot 的原因未確定，不能稱它是另一次 Root 正常重新開機成功。`11609`／`11593` 的私有離線 KD 唯讀分析結果另列下方，分析本身未修改驅動，尚無已確認原因。

### 私有 NDIS 診斷與驅動來源驗證

私有證據位於 `kernel-debugger-analysis-m3/3f98bbda9e5449fca188131ff84afcf6/offline-and-ndis/`。`ndis-dia-validation.json` 記錄 Microsoft 簽章的 DIA 對映像要求的 GUID `ABFCE318-F738-78A7-0162-8E26ED839EBC`／PE age 1 執行 `loadAndValidateDataFromPdb`，回傳 `S_OK`，未忽略 mismatch；NDIS PDB SHA-256 為 `3f71d295b88fb8c8a696f1ec4cf701e20958cd46dd90c3417341a73102892560`。兩份 `analysis/kd-*-ndis-symbols-calls` 記錄都確認下列前段呼叫鏈：

```text
ndis!NdisRequestPoll+0x9
  -> ixw+0x428aa -> ixw+0x3f71e -> ixw+0x2b99
  -> ndis!ndisMiniportMessageIsr+0xa4
  -> nt!KiInterruptMessageDispatch+0x11
  -> nt!KiCallInterruptServiceRoutine+0xed
  -> nt!KiInterruptSubDispatch+0x73 -> nt!KiInterruptDispatch+0x3c
```

兩份 fault context 的 RCX／RDX 都為 0，fault 指令為 `mov rax,[rcx+58h]`，反組譯顯示位址 `0x58`；但 EXR 同時記錄 `0xc0000005`、read `FFFFFFFFFFFFFFFF`。這項差異照原始證據保留，未證明其原因，也不直接當成已確定的 null-pointer 根因。後續 NT 精確 PDB 也已完成：GUID `29542158-DC36-B6D4-1D7F-2DD8CB7CE68A`／PE age 1、SHA-256 `c9521a2a2a98793e7165a053be53c3eb425d5379655b72146b24ab638fc5fa51`，跨主機大小／雜湊及 Microsoft DIA `S_OK` 均一致，strict KD 載入 NT／NDIS，手動 `.exr`／`.cxr`／`kv` 證明相同前九個 ISR frames。ixw 官方 public symbol 查詢仍為 404，只使用匹配的舊 `1.2.43.0` 映像 offset，沒有拿新驅動映像分析舊 dump。

兩份被中斷的工作不同：`11609` 為記憶體頁面／cached subsection 清理，`11593` 為建立核心執行緒；不能用先前最近 export 名稱推論睡眠／休眠。現有 SDK 的 `!analyze -v` 沒有產出自動分析報告，KD exit 0 不計為自動分析成功。最終私有 `final-public-symbols/analysis-summary.json` SHA-256 為 `3923cb256361bda38b3cdc910107dc8cb77b50efab0bc3ffc1227d273044d205`；精確符號確認了出錯呼叫路徑，尚未證明起因是重綁、NDIS、Intel 驅動或其他元件。原始 dump 保持不變、留在 Windows 私有位置，未傳出。

Intel 31.3 套件在安裝前的準備與驗證記錄保留於 `e610-driver-candidate-31.3/`：

- `package-receipt-v2.json` 核對官方 SHA-512 通過；ZIP 為 40,693,420 bytes，SHA-256 `a37d947825012859eb30a8a2d9f5f9fd5e5fa3b1dbe2df75272af8aae44b8ccb`。選定 `PROXGB/Winx64/W11` 的 INF／SYS／CAT／DLL 四檔，SCP 至 Windows 私有 tools 後逐檔雜湊一致；SYS／CAT／DLL 的 Authenticode 均為 Valid。
- 候選 ixw 為 `1.9.74.0`（2026-09-17），準備快照中的兩個 E610-XT2 埠當時仍為 `1.2.43.0`。INF 精確包含 `PCI\VEN_8086&DEV_57B0&SUBSYS_00028086`，適用 OS section 相符；已驗簽、既有的 Microsoft SDK SignTool 用 `/kp /c` 核對 INF／SYS／DLL 三個 catalog 成員，exit 0、零警告／錯誤，見 `windows-signature-verification.json`、`signtool-catalog-verification.json`。先前 `Test-FileCatalog` 未能開啟此 catalog，不計為成員驗證通過。
- `reviewable-driver-update-proposal.json` 保留尚未安裝／授權前的提案快照，原驅動四檔也已保留並核對雜湊。使用者之後明確授權只更新兩個 E610 埠的 Windows 驅動並正常重開一次，實際結果見下方 nic1；NVM 版本及 OEM 核可的 driver／NVM 搭配仍未知，不能宣稱驅動更新永久修正了故障。

### 重綁修正後的真正產品與 Chrome 驗收（驅動更新前）

後續已登入並恢復新版 App，Limited 的 App PID 3352、prod daemon PID 26964；`demo`、代理與 CM auth active 保留。`real-daemon-rebind-browser-probe.log` 記錄實際 daemon 的 open Running → close Stopped、cleanup true，前後 VM／session 均為 0；`post-rebind-final-inspect.log` 再確認原狀態與 browser Stopped／無 unavailable。這是新的產品入口證據，不以直接 `launch_bundle` smoke 取代。

兩項新 smoke 的資料夾名稱雖帶 `-reb1`，**實際在 `14:51:20.5Z` 的額外 boot 之後執行**，不能說它們緊接 `14:45:25.5Z` 的同一個受控 boot。`bits-after-rebind-smokes.json` 與後續系統快照的 boot 一致；兩段擷取及 renderer 時間如下核對，WFP 的 cold1／reb1 證據仍屬前述各自的 boot。

| 新版 smoke 證據目錄 | 實際擷取 UTC（2026-11-01） | 執行／關閉／程序 |
|---|---|---|
| `runtime-open-6b088c33-reb1` | `14:55:22.7999509Z`–`14:55:55.6149114Z` | Rust 1 passed、driver exit 0／passed；Normal 關閉與 cleanup 通過，17 個 ETW 完整 lifecycle |
| `runtime-offline-6b088c33-reb1` | `14:56:43.1128331Z`–`14:57:16.7626088Z` | Rust 1 passed、driver exit 0／passed；Normal 關閉與 cleanup 通過，17 個 ETW 完整 lifecycle |

已獨立重算兩份 `network-analysis`，報告均 exit 0，與保存結果逐欄相同：`observation_valid=true`、`network_passed=true`、EventsLost／BuffersLost 為 0，各自 DNS positive control 通過。兩次核心 direct send、receive、connection attempt、mDNS、Chrome DNS／服務代查與 WFP drop 均為 0，沒有觀察到 WPAD；不要求主機其他 DNS 為零，也不宣稱線路封包驗證（`wire_transmission_verified=false`）。兩次各 11 個 renderer 都是 integrity RID 0、low integrity 與 restricted token，`is_app_container=false` 如實保留；renderer PID 對應 ETW 程序，native creation time 與 driver 的 CreationDate 身分相符，所有 renderer 與 smoke 時間都在各自擷取範圍內。

| 目錄內的 acceptance `.tar` | bytes | SHA-256 |
|---|---|---|
| `runtime-open-6b088c33-reb1` | 76,511,232 | `242b79f8bd1c4c6c82b2ad4ea99e889263e303ff4a67c6cf6cbbd333044f6bf6` |
| `runtime-offline-6b088c33-reb1` | 69,363,200 | `66e930c0a025cad16ef578adcf84fc1281b90c7498d87cb0746870dd253db19a` |

兩個 archive 的大小／雜湊均與 result 及總摘要一致；archive 內的 smoke receipt、sandbox、Rust log、window JPEG、capture receipt 五個關鍵檔案也與解開後的證據逐檔相同。兩張 1890×2024 自有 HWND 完整截圖均無 `Action required`，open 正常顯示測試頁，這次 offline 顯示 `DNS_PROBE_FINISHED_NO_INTERNET`；它不同於前一輪的 `ERR_NO_SUPPORTED_PROXIES`，不將錯誤頁文字當成直接 DNS 證據。額外 New Tab 仍保留於 M4，未改動；smoke 未複製既有帳號 profile，也沒有自動登入 Claude。

BITS 在 `14:54:43.0329185Z` 與 `14:57:54.3161266Z` 均為 0，時間涵蓋兩段擷取，最後 core 殘留為 0。總摘要為 `browser-acceptance-after-rebind.json`：產品執行、網路觀測、renderer 與 cleanup gates 已通過，`milestone_completed=false`、`controlled_normal_reboot_stability_passed=false` 仍保留。產品通過不消除 `0x3D`／額外 boot 的穩定性失敗，系統事件與 dump 繼續保留。

### E610 驅動更新後的本輪 M3 驗收（nic1）

使用者另行授權只更新兩個 E610 埠的 Windows 驅動並正常重開一次。PnPUtil exit 0、發佈為 `oem49.inf`；立即查詢曾仍顯示舊 WMI 版本的診斷照常保留，重開後 `Win32_PnPSignedDriver` 與 `MSFT_NetAdapter` 均證明兩埠為 ixw `1.9.74.0`，不以單一安裝 exit code 代替生效證據，未強制選取驅動。沒有更新 NVM／BIOS、手動變更 NIC 進階／電源設定或放寬系統防護；Windows 驅動安裝本身的設定由 PnP 管理。

唯一授權的 `shutdown.exe /r /t 0` 請求為 `15:25:50.6811459Z`、exit 0、無 Force，新 boot 為 `15:26:13.5Z`。`postboot-rebind-m3-nic1-{state.xml,appid.json,metadata.json,verification.json}` 在任何 App／daemon／Chrome 前取得，前後程序與 qemu 均為 0；同版唯讀 verifier 重算 exit 0、結果與保存 JSON 完全相同。六層 persistent／enabled block 精確匹配當次完整 Volume7 AppID blob，provider／sublayer／service ownership 正確，current 6／stale 0、原 Volume5 六個 key 不存在；SCM 與 BFE dependency 正確。這份 WFP receipt 仍是 `network_passed=null`，後續網路結果另行驗證。

`installed-control-after-e610-m3.json` 的四個 pinned 檔案雜湊一致、唯讀 verifier exit 0；這不是另一次完整 994 檔／ACL 掃描。Limited App PID 5860、真正 prod daemon PID 15568 恢復，`demo`、代理與 auth active 保留；`real-daemon-e610-browser-probe.log` 記錄 Running → Stopped、cleanup true，VM／session 前後均為 0。WFP、真正產品流程與下列兩項 smoke 都屬於同一個 `15:26:13.5Z` boot。

| nic1 證據目錄 | 擷取 UTC（2026-11-01） | 執行與沙盒 |
|---|---|---|
| `runtime-open-6b088c33-nic1` | `15:30:30.2770916Z`–`15:31:03.7822547Z` | Rust 1 passed、真正 driver exit 0；Normal／cleanup 通過，17 個完整 ETW lifecycle、11 個 renderer |
| `runtime-offline-6b088c33-nic1` | `15:31:37.5014018Z`–`15:32:10.9283231Z` | Rust 1 passed、真正 driver exit 0；Normal／cleanup 通過，17 個完整 ETW lifecycle、11 個 renderer |

兩份網路報告獨立重算 exit 0，逐欄等於保存結果：`observation_valid=true`、`network_passed=true`、EventsLost／BuffersLost 0，當次 DNS positive control 各自通過。核心 direct send／receive／connection attempt／mDNS／Chrome DNS／服務代查及 WFP drop 都為 0，`wire_transmission_verified=false` 保留。每輪 11 個 renderer 的 PID／建立時間均對應 driver 與 ETW，全部 RID 0、low integrity／restricted token，`is_app_container=false`；所有程序生命週期與 smoke／renderer 時間均在各自擷取內。

**OPEN 的主機 WPAD 不為零。** `wpad` 6 筆、`wpad.lan` 7 筆是 DNS provider 事件，不是 13 次獨立 API 查詢或 13 個線路封包：3006／3008 header PID 均為 19940，其餘 11 筆由 header PID 2340 發出，ClientPID 全為 19940。兩端快照將 PID 19940 識別為 `D:\Thunder\Program\Thunder.exe`、建立時間 `15:28:05.0183640Z`；PID 2340 為 `svchost.exe`、建立時間 `15:26:22.8062390Z`，前後身分相同，完整 ETW 沒有這兩個 PID 的 start／stop 或重用紀錄。這些 PID 與 CM App 5860、daemon 15568、broker 5040 及測試 Chrome 均不同。

WPAD 發生於 `15:31:01.2325677Z`–`15:31:01.2335292Z`，晚於最後一個 Chrome 退出 `15:30:53.0106104Z` 約 8.22 秒，也晚於 smoke 完成約 7.92 秒。可證明此段 DNS 直接呼叫者／代查 ClientPID 為 Thunder，沒有將全主機事件歸零，也不把它算成 Chrome／代查流量；擷取沒有重建所有跨程序 IPC 因果。OFFLINE 沒有觀察到 WPAD。

| nic1 acceptance `.tar` 所在目錄 | bytes | SHA-256 |
|---|---|---|
| `runtime-open-6b088c33-nic1` | 74,490,368 | `19cd1d74cb24fea1b7250a6c0b74c6fc9ac1b1212ef18ee05b7c0b55e52ca66c` |
| `runtime-offline-6b088c33-nic1` | 69,816,832 | `72a1acc38076de4c36981de289f3fc2f4c20b0984f4552cc45b976d6c6859f74` |

兩個 archive 均核對大小／SHA-256，內部全部 27 個一般檔案與本地證據逐檔相同，包含 smoke／sandbox／Rust log／window／capture 五個關鍵檔案。兩張截圖保留完整自有視窗，擷取來源為 1890×2024、保存 JPEG 為 933×1000；目視均無 `Action required`，open 正常顯示 `cm-smoke-two.example`，offline 為 `DNS_PROBE_FINISHED_NO_INTERNET`，額外 New Tab 留待 M4。私有獨立核對結果為 `network-wpad-attribution-nic1-independent.json`（22,693 bytes，SHA-256 `95ad62c56a540873f124d27add91332cf800e5af9b9d26d99e19e06087abc31a`），保留逐事件 WPAD、程序身分與 22 個來源雜湊。

BITS 在 `15:29:53.1405369Z`／`15:32:55.5803013Z` 均為 0，最後核心殘留為 0、兩個 capture 已停止。`system-after-e610-smokes-events-v2.json` 掃描 2048 筆 System 紀錄、最舊至 10 月 26 日，覆蓋 `15:22:00Z`–`15:34:14.8117367Z`；當次 boot 的 Event 12 正控制、1074 → 6006 → 13 → 12 → 6005 均存在，區間無新增 41／1001／6008，未見新 dump。先前 StartTime query 回空陣列卻漏掉已知 boot，不能當事件不存在證據；原始紀錄保留，由 v2 取代。

`e610-final-health.json` 將同 boot 的有效事件觀測延伸至 `15:40:51.7730761Z`，仍有 2048 筆查詢覆蓋、相同 boot RecordId 正控制與完整正常停止／啟動順序，新增 41／1001／6008 及 dump 均為 0。兩埠仍為 `1.9.74.0`／`oem49.inf`，service 5040 Running／Auto／LocalSystem，Chrome／capture／BITS／qemu 均為 0；本輪自有驅動排程已移除，證據檔與驅動套件保留。`post-e610-final-inspect.log` 另確認原 App 5860／prod daemon 15568、`demo`／proxy／auth active、VM 0／session 0、browser Stopped；inspect 本身沒有再次要求開啟。

本輪安裝／ACL、啟動 WFP、授權的正常重開機觀測、真正產品流程、兩項 smoke／擷取、renderer 與 cleanup 接受標準均已通過，摘要為 `e610-acceptance-results.json` 及公開 hardening receipt。這是單次正常重開機與上述有限區間，不宣稱 `0x3D` 永久解決、長期穩定性或原始故障因果；舊負面結果維持原值。

### 後續工作與驗證限制

1. M4 下一步待使用者選擇：額外 New Tab、產品整合、帳號語言／時區／定位及兩帳號指紋驗證仍分開處理；真實 Claude 登入由使用者操作，目前尚未驗證。
2. 獨立 BFE hot restart 保留遭 OS 拒絕的結果，不宣稱它已完成；本輪採使用者接受的完整重開機替代驗證。根因、NVM／OEM 搭配與長期穩定性仍未知，不擅自追加重開機、韌體更新或防護設定變更。
3. 保留的原生 API、WebAuthn／SSO／通知／匯入 UI、file URL、crash／WER 尚未逐項實機驗證；M5 的正式發布／解除安裝仍分開保留。安裝程式未加 Authenticode，後續 patch 改動須重新建置驗證。

## 架構

### 核心

- 版本與 Mac 相同；WebRTC 沿用 Mac 已核准的官方原始碼封存檔（`archive-lock.json`），避開測試機以 Git 抓取時的 TLS 錯誤。
- GN 正式設定與 Mac 相同（`cm_browser_gate_build=false`、release、`symbol_level=0`），`target_os="win"`、`target_cpu="x64"`。先沿用 component build 減少兩平台差異；第一次打包後量測安裝檔大小，太大再評估改為 monolithic。
- 建置腳本：`build/apply_patches.py`、`build/run.py` 與 `product_patch.py` 已依 `--platform macos-arm64|windows-x64` 選擇路徑及工具；沿用 `scripts/browser/windows-build/` 的工具鏈準備與 `space_guard.py` 空間上限。
- Patch：共用產品層由 `product_layers.py` 套用，Mac 的受控啟動／Seatbelt 留在最後的 `macos_spawn_patch.py`。Windows 層已加入 `system_permission_settings_win`、語系 fallback、WebRTC UDP 拒絕、named-pipe 控制寫入及上述主機隔離保護；M2 的 pipe 啟動結果與 M3 新核心的驗收分開記錄。
- Cookie 加密使用 Chromium 的 DPAPI `os_crypt`，不需要 Mac 的 `HOME` 安排。

### 啟動與程序控制

- daemon（在使用者的互動工作階段）以 `CreateProcessW` + `STARTUPINFOEX` 啟動 `browser\chrome.exe`：先暫停建立，放進 kill-on-close 的 job object（`cm-platform/src/windows/jobs.rs`），再繼續執行；`PROC_THREAD_ATTRIBUTE_HANDLE_LIST` 只傳控制與網路兩條 pipe。
- helper 交給 Chromium 原生沙盒啟動；本輪兩項 smoke 各有 11 個 renderer 的低完整性／受限 token 實證，GPU token 不在這次 renderer probe 的通過範圍內。Windows 不需要 Mac 的 helper 代啟動通道，也沒有 Seatbelt 啟動器；helper 都是同一個 `chrome.exe`，同一組 AppID 規則涵蓋全部程序。
- 控制通道、`configure` 框架、`ready` 事件、正常關閉（先 `close` 讓 Cookie 寫完，逾時再 `TerminateProcess`／關閉 job）沿用 Mac 協定。
- profile `instances\<uuid>\browser\` 使用只有擁有者可存取的 DACL（`cm-platform/src/windows/security.rs`）。

### 網路隔離

- `cm-runtime-service`（SYSTEM）收到 `PrepareBrowser` 後，從簽章清單取得固定的 `browser/chrome.exe`，安裝或核對六層持久 WFP block（IPv4／IPv6 connect、accept、listen），只有 AppID 條件、沒有允許規則。沿用 Linux VM 的自有規則管理；解除安裝程式碼會移除自有 provider，實際解除安裝仍待驗證。
- AppID 是路徑，所以核心必須位於安裝資料夾內並受既有的安裝 ACL 保護（`install-acl.ps1`）。
- daemon 每次啟動前驗證 manifest，透過 `PrepareBrowser` 要求服務建立／核對核心的規則；沒有 `BrowserIsolated` 回覆就回報 `IsolationUnavailable`。
- 瀏覽器的 DNS 與 TCP 都經網路 pipe 交給已支援 Windows named pipe 的 `broker::serve_endpoint`，再經帳號的 `cm-netstack` 與代理連線；TLS 仍在 Chromium 內完成。
- 要特別驗證的漏洞：Windows DNS Client 服務代查（不屬於 `chrome.exe` 的 AppID）、WPAD／系統代理自動偵測、憑證撤銷查詢、WebRTC、IPv6。

### 完整性與打包

- 核心已接入既有 Ed25519 簽章執行環境清單（`scripts/windows/package.py --browser`、`cm-runtime-service` 的 `Role::Browser`），沿用 Windows 安裝檔已有的驗證方式，不另做 Authenticode；本輪測試安裝已完成且 994 個成員核對通過，不等於正式發布／解除安裝驗收。
- daemon 啟動前比對檔案集合、大小與 SHA-256（移植 `native/bundle.rs`：檔案 ID 取代 inode，DACL 取代權限位元，拒絕 reparse point）。
- 測試安裝檔以 `build_windows_test.sh <新名稱> <核心目錄>` 帶入封裝核心；正式 `release.sh` 與解除安裝驗收仍屬里程碑 5，發布前每個版本都須另外取得使用者明確同意。

### daemon 程式碼

- `browser/mod.rs` 已開放 Windows 的 broker，實作位於 `native_windows/`（session、bundle 與 smoke）；Mac 專屬的 spawn 代理與 Seatbelt 不移植。
- Windows `availability()` 已接入 manifest 與服務隔離檢查；直接測試 `launch_bundle()` 的 smoke 不經這個產品入口，因此不能用 smoke 替代真正 daemon 的 `PrepareBrowser` 驗證。

## 第二階段：Windows 專屬指紋

- 字型：DirectWrite（`dwrite_font_proxy`）的來源檢查，只允許 `C:\Windows\Fonts`，排除使用者安裝的字型，對應 Mac 的 `account_font_source_mac.mm`。
- WebGL／WebGPU：ANGLE-D3D11 與 Dawn-D3D12 的公開能力和讀回固定差異。
- 媒體：Media Foundation／WASAPI 的虛擬相機、麥克風與輸出裝置。
- 語音：SAPI／OneCore 的帳號固定別名。

## 里程碑與驗證

每一步都要有可執行的檢查，未通過就不宣稱完成；本輪 M3 的通過依據是上述完整 nic1 證據，部分打包程式碼或單一欄位不能代替 M3／M5 實機驗收。

| 里程碑 | 內容 | 完成標準 |
|---|---|---|
| 1. 核心可建置 | 鎖定 156、通用 patch driver、Windows 專屬 patch、正式 GN 設定 | `ninja chrome` 完成；network／bootstrap／fingerprint 原生 gtest 全過；`ninja -n chrome` 沒有待辦 |
| 2. 能啟動 | daemon 端 Windows session、pipe、job、bundle 檢查 | 在互動工作階段開出視窗、`ready` 握手成功、正常關閉後所有程序結束、profile 以 `Normal` 退出；`cargo xwin clippy -D warnings` 與單元測試通過 |
| 3. 只走代理 | 服務安裝 WFP 規則、daemon 檢查、broker 走 named pipe | 擷取具完整程序歸屬、零遺失與同次 DNS control，未觀察到 `chrome.exe` 直接網路、DNS／代查、UDP 或 IPv6；WFP drop 另列為嘗試。拔掉代理時連不出去，renderer token 有實機證據；BFE 重新建立及重開機後，規則仍須匹配目前核心，不能只剩舊 AppID 物件；授權正常重開機的有效事件觀測區間內無新增關機異常 |
| 4. 產品整合 | 帳號列表入口、登入連結、語言／時區／定位、基本指紋 | 兩個測試帳號的 Canvas／Audio 讀值不同、重開後相同；網站讀到的語言、時區、定位與帳號一致；使用者在 Windows 實測登入 Claude |
| 5. 打包 | 執行環境清單、安裝程式、`release.sh` | 安裝到 `D:\Claude Manager` 後清單驗證通過、規則存在、瀏覽器可開；解除安裝後規則與檔案移除 |
| 6. 第二階段 | 字型、WebGL／WebGPU、媒體、語音 | 與 Mac 相同的指紋驗證項目在 Windows 通過 |

## 授權與操作界線

- 已同意在測試機加入防火牆規則、開測試瀏覽器視窗；後續也已明確同意停止／更新 Windows App 與 daemon、備份資料及獨占既有 `demo` 帳號做本輪產品流程。這些授權已用於上述安裝及實測，不擴及其他帳號或 Mac。
- 本次標準 BFE 停啟嘗試與正常重新開機已明確獲准；使用者也接受以完整重開機驗證，取代遭 OS 保護拒絕的獨立 BFE hot restart。該次停止失敗與重新開機的負面匹配結果均保留；沒有另外停止相依服務、強制操作或變更服務保護。使用者已選定 service 啟動重綁與失效自有規則清理，並授權更新服務及再次正常重新開機驗證。
- E610 驗證另有明確授權，已只更新兩個埠的 Windows 驅動並正常重開一次；不將這次授權延伸為後續重開機、NVM／BIOS 或系統設定變更的同意。
- 登入 Claude 的實測由使用者操作。
- 自動測試不造訪 Claude 官網，不對 Mac 桌面產生滑鼠／鍵盤輸入；Windows 也只觀察自己開的測試視窗，不點擊、打字或切換焦點。
- 保留既有檔案與失敗證據，不自動刪除核心來源或測試資料；不 commit、push 或發布。正式發布須依 `docs/release.md` 對該版本取得專案負責人同意，私鑰不得複製或輸出。

## 風險

- 空間：里程碑 1 完成後 D: 還有 126 GB；完整建置約 12 小時，期間測試機會很忙，所以 patch 要盡量一次改完。
- 外部程式：本輪新版核心已有兩段有效網路／服務代查擷取，不能概括所有主機行為；原生 crash／WER、主機整合與保留的原生對話框仍須各自對應實機證據。
- AppID 以路徑為準：安裝資料夾權限若被放寬，規則就可能被繞過，所以檢查要涵蓋 ACL。
- 舊 cold1／reb1／額外 boot 的 `0x3D` 失敗照常保留；驅動更新後 nic1 的單次正常重開機與本輪 M3 接受標準通過，根因與長期穩定性仍未知，不能宣稱永久解決。
- Chromium 安全更新：兩平台同版本，升級時兩邊一起重建、重驗。

## 後續內建 Chrome DevTools MCP（2026-11-01）

此功能另行增加共用的私有 CDP 控制通道，不能沿用上方舊 M3 套件的驗收結論。帳號仍使用原有代理與 profile；清單出廠可見、逐帳號預設關閉，不必自行安裝 Node／npm 套件或一般 Chrome。

- 新 Windows 核心合併 patch 為 `1667b231dbc831790caa13260b0083418d326d9ccbb3f145ca465287a67feb53`，正式原生編譯及 bootstrap 22／fingerprint 45／network 27，共 94 項測試通過；core manifest 為 `986c5d05df03a66f316842cc9aff58c8992480c1e6da8d2516f33ee239c8b25a`，`gate_build=false`、`devtools_ipc=1`。
- Node 22.23.1／官方 MCP 1.12.0 已用真正私有通道完成兩個全新測試：同 profile 的雙連線明確分頁編號操作、獨立取消，以及不同帳號 profile 的分頁清單分離／外來 target 查詢與附加雙向拒絕。DOM、快照與四張 PNG 的各自 nonce 均已核對，Node EOF 為 0、profile 正常關閉、測試來源程序最後為 0。
- 證據為 `target/mcp-native-fixtures/native-acceptance-8555fd5cf212473c82e1d659ddb38e2c/summary.json`；74 份原始檔案皆由 Limited owner 計算 SHA 後逐份核對。失敗前的 KnownFolder、回傳格式、必填分頁編號及啟動初始化紀錄也保留，沒有以略過或合成 CDP 代替通過。
- 上述獨立核心案例的 `windows_wfp_verified=false`、`network_isolation_tested=false` 保持原值，不能當作已安裝產品或網路隔離的驗收。
- 2026-11-02 另經明確同意安裝 `06910168…` 私有測試包；原 App／daemon／demo VM 均正常停止，2,477 檔的完整程式與 DB／auth 備份逐 SHA 及 SQLite `quick_check` 通過。歷史 `cmrx` 樹原地與備份均保留，未變更 `LongPathsEnabled`；安裝及正式服務驗證成功，App 前後六條 current-AppID persistent block 規則均通過。
- 真 demo Linux VM 經正式 daemon／Node／帳號瀏覽器的停用拒絕、nonce 頁面／快照／PNG 與活動撤權均實測通過；僅撤除本次新 share ID，原 MCP false、VM running、sessions 0、browser stopped 已復原。`browser-network-report.json`／`node-network-report.json` 包含 17／1 個完整程序生命週期，EventsLost／BuffersLost 均 0、DNS 正向控制成立，direct send／DNS／mDNS 均未觀察到；不是線上封包證明，沒有新增 Node WFP 規則，也沒有另做 reboot／BFE 測試。原始收據在 `target/mcp-native-fixtures/native-acceptance-8555fd5cf212473c82e1d659ddb38e2c/installed-product-preparation-53ccb17fa48c496f8ae5a9a539066b65/execution-0105abac3b064ec59f9a15e2cf4d68ae/`。
- Mac production core 的七組原生測試 174 項與最終 App 內兩項真實 MCP 功能案例均通過；manifest `9bb11274…`、實際 Mac combined patch `9ef988bb…`，不與 Windows patch 混用。未替換原 Mac App，也未將獨立案例記為 Mac 已安裝 daemon／VM 驗收；兩平台公開發布均尚未進行。

### 2026-11-02 安裝後服務中止與恢復

完整 MCP 驗收完成後，系統在 10:27 UTC 記錄 commit 幾乎達上限（92.23 / 92.33 GB），主要占用者是先前 SSH 診斷遺留的 PowerShell；該程序隨後曾占約 73 GB。10:28 UTC 特權服務中止，造成 QEMU control channel closed 與後續私有 pipe 不存在。OOM 是高度可能觸發原因，未取得服務精確崩潰堆疊，不能宣稱已證實失敗指令。

所有核身守衛均未送出終止訊號：原診斷程序在原生工具開啟 held process handle 前已消失，commit 已降回約 25%。核對原服務映像及 manifests 後正常啟動服務；六條 current-AppID persistent WFP 規則、demo 真實 Linux printf 工作階段、五輪共約 84 秒的健康觀察均通過。最後約 32% commit，無本次 CLI／Node／task 殘留，暫時 share 已撤銷、原 fixture marker 的 file ID／建立時間／SHA 已復原；沒有變更 BFE、防護、頁面檔或驅動。

第一次恢復啟動撞到原本 60 秒 deadline，後一次約 55 秒成功；這不是反覆冷啟動穩定性證明。證據：`target/mcp-native-fixtures/windows-service-diagnosis-20261102T103144Z-fa44c33ad765/incident-recovery-summary.json`（SHA `f38efbd2d258f96b2c844d11e78d00728059eceeb7dc76021cd57e37e5aae3b1`），原先完整 MCP／ETW 驗收證據未修改。

之後 Mac 揭露的同字首共用目錄問題已另外修正，來源 Node 釘點亦升至 22.23.4；上述 Windows 已安裝 `06910168...` 套件仍為原本的 Node 22.23.1。本段恢復紀錄不代表新 Node／目錄驗證變更已在 Windows 安裝驗收。


### 2026-11-02 Windows 介面未回應

使用者後續確認是整個 CM 視窗無法拖曳或操作。實機 13:04 UTC 的一般滑鼠點擊沒有切換總覽，前後導航截圖逐位元相同；13:05 UTC 正常退出快捷鍵送達後等候 20 秒，原 App 仍未結束。原生視窗的 `WM_NULL` 約 8 ms 回應、`IsHungAppWindow=false`，WebView2 renderer 也仍存在；這些程序存活資訊不等於介面可操作，整頁無回應的根因尚未確認。

當時 daemon 回報 demo 為 stopped、sessions 0、沒有 QEMU；11:36 UTC 是閒置 30 分鐘的正常停止，沒有新的啟動失敗。不要把畫面保留的 failed 狀態當成新一輪 BootTimeout 或特權服務失聯。舊安裝 `06910168...` 的正式 manifest 綁定 App SHA `884e0e0033d0b9f794a70b716d4447bd60901f8c61a97225fa1969658924b68f`；較早 build.json 的 `4261...` 不是該安裝包的 App，錯誤守衛拒絕紀錄亦保留。

已修正獨立重現的介面同步缺陷：事件 consumer 例外不再阻斷 Tauri Channel 後續訊息；訂閱可恢復且持續失敗不循環重訂閱；較舊的初始連線回覆及 instance.list 回覆不能覆蓋新事件。完整前端 Biome／兩組 TypeScript／438 項測試通過，另有 9 項打包測試與 Windows production cross-build 通過；這些不是整頁凍結根因的證明。

修復包 `target/windows-interface-recovery-20261102/Claude-Manager-0.1.14-windows-x64-setup-interface-recovery-20261102.exe` 為 509,555,402 bytes，SHA `376613f86d360347e3b82e60a60e233a71b53238f5c0cee4835534825baf2a50`，完整執行環境清單 `8235efe62b393f4b2866704fbb08ade428c4c5c328f07731ef5bffe7b04c7ddb` 已依既有公開金鑰驗證。App／daemon／三個 MCP adapter 與 Node 22.23.4 更新，CLI／hostctl／特權服務／核心保持同一份位元內容。當前準備與驗證收據為 `target/windows-interface-recovery-20261102/installer-verification.json`；實機安裝、指標拖曳、一般按鈕、真實 guest MCP 與正常重啟驗收仍須以後續收據為準，未公開發布。

這次介面修復允許操作已核對的 CM 自身視窗；一般退出失敗後，只有在精準程序身分、demo 停止且 sessions 0、無 QEMU、畫面無未儲存表單皆成立時，才處理卡住的 GUI。此範圍不涵蓋其他程式、帳號、驅動、BFE、系統設定或 Mac 工作。

### 2026-11-02 介面恢復包的實機驗證

`376613f8…` 已安裝至既有 `D:\Claude Manager`，安裝程式 exit 0；更新前的私有備份共 2,863 檔、2,363,612,505 bytes，資料庫在安裝前後逐位元組相同。實際一般滑鼠可切換帳號，視窗可拖曳並拖回；只有測試自己的 Shell 分頁，在確認 `xterm-helper-textarea` 取得焦點後，真實鍵盤輸入的 nonce 由 Linux 檔案讀回相符，Shell 正常退出。四次明確從介面啟動皆達 Linux ready，耗時約 54.0、51.9、47.4、48.6 秒；正常停止的狀態與 QEMU 消失另行核對，沒有強制結束 VM。

新 Node 22.23.4／官方 MCP 1.12.0 透過真 demo Linux、已安裝 daemon 與帳號瀏覽器完成 initialize、32 個工具與 `list_pages`，bridge／CLI 均 exit 0、stderr 0。此項沒有造訪頁面或讀取頁面內容；測試後 MCP 原開關 false、VM running、sessions 0、browser stopped 已復原。這一輪只有同 boot 啟動前六條 WFP 的核對，沒有重做 ETW、BFE 或重新開機驗收，不以先前擷取替代新版 Node 的完整網路生命週期證據。

額外發現選單開啟新分頁後會把鍵盤焦點還給「更多動作」。第一個輸入 fixture 沒檢查終端焦點，誤觸發正常 Restart；日誌為 `Graceful / Requested / GuestStopped`，不是崩潰，失敗收據保留。更正後的真實輸入驗證通過；產品的一次性分頁聚焦修正已另備妥來源，尚未包含在此安裝包。整頁凍結的精確根因仍未確認，截圖貼上與本機網站功能也尚未安裝；本節不宣稱它們已完成。

證據索引：`target/windows-interface-recovery-20261102/runtime-recovery-summary.json`。索引亦更正 `own-shell-input-diagnosis` 收據沿用的固定 `qemu_count=0`：該欄不是實際量測，禁止用作 VM 證據，原始收據不回寫；VM 狀態依既有 daemon inspector 與正常啟停的實際程序查詢判定。

### 2026-11-04 Windows 對等驗收

核心：Chromium 156.0.8078.48，combined `089a71e34c3fb31083a9a3a3b26a09656feb797ab6a8d7639edd6e2dd50ee2af`，manifest `6b349ad993c22957465906bec169176dc7d2db289eb59497a8efcd37f8b98c8a`，162 項原生 gtest 通過。驗收紀錄在 `target/windows-parity-20261103/acceptance/evidence/`，通過條件在 `target/windows-parity-20261103/CLAUDE-ACCEPTANCE.md`。

**字型**：受管模式下，依帳號種子固定隱藏 17 個可選字型家族中約一半；字元備援不遮罩，所以各語言文字仍有字形。字型檔只接受 `%WINDIR%\Fonts`，使用者自行安裝的字型一律看不到。主要控管在 `FontDataServiceImpl`，CSS `local()` 由 `DWriteFontProxyImpl::MatchUniqueFont` 過濾。遮罩後 `fantasy` 退回 serif、`cursive` 依帳號不同；`queryLocalFonts` 尚未實測。

**瀏覽器加密與帳號副本**：version 1 帳號不建立機器金鑰，複製時移除 `os_crypt`；version 0 只經 DPAPI 讀現有金鑰。綁定這台電腦的登入（裝置綁定工作階段、通行金鑰、綁定的瀏覽器登入權杖、v20 Cookie）搬不走，副本直接略過，並在匯出結果列出要重新登入的網站；其他位置的 v20 值仍回報 `device_bound_data`，不略過資料。寫入權限只接受使用者、SYSTEM、Administrators 與 `lpacChromeNetworkSandbox`。換金鑰的工作資料夾放在 `<資料>\bc\<4 字元>\<id>\browser`，路徑不比帳號本身的 `<資料>\instances\<id>\browser` 長；核心不接受 260 字元以上的路徑，放在暫存資料夾會讓夠深的檔案回報 `unsafe_profile`。

**系統選單造成畫面停住**：單按 Alt、F10 或 Alt 加字母會讓 Windows 進入視窗選單的等待狀態，主執行緒停在選單迴圈，所有終端機輸出和介面呼叫都卡住，直到下一次點擊或按鍵；此時 `IsHungAppWindow` 仍為 false、`WM_NULL` 也有回應。`apps/desktop/src-tauri/src/system_menu.rs` 擋掉由鍵盤開啟選單的要求，只保留 Alt+空白鍵；修正後量到單按 Alt、F10 時終端機仍持續輸出，選單狀態為 0。症狀與上方 2026-11-02 的紀錄相同，但無法證明是同一事件，不宣稱該事件的根因已解決。

**資料夾鎖定造成的搬移失敗**：`cm-runtime-service` 為了防止路徑被掉包而鎖住上層資料夾，原本連寫入共用也拒絕，副作用是別的程式都無法把東西移入或在其中改名，帳號匯入也必定失敗。使用者選擇只放寬資料夾的寫入共用，資料夾仍不能被改名或刪除；細節見 `docs/windows/BUILD.md`。匯入時移動資料夾另外量到 2.5～2.8 秒的短暫占用，原因未證實（推測是防毒掃描），`rename_exclusive` 會重試最多 120 秒。

**副本開不了機**：Windows 的 Linux 管理程式每次開機都向主機出示帳號 UUID，所以副本換了新 UUID 後，開機磁碟也要跟著換。匯入時 `cm_vm::seed::rebind_copy` 只改 `user-data` 裡的 UUID，`meta-data` 不變，cloud-init 不會重新佈建；磁碟不屬於來源帳號就拒絕匯入。這個問題之前被匯入失敗蓋住，修好資料夾鎖定後才出現。

**主機網站權限**：`host.cm.localhost` 的規則原本只在帳號開啟「控制這台電腦」時生效；2026-11-19 起每個帳號都能控制這台電腦，規則存下並開啟就生效，設定畫面不再有等待權限的狀態。

**驗收結果**：合併 main 後的安裝檔 parity8（SHA-256 `6864f4ed48a34063b8d2a2cb7ccc6bfebed4cbe0fd0a16017890e0be71be07d8`）在實機全部通過：開機圖片 15 項、桌面圖片 26 項、介面與輸入 24 項、主機控制 20 項、帳號複製 38 項、指紋 68 項、本機網站 91 項（ETW 有效，chrome.exe 直連 0、DNS 0）、解除安裝與重新安裝 15 項，另有封存 61 項、本機網站單元 21 項、真實核心 4 項、資料夾鎖定 3 項。帳號複製包含其他帳號執行中匯入、副本開機、Linux 套件與設定、Cookie、localStorage、IndexedDB、快取、指紋與語系。預設位置 `C:\Program Files\Claude Manager` 的全新安裝在 parity7 驗證過，能啟動帳號並讀到瀏覽器資料。圖形聊天介面在正式版預設關閉，不在這次範圍。

**安裝位置**：靜默安裝時若沒有既有安裝，會裝到預設位置，要裝到其他位置需加 `/D=路徑`（放在參數最後）。解除安裝不會動產品以外的檔案；資料夾內若還有其他檔案，之後重新裝到同一資料夾會被拒絕並跳出錯誤視窗，靜默安裝也一樣，要先移開那些檔案。

**尚未解決**：帳號偶爾開機超過 60 秒失敗（`BootTimeout`，管理通道未就緒），目前出現三次共四次失敗：一次驗收中測試帳號連續兩次失敗，第三次約 33 秒成功；parity8 驗收又有兩次，都是背景服務重新啟動後這個帳號的第一次開機，直接重試 42 秒成功。兩次開機畫面紀錄分別只有 58 與 0 位元組，代表還卡在韌體階段，Linux 尚未開始，這解釋了 Linux 內為何沒有紀錄；正常開機到這個時間點已有大量輸出。連續 20 次重開與其餘驗收的開機都未重現，真正原因未知，加長期限不一定有幫助。收集證據的方法：以 `CM_WINDOWS_BOOT_DIAGNOSTICS=1` 啟動背景服務，失敗時會把開機畫面摘要寫入記錄檔。

**限制**：沒有第二台 Windows，帳號副本只在同一台電腦驗證，不代表跨實體機通過。無法在此測試從公開版 0.1.11 升級。未使用真實 Claude 登入，圖片傳送以假的 API 端點和測試金鑰驗證。大張截圖在 Claude Code 自己處理之後的像素未比對。匯入到資料路徑長很多的電腦時，仍可能超過 260 字元而被拒絕，訊息會顯示「備份檔已損毀」，並不準確。
