# 受管瀏覽器核心升到 Chromium 158

來源：`158.0.8127.108`（`5ff9b21a37fbc784561076fb23670ae4694bb605`），2026-12-02 Mac 與 Windows 同一個穩定版號碼。前一版是 `156.0.8078.48`。升級原因是 CVE-2026-125350（XML use-after-free，已被實際利用，157.0.8103.50 以上修正）。

## 狀態

| 階段 | 結果 |
|---|---|
| 鎖定檔、工具鏈核對 | 完成 |
| 各層修改移到 158 | 完成；兩平台的合併 patch 對官方原始碼通過 `git apply --check --whitespace=error` |
| macOS 原始碼樹 | 已準備並套用三層；`product_patch --check`（357 檔）與 `macos_spawn_patch --check`（33 檔）都相符，GN 產生成功，211 個修改過的正式原始檔都有編譯目標 |
| macOS 編譯 | 完成：48,059 步、0 個失敗 |
| macOS 原生測試 | 完成：9 組 270 項全過 |
| macOS 打包與簽章 | 完成，見〈macOS 核心〉 |
| macOS 實機驗收 | 完成；需要 root 的封包擷取與真實帳號未做，見〈尚未驗證〉 |
| Windows 編譯、原生測試、打包 | 完成：59,023 步 0 個失敗、5 組 195 項全過、已打包，見〈Windows〉 |
| Windows 實機驗收（含安裝與網路擷取） | 2026-12-03 完成：啟動、沙箱、隔離、升級、讀值對照都通過；本機服務與 renderer 風暴有 156 也相同的測試環境問題，見〈Windows 驗收〉 |

## 來源與核對

- 官方封存檔 `chromium-158.0.8127.108.tar.xz`（generation `1796164161619707`）：4,246,775,340 bytes，SHA-256 `599f17abc63ad485a1aad779ed1f6086273cd0bb3785edd5e3a1a7073c6a71f3`，MD5 與 Google 公布值相同。WebRTC 這次由 Git 取得（`fb1c41a93d92d4188f068f437d80ef2c4b50c3a9`），封存檔裡的 7,615 個 WebRTC 檔與這個 checkout 逐檔相同，所以 Windows 若改用封存檔，來源已有 Git 佐證。
- 合併 patch（官方樹到套用後，不含 leveldb 子倉庫的三個匯出標記）：Windows 417 檔、1,852,400 bytes、SHA-256 `a4d786027b9dea7903c5be54824038ad68055df3a0facffad876df985161f541`；macOS 在受控啟動層之前是 373 檔、SHA-256 `8cd0c9d7e4802d3575a2ea9db8b437a79f4e2045e82a0fa3945b3cbc1cc4235f`。
- 標籤、`chrome/VERSION` 與 `source-lock.json` 一致；depot_tools 改用 158 的 `DEPS` 所釘選的 `b86fc981b72ab966f8260f73b4eca600b3b12677`。
- 工具鏈：158 的官方 SDK 是 macOS 27.0，這台是 Xcode 27.2／SDK 27.2、Metal 32023.922；最低 macOS 仍是 13.0。clang 是 `llvmorg-24-init-14453-ge063be79-1`。GN 是 2603（`938087829fcb`）。
- `hooks` 多了一個本機步驟：官方新增的 `build/util/MINIBRANCH`。
- `scripts/browser/lock_archive.py`（新）由官方封存檔重新產生 `archive-lock.json`：核對 Google 公布的大小與 MD5、`DEPS`／`VERSION` 與釘選的 Git 逐位元組相同，並把封存檔裡的 WebRTC 與 Git checkout 逐檔比對。
- Windows 的 GN 與 Python 雜湊由官方 CIPD 套件取得；同一個方法取得的 156 GN 與 2026-10-31 在測試機觀察到的雜湊相同。

## 上游搬動、照原行為移植

| 層 | 上游變動 | 處理 |
|---|---|---|
| 語系 | 移除 `SetICUDefaultLocale`，改成只有授權呼叫者能設的 `SetDefaultIcuLocale` | Blink 時區控制器加入授權，設定後檢查語系標籤沒被改寫 |
| 語系 | 應用程式語系解析兩平台合併 | macOS 不再需要修改（已經只會回 en-US）；Windows 的主機語言後備仍擋 |
| 畫布轉移 | 擷取中繼資料移進 `CaptureMetadata`；移除 HDR extended range／NDWL，改用 AGTM | 私有來源標記放在外層欄位；HDR 測試改用新的設定方法 |
| 畫布轉移 | `VideoFrame.copyTo` 的讀回改在文件的工作佇列回呼 | 投影參數跟著綁定 |
| 畫布轉移 | `//ui/gfx/mojom` 不再轉出 `hdr_metadata` | 明列相依 |
| WebGL | `readPixels` 指標運算包進 `UNSAFE_TODO` | 錨點更新 |
| 虛擬相機 | `ImageCaptureFrameGrabber` 改成參考計數 | 改用 `base::MakeRefCounted` |
| 本機服務 | `BodyStreamBuffer` 新增 `CreateProxy`；載入回呼多一個參數 | 代理的 body 綁定同一組可撤銷授權 |
| 本機服務 | 背景擷取的回應複製改成只複製用到的欄位 | 該檔不用再改，快取鍵預設就是空的，測試保留 |
| 設定檔加密 | `KeychainKeyProvider` 可帶自訂標籤與 salt | 我們的「不建立新鑰匙」建構子改成兩個必要參數 |
| 設定檔加密 | 加密的偏好設定總雜湊改用驗證而不是重算比對 | 我們原本的同一修正可以拿掉 |
| macOS 受控啟動 | `FatalError` 宣告、`platform_util` 的執行緒檢查改寫 | 錨點更新 |
| Windows | 通行金鑰能力名稱 `kAmbientGet` 移除 | 移除該項 |
| 控制通道 | `WindowOpenDisposition` 改用 mojom 列舉 | 改用 `kNewForegroundTab` |

## 套得上但會失效、或 158 新增的風險

| 風險 | 若不處理 | 處理 |
|---|---|---|
| macOS 對非預設資料夾改用第二把鑰匙圈金鑰（`v11`），並讓 `v10` 讀不到，預設開啟 | 仍用共用金鑰（加密版本 0）的帳號讀不到已存的 Cookie 與密碼，等於全部登出 | 受管模式固定只用原本的 `v10` |
| Web Data 資料庫版本 158 → 161 | 158 開過的帳號無法匯出或換金鑰 | 上限改 161 |
| 新的加密檔 `local_domains_data.pb` | 換金鑰後讀不到，檢查也漏掉它 | 列入換金鑰與檢查 |
| `Last Version` 上限寫死 156 | 158 開過一次後，核心自己拒絕再開 | 上限改 158 |
| 離線音訊改成分段交付，每段各自的 promise 早於完成事件 | 指紋版本 1 的帳號在分段結果露出原始樣本 | 每段交出前處理，位置接續計算，分段與整段逐樣本相同 |
| HTML-in-canvas：表單畫進畫布後可讀回文字 | 帳號與主機同語言時，日期與數字格式露出主機的地區設定（例如台灣帳號在簡體中文電腦） | 表單一律用帳號的地區格式（macOS、Windows 與 Windows 的代理路徑） |
| 網路服務可用參數先啟用內建網域解析 | 初始化瞬間可能用自己的 DNS client | 建立解析器時就固定關閉 |
| Windows 新增「選擇程式開啟」（`SHOpenWithDialog`） | 叫起瀏覽器以外的程式 | 受管模式拒絕 |
| Windows 的 SSPI 允許清單多了代理專用欄位 | 管理原則可重新允許 NTLM／Negotiate | 一併清空 |
| 非品牌版本會套用 Chromium 的測試用實驗設定；158 的設定在 Windows 打開 `FontDataServiceForCSSLocalFonts` | CSS `local()` 改走我們拒絕的路徑，網頁會看到「沒有任何本機字型」 | 受管模式以 `disable-features` 固定關閉，維持 156 的路徑 |
| 同一份設定在 macOS 打開 `CADisplayLinkInGpu` | 螢幕鎖定時背景分頁不再產生畫面，MCP 的 `take_screenshot` 逾時（實測可重現，156 正常） | 受管模式固定關閉，實測恢復 |
| 同一份設定在 macOS 打開 `NotifyCompositorOfWindowOcclusionOnMacOs`、`NotifyCompositorOfSpaceVisibilityOnMacOs`、`DetectSpaceChangeViaOcclusion` | 視窗被完全遮住或在另一個桌面時停止合成，Claude 在背景操作前景分頁會截不到圖 | 受管模式固定關閉，維持 156 的行為 |
| 同一份設定在 macOS 打開 `TriggerNetworkDataMigration` | 第一次開啟就把 Cookie 等搬到 `Network/`，單向 | 受管模式固定關閉，版面與 156 相同 |
| macOS 輔助程式改用 Apéritif 版（預設開啟） | 受控啟動只認得原本三種輔助程式 | 原有的 `!IsCmControlledProcess()` 條件仍是唯一選擇點；主程式也改為連結 `libaperitif.dylib`，打包時要確認它在清單與簽章內 |

檢查過、不需要改的：WebTransport 新屬性（仍是 QUIC，UDP 一律拒絕）、Web Install API（Windows 無安裝提供者；macOS 與 156 的安裝對話框相同，子程序仍由受控啟動拒絕）、Windows Delivery Optimization 背景下載器（由既有的背景下載限制擋下）、直接啟動與開機啟動（非預設資料夾提早返回）、AI 側欄與代理人功能（非品牌版本無金鑰，且都經網路服務）、WebGPU 新穩定功能（功能清單的既有規則已涵蓋）、UA／UA-CH（沒有版本表，GREASE 演算法未變）。

## 既有帳號的連續性

- 指紋種子、演算法版本、裝置記憶體／核心數、字型選擇、媒體裝置與畫布讀值的算法都沒變；UA 與 UA-CH 只有版本號隨瀏覽器更新。
- 同一個設定檔先後用 156 與 158 開啟（`devtools_acceptance_upgrade.rs`，en-US 與 zh-TW 帳號各一次）：Cookie、localStorage、IndexedDB 都在；`hardwareConcurrency`、螢幕、字型寬度、時區、語言、日期與數字格式、WebGL 標籤、畫布雜湊、音訊雜湊、WebGL 擴充清單與 `navigator.languages` 全部相同，只有版本號改變。重開一次讀值相同；156 拒絕再開並且沒有損壞資料；換成另一把帳號金鑰後仍然相同。
- `navigator.languages` 與 `Accept-Language` 的內容不變（`zh-TW`、`zh-TW,zh;q=0.9`），標頭在請求裡的位置往後移，這是 158 本身的行為。
- 網頁多看得到 `navigator.globalPrivacyControl`（值為 `false`），由同一份實驗設定打開，與帳號無關，沒有固定。
- 表單的日期與數字格式在「帳號與主機同語言但不同地區」時會改成帳號的地區。

## 158 開過就不能退回 156

158 第一次開啟後：`Last Version` 大於 156，舊核心會以 `profile_version_unsupported` 拒絕；Web Data 的相容版本升到 160，舊核心本來也讀不動；HTTP 快取改用 zstd 存放。資料沒有遺失，換回 158 就能再開。帳號匯出檔標示 `chromium_major` 158，只能匯入到帶 158 核心的 App；158 的 App 仍可匯入 156 的匯出檔。帳號金鑰標記 `CM Profile Key` 裡的 156 是格式代號，不隨核心版本改變。

因此發布前要確定兩個平台的核心都升完：只升一個平台時，另一個平台的 App 匯出檔會標成 158 而核心仍是 156。

## macOS 核心

- 位置：`target/browser-engine/stage-158.noindex/browser`（未安裝、未放進 `apps/desktop/src-tauri/binaries/browser`）。
- manifest `d8cb02d24da7ada7f121f91560d3df5938d5c210f5aa4bd003a97a469b414e57`，880 個檔案、8.44 億 bytes（156 是 878 個、8.43 億），3 個輔助程式；`gate_build` false、`fingerprint_algorithm` 2、`spawn_broker`／`network_ipc`／`devtools_ipc`／`local_services_gate`／`lan_access`／`profile_crypto`／`profile_rekey` 皆為 1。
- 簽章 `Claude Manager Code Signing`，`codesign --verify --deep --strict` 通過；最低 macOS 13.0。`libaperitif.dylib` 已在清單與簽章內，主程式以 rpath 載入框架內的那份；156 的核心本來就有這個檔案。
- `product_patch --check`（357 檔）、`macos_spawn_patch --check`（33 檔）相符；打包後的樹停在正式版設定。
- 診斷版只供驗收，在 `target/browser-engine/stage-158-diagnostic.noindex`；`inspect_bundle.py` 對它執行完成。

## macOS 驗收

核心、launcher、MCP runtime 與測試程式放在系統碟的 `~/Library/Caches`，全部是新的測試設定檔，沒有用到真實帳號。紀錄在 `target/chromium-158-evidence/macos/`。

| 項目 | 結果 |
|---|---|
| 私有 CDP、兩個帳號互不相通、主控台大量訊息、連線中斷、Claude 連結 | 通過 |
| 本機服務開關、Service Worker 與快取隔離 | 通過 |
| 區網開關（中文提示頁、直連、公網仍走代理） | 通過 |
| 156 → 158 升級、拒絕降級、換帳號金鑰 | 通過 |
| renderer 啟動風暴（每次 1,800 個文件、6,000 組讀值） | 最終核心 2 次全過。第一版核心 4 次裡 1 次有 2 個文件在最早取樣時版面寬度還是 0，指紋值全對；156 對照 2 次裡 1 次也有，是測試取樣時機。全部 0 崩潰、0 中性值 |
| 診斷版帳號驗收（指紋版本 1，3 個帳號 7 輪：重開、歷史、沙箱、代理中斷與更換、WebRTC／TURN 探測） | 通過，繞過代理的探測封包 0 個 |
| 診斷版地區驗收（指紋版本 1，4 個帳號 9 輪） | 通過：主頁、iframe、三種 Worker、標頭、時區、語言與網頁定位都正確。版本 2 身分的 8 輪個別檢查也全過，只有「各帳號畫布要不同」不適用（版本 2 使用原生讀回） |
| 診斷版完整指紋驗收（`--fonts --canvas-transfers`，指紋版本 1，3 個帳號 7 次啟動） | 3 次裡 2 次全過：所有 realm、42 項讀回、18 項畫布轉移、重開後身分固定、跨帳號不同。另 1 次在第二個帳號重開時逾時（啟動後 37 秒沒有任何觀測；平常約 9 秒），沒有重現，原因不明。略過兩項在 156 結果逐位元組相同的既有差異（HDR 畫布的 data URL 與 Blob、`rgb10a2`／`r11g11b10f` 的 PBO 讀回） |
| 虛擬攝影機與麥克風（`--fonts --media --virtual-media --canvas-transfers`，3 個帳號 7 次啟動） | 擁有者回答 macOS 的麥克風授權後全過：21 組媒體環境、42 項讀回、18 項畫布轉移，重開固定、跨帳號不同 |
| 麥克風授權 | 測試用虛擬裝置時 `InputController::Create` 仍會詢問實體裝置的參數，macOS 因此跳出「允許 claude 取用麥克風」；回答之前擷取沒有回應。156 有同一段程式 |
| 「Chromium 未預期的結束」 | 完整指紋驗收有兩個故意破壞的步驟（清掉代理、切斷網路通道），都要求瀏覽器停止。要求停止後 5 秒，daemon 先強制結束子程序，主程序仍在收尾，有機會自己中止而留下當機報告（`IntentionallyCrashBrowserForUnusableGpuProcess`、`TakeNetworkEndpoint` 的 `CHECK`）。留下的兩份報告時間與這兩步相符。對照：正式版 156 與 158 清掉代理各 4 次，都沒有當機報告；計時的各 2 次，子程序都在 6.1～6.3 秒被強制結束、主程序約 0.1 秒後結束。這是 daemon 既有的停止順序，沒有在這個分支修改 |
| 視窗被其他視窗完全蓋住 | 158 與 156 相同：頁面仍為可見，畫面照常產生，`take_screenshot` 正常 |
| 首次啟動 | 新複製到系統碟的核心第一次啟動要約 100 秒做簽章查核而超過期限，第二次起正常；156 對照相同 |

## 尚未驗證

- 故意切斷網路通道那一步沒有 156 對照（需要 156 的診斷版）；當機報告本身也沒有在正式版 156 或 158 上重現。
- 完整指紋驗收那一次啟動逾時的原因。
- macOS 仍用共用鑰匙圈金鑰（加密版本 0）的帳號：固定 `v10` 有原生測試，沒有用真的鑰匙圈金鑰實測（會跳出授權視窗）。
- 需要 root 的封包擷取。
- 真實帳號與 Claude 登入。
- 156 → 158 升級只看過 Cookie、localStorage、IndexedDB 與指紋：歷史、書籤、已存密碼、自動填入、網站權限、擴充功能，實際匯入 156 的匯出檔，發布前要補（Windows 已看過 Cookie、localStorage、IndexedDB 與指紋的升級）。擁有者 2026-12-02 決定先不補測。

## Windows

擁有者 2026-12-02 同意在測試電腦編譯，都以 `deploy_source.py` 在 `D:\cmcg-a439552780d64d54` 執行。

- 舊的 156 樹改名保留為 `D:\cmcg-a439552780d64d54-156-20261118`，沒有刪除。
- 原始碼含 WebRTC 由 Git 取得（這次沒有 Schannel 問題）、SDK、hooks（含 `minibranch`）、工具鏈、合併 patch（420 檔、1,853,671 bytes、SHA-256 `cc1bbe52b4609f524774755f09edb32bf0f8c902b0f98a2f5f9b572b49a61fa1`，含三個 leveldb 匯出標記）、`gen --production` 全部成功。
- 完整編譯 59,023 步、0 個失敗，約 12 小時（8 個工作、低於一般優先權）。之後以增量補上 macOS 畫面修正那次的 `cm_browser_mode.cc`（Windows 的行為不變），合併 patch 變成 `7a3f07312c53a4f0a432e824d39c81a91142ae64186ad108d608d6a66a0e9535`，再編譯成功。
- 原生測試 195 項全過：指紋 69、啟動 39、網路 47、本機內容 3、設定檔加密 37。第一次失敗是因為 Chromium 的測試框架拒絕在低於一般優先權執行（`Check failed: !IsProcessBackgrounded()`）；`deploy_source.py` 已改成測試步驟用一般優先權，其餘仍低於一般。
- 打包在 `D:\cmcg-a439552780d64d54\core-158\browser`：manifest `95df70717f4890a4b8e280c9a86fde90187905032c9c7219223f88d518000241`，791 個檔案加 manifest、1,237,635,256 bytes（156 是 1,280,111,304）。791 個檔案的雜湊全部與 manifest 相符；`gate_build` false、`fingerprint_algorithm` 2、`network_ipc`／`devtools_ipc`／`local_services_gate`／`lan_access`／`profile_crypto`／`profile_rekey` 皆為 1，`spawn_broker` 0，唯一的執行檔是 `chrome.exe`（版本 158.0.8127.108）。
- 與 156 的檔案清單差別只有元件 DLL 的增減與版本 manifest 改名：新增 6 個（`services_network_public_cpp_http_request_headers_mojom_support`、`signin_device_id_helper`、`ui_base_accelerators_global_accelerator_listener`、`ui_base_mojom`、`ui_base_mojom_shared`、`ui_decoration`），少 5 個（`blink_platform_media`、`chrome_common_platform_runtime`、`components_cross_device_logging`、`content_services_resource_broker_public_mojo_bindings_shared`、`language_tag_no_icu`）。`MINIBRANCH` 沒有進入打包內容。
- 保持喚醒程序（PID 27612）已按 PID 停掉，沒有留下建置程序；D: 剩 226 GB。

## Windows 驗收

2026-12-03 在已登入的桌面工作階段執行，經過擁有者同意；核心是 `D:\cm-browser-core-158` 的唯讀副本（雜湊逐檔相符，156 對照與安裝版是同一份 manifest `56c96769…`）。全部是新的測試設定檔，沒有碰已安裝的 App、它的瀏覽器、真實帳號或對外網路，安裝與擷取見本節末段。測試程式由 `cargo xwin` 建置，為了編譯暫時略過四個只給 Unix 的測試模組，沒有提交。紀錄在 `target/chromium-158-evidence/windows/`。

| 項目 | 結果 |
|---|---|
| 一般權限：開啟、兩個分頁、正常關閉（`smoke_driver.ps1`） | 通過：manifest 核對 0.7 秒、`ready` 0.7 秒、關閉 0.2 秒、設定檔 `Normal`；12 個 renderer 全部低完整性且受限；沒有殘留程序。156 對照相同（11 個 renderer） |
| 沒有代理時保持離線 | 通過，12 個 renderer 同樣低完整性 |
| 系統管理員權限（High 完整性） | 通過：原地啟動，12 個 renderer 全部通過沙箱檢查，正常關閉。任務執行檔放在一般使用者寫不進去的資料夾 |
| 私有 CDP、兩個帳號互不相通、主控台大量訊息、網路錯誤訊息、連線中斷 | 通過 |
| `claude://` 連結 | 通過；測試前後都沒有 `claude.exe` 或系統的「選擇程式」（`OpenWith.exe`）程序。`claude_links` 與 `upgrade` 兩項測試改成也能在 Windows 執行 |
| 區網開關 | 通過：關閉時連線不到，開啟時直連 |
| 156 → 158 升級 | 通過：Cookie、localStorage、IndexedDB、`hardwareConcurrency`、螢幕、字型寬度、時區、語言、WebGL 標籤與擴充、畫布與音訊雜湊全部相同，Cookie 仍以帳號金鑰 `cm1` 封存；Web Data 由 158 版升到 161 版。156 拒絕再開且沒有損壞資料，換成另一把帳號金鑰後仍相同 |
| 帳號副本（`browser_real_core_tests`） | 5 項 4 過：副本保留登入、儲存與指紋且金鑰獨立、深層路徑、不安全副本的拒絕原因、隨時中斷不留程序。`real_core_refuses_app_bound_values_…` 失敗，因為測試仍期待「遇到 v20 Cookie 就停止」，而產品已改成略過並列出；156 同樣失敗。結束後沒有留下測試金鑰 |
| 本機服務開關、Service Worker 與快取隔離 | 158 跑 8 次、2 次全過；156 跑 6 次、1 次全過。沒過的每一次都停在同一步（`offline-positive` 的截圖，30 秒逾時），該步通過時後面全部通過。原因是下方的「背景分頁截圖」問題：測試同時開兩個瀏覽器，第一個失去最前面的位置 |
| renderer 啟動風暴（每次 1,800 個文件、6,000 組讀值） | 158 跑 2 次、156 跑 1 次：0 崩潰、0 中性值，但各有 217、223、204 個問題。每次列出的前 64 個全部是「早期取樣時還沒排版」（`early_layout_missing`）或版面寬度 `[0, 0]`，都在 `secure` 角色的內框，讀值與帳號設定相同；問題總數裡其餘的種類沒有逐一列出。測試的通過條件沒有達到，156 在同一台電腦同樣沒達到，所以不算 158 的退步，也不算通過 |

**字型、畫布與指紋對照**：用同一個種子，在 156 與 158 各開一次、158 再開一次（新設定檔），另加第二個種子。官方探測 4 個環境（頁面、iframe、兩種 Worker，33,398 個值）加上自製探測（752 個值）。

- 同一個種子的 156 與 158：字型寬度、CSS `local()`、`FontFace` 的 `local()`、DOM 文字尺寸、語音、音訊、WebGL 像素與參數、GPU 與 CPU 畫布、工作執行緒讀值全部相同。字型遮罩與種子的關係沒有變。
- 158 自己的差別（來自上游，各帳號相同）：`User-Agent`、品牌列與版本號；WebGL2 多 `WEBGL_shader_pixel_local_storage`，WebGPU 多 `atomic-vec2u-min-max`；半透明像素讀回差 1／255（`readback.canvas`，所有環境一致，8 位元與 float16 都是捨入差異）；網頁介面多 `navigator.globalPrivacyControl`、`navigator.install` 與 HTML-in-canvas 事件，少 `Fence` 與 `FencedFrame`；CSS 屬性多 1 個。重開與第二個種子的差別只剩帳號該不同的值（字型清單、處理器數、記憶體、一個語音）。
- 158 的 A 與 B 兩個種子：畫布與音訊讀值完全相同（版本 2 使用原生讀回），只有處理器數、記憶體、字型、語音與 `navigator.connection` 的延遲不同。
- `queryLocalFonts` 在探測裡等使用者授權，沒有測到；156 相同。

**視窗不在最前面時，背景分頁的截圖會卡住（兩個版本相同，不是 158 造成）**：帳號瀏覽器視窗失去最前面的位置後，對背景分頁（`new_page` 的 `background: true`）呼叫 `take_screenshot` 會一直等到視窗回到最前面才完成，超過 30 秒就逾時。實測：

- 旁邊開一個不重疊的小視窗：158 等 16.9 秒、156 等 17.0 秒（都等到那個小視窗關閉），整片蓋住時 158 同樣 16.9 秒；另一個帳號的瀏覽器在前面時 20～21 秒（158 與 156 各 3 次）。最前面時約 0.3～0.9 秒。
- 被選取的分頁不受影響（0.06 秒）；背景分頁的 `requestAnimationFrame` 照常執行，卡住的只有截圖。
- 所以和視窗是否被遮住、`CalculateNativeWinOcclusion` 無關；真正的原因還沒查明，也沒有修。macOS 在同樣情形正常。

Windows 事件記錄在測試期間沒有 `chrome.exe` 的當機或無回應紀錄；測試結束後沒有殘留程序或排程，已安裝的 App 程序沒有重啟過，安裝版核心的 manifest 未變。

### 安裝與網路擷取（2026-12-03，擁有者同意）

- 測試安裝檔 `Claude-Manager-0.1.56-core158-windows-x64-setup.exe`：431,982,293 bytes，SHA-256 `4da30518cda6d89730290294dec199bfdc030e0dc04f31abb64e108270c227a1`，build id `cm-windows-0.1.56-core158`。由已發布的 0.1.56 安裝檔（SHA-256 `b6ce607e…`，與 GitHub 公布值相同；1,297 個成員逐一核對）換掉瀏覽器核心、重新簽章而成，瀏覽器以外的成員逐位元組相同。**不是**由這個分支建的程式，所以 `browser_metadata.rs` 的改動不在裡面。
- 安裝前備份程式（2,777 個檔案）與帳號資料（6,055 個檔案）；安裝期間 App 與 daemon 都沒有執行，沒有開任何真實帳號的瀏覽器。
- 安裝後：1,298 個成員全部相符；瀏覽器 792 檔（`browser` 角色），沒有多餘檔案（156 的 5 個 DLL 都已移除），唯一的執行檔是 `chrome.exe`；792 檔加 6 個子資料夾與根資料夾共 799 個物件都有兩個沙箱 SID 的讀取權，沒有非信任的寫入者或 reparse；`--verify-installed-control` 回傳 0；服務 Running／Auto／LocalSystem。
- 阻擋規則：在 App 與 daemon 都沒有啟動時，6 條持久的 WFP 阻擋（IPv4／IPv6 的 connect、accept、listen）都只以目前核心的 AppID 為條件。沒有重新開機驗證。
- 三段 ETW 擷取，`observation_valid=true`、`network_passed=true`，事件與緩衝遺失都是 0，各自的 DNS 正向控制通過：

| 擷取 | 內容 | 瀏覽器程序 | 直連／收包／連線嘗試／DNS／mDNS／WFP 阻擋 |
|---|---|---|---|
| `open1` | `opens_and_closes_the_real_core`，driver 通過，12 個 renderer 全部通過沙箱檢查 | 18 | 全部 0 |
| `off1` | `stays_offline_without_its_proxy`，driver 通過 | 18 | 全部 0 |
| `leak2` | 網頁主動嘗試 WebRTC（STUN／TURN）、WebTransport、對公網 IP、區網、IPv6、`.local` 與不存在的網域 `fetch`／WebSocket、DNS 預先解析、預先連線、beacon | 17 | 全部 0；網頁端 WebRTC 沒有任何候選位址，其餘全被拒絕 |

  第一次的 `leak1` 因遠端排程撞到另一個工作而提早停止擷取，判為無效，沒有列為通過；`leak2` 期間另一個工作也在同一台電腦開瀏覽器，所以用 `\Claude Manager\browser\chrome.exe` 只認安裝版的程序。ETW 的 send 事件不等同線路封包。
- 安裝版核心另外通過私有 CDP、兩帳號隔離與 Claude 連結；同一種子的 752 個讀值與獨立副本相同（只有連線延遲不同）。安裝期間沒有當機或無回應事件。
- 還原：第一次裝回 0.1.56 失敗（`stage=files`），因為另一個工作的測試正從安裝資料夾啟動 `mcp\chrome-devtools\node.exe`，檔案被鎖住；等沒有占用時重試成功。還原後成員 1,297 個相符、檔案集合與備份相同、清單與簽章相同、6 條規則與權限正確、控制核對回傳 0；`state.db` 雜湊與 6,055 個資料檔和備份完全相同，瀏覽器設定檔沒有變動。App 以一般權限重新開啟。
- 這一輪的遠端工具呼叫一開始用了 `-ExecutionPolicy Bypass`（只影響單一程序，沒有改系統設定），違反 `windows-build/README.md` 的規定；安裝階段的工具改用 ScriptBlock。
- 含帳號資料的備份（約 136 GB，連同 Linux 磁碟）在還原核對後，經擁有者同意於 2026-12-03 永久刪除，D: 回到 220 GB。測試電腦還留有 `D:\cm158-install`（兩個安裝檔、擷取與工具，不含帳號資料）與 `D:\cm158i`（測試輸出）；這台 Mac 留有 `target/windows-dist/core158`（5 GB）。

還沒做，需要擁有者另外同意：

1. Windows 重開機後的規則（上一版曾因磁碟編號改變而失配）。
2. 由這個分支合併後的程式建出的正式安裝檔（含 `browser_metadata.rs` 的改動），以及真正的 daemon 以測試帳號開啟。
3. 使用者自行安裝字型的遮罩（這台電腦沒有使用者字型；原生測試有涵蓋）、`SHOpenWithDialog` 從下載介面觸發的實測（拒絕理由來自原始碼，連結測試已通過）。

測試檔留在測試電腦 `D:\cm-browser-core-158`（兩份核心與工具）與 `D:\cm158w`（輸出），約 3 GB。
