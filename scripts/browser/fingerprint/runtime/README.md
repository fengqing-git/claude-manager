# 原生指紋執行驗收

這個 runner 延伸既有 `native_account_acceptance`，使用同一個 `AcceptanceFixture`、cm-netstack、受控程序啟動、原生 Chromium 沙盒及專用測試帳號；不連結正式帳號資料。Python 只提供 fixture，須由既有 ignored Rust 測試另行啟動真正瀏覽器。

完成標準分開記錄：三帳號兩次啟動、每個帳號讀值穩定、各帳號整體組合不同，以及各個 API／執行環境是否真正執行。共同的瀏覽器版本、通用 API 和相同硬體能力不要求每一欄不同。`baseline_passed` 是四環境基礎檢查，`all_realms_verified` 另要求真實 ServiceWorker／OOP／Main active；`api_fingerprint_acceptance_passed` 再要求所有選定主動 API 與個別指紋範圍的差異，仍不代表原生操作或 OS 服務網路歸屬驗證。

## 使用方式

僅限專用 macOS GUI 測試環境，以及已完成簽章、完整性檢查的診斷版核心／launcher。`--output` 必須是尚不存在的新目錄，其上一層須已存在。

```sh
python3 scripts/browser/native_fingerprint.py \
  --bundle /absolute/path/to/diagnostic-browser-bundle \
  --launcher /absolute/path/to/signed-launcher \
  --output /private/tmp/cm-fingerprint-new-dedicated-run \
  --fonts --speech --media \
  --font-fixture /absolute/path/to/pinned/resources/Ahem.woff
```

保留 runner 執行，在另一個終端機使用它輸出的設定檔路徑：

```sh
BROWSER_NATIVE_ACCEPTANCE_CONFIG=/private/tmp/cm-fingerprint-new-dedicated-run/private-config.json \
  cargo test -p cm-daemon native_account_acceptance -- --ignored --nocapture
```

`--fonts` 啟用字型政策、多語文字、DOM、SVG、Canvas TextMetrics，以及經原生 hook 授權的 local-font query／blob；`--speech` 啟用實際本機音色列舉、別名及音量零的 start/end 測試；`--media` 在基礎 probe 只列舉，原生 hook 核實 fake-device 後才建立假裝置 tracks。三個選項都必須明確指定，預設不啟動這些模式。`--font-fixture` 僅接受有界普通 WOFF，複製為私人 `fingerprint-font.woff` 並保存 SHA-256；沒有明確提供就不把遠端字型列為 pass。

沒有 CLI 選項可以使用實體相機或麥克風。假裝置 capture 必須由 Rust 診斷 hook 證明原生 fake-device 旗標、指定瀏覽器 PID 及專用 profile，保存證據後才能設定 `fakeMediaAttested`；只有網頁自行傳入的布林值不算證明。

若需要封包驗證，沿用原 runner 的 `--packet-capture-gate` 及獨立授權的封包擷取流程。完整六環境先在 capture 外採樣並建立 helpers；capture 啟動後另以 `captured_document` 重測同源 Main，重新核實原生身分、可見性與權限，不建立 Worker／OOP、不進入 input hold；讀值必須符合同 phase 原樣本。若重測另啟動 Core helper，既有 PID 篩選應照實失敗，不放寬擷取規則；核心 PID 證據也不代替 OS 服務網路歸屬證據。

## 目前覆蓋

| 執行環境 | 實際執行的 API | 限制 |
| --- | --- | --- |
| Main | 既有 Canvas／Audio；navigator、WebGL／WebGL2 像素／PBO、WebGPU；可選 rendering；螢幕 snapshot | 各 API 的不支援狀態分開保存；snapshot 未涵蓋原生視窗操作 |
| 同源 iframe | 同上，在 iframe 自己的 Window 執行 | iframe 的 viewport 大小可與 Main 不同 |
| DedicatedWorker | 真正 WorkerNavigator、OffscreenCanvas／WebGL／PBO；可選多語 TextMetrics | DOM、speech、media 不在 Worker 提供 |
| SharedWorker | 真正 SharedWorkerGlobalScope，與 DedicatedWorker 相同可用 API | 有獨立生命週期及清理 |
| ServiceWorker | 原生 hook 用精確同源 script 跑相同 async sample，驗證 activate/message/unregister | 字型 URL 僅精確 fulfill；DOM、speech、media 不在 Worker 提供 |
| OOP iframe | `example.org` 真正 iframe Target、flatten attach、FrameTree origin/link 與多個原生 renderer 身分／沙盒；執行相同 sample | 診斷 HTML 由精確 Fetch.fulfill 提供，不能宣稱驗證 example.org TLS；不宣稱取得單一 target 的確切 PID |

既有 Canvas／Audio、Cookie／網站儲存、歷史、TLS、原生沙盒、代理中斷／恢復／切換與生命週期檢查原樣保留。延伸 probe 使用 `{legacy, extended}` envelope；adapter 將未改寫的 `legacy` 交還原本 Evidence 驗證。

Main／iframe／Worker／SharedWorker 並行執行，個別 27 秒期限，配合既有 CDP 的 30 秒期限。每個 Worker、MessagePort、Blob URL 及 iframe 都有清理路徑。私人 JSON 設定維持 **65,536 bytes** 上限；超出就拒絕，沒有截斷 probe 或放寬 Rust 限制。

基礎 probe 使用 test-only `Runtime.evaluate(userGesture:true)`。Speech 模式會先建立專用同源 iframe，以指定 frame 的 isolated-world context 合法啟用 sticky activation 並核實，然後由 probe 沿用此 frame；Main／iframe 原始讀值包含實際 activation。這不變更產品的 Autoplay 政策，`start → end` 仍為必要成功條件。

## 證據與重驗

- `fingerprint-manifest.json`：測試模式、來源 SHA-256、私人設定及獨立 sample 大小。
- `fingerprint-sample.js`：私人 0600 檔案，供 Rust 額外 context hook 讀取。
- `fingerprint-raw-<uuid>-<phase>.json`：真正網頁 API 回傳值，包含原始 Canvas／Audio 證據。
- `fingerprint-analysis-<uuid>-<phase>.json`：正規化資料、穩定性與逐項 coverage。
- `fingerprint-context-<uuid>-<phase>-<context>.json`：額外執行環境與原生證明；尚未驗證的證明不算 pass。
- `fingerprint-summary.json`：完整執行後的六環境、主動 API、穩定性、各指紋範圍差異與擷取範圍；中斷則寫入 `fingerprint-summary-incomplete.json`。

正規化排除 realm 標記、speech 執行事件與 media capture 執行結果；實際字型量測、語言、時區、顯示器與視窗座標保留。固定帳號身分的比較另排除已驗證原生螢幕快照與 `device.screen` 的 11 個既知顯示／視窗欄位；這些原始讀值及逐項變化仍另行記錄，CSS 一致性檢查、未知欄位及其他裝置身分不排除。音色、裝置、字型列舉清單按身分排序，音色／裝置的比較雜湊依排序後資料重算，原始資料不變。

兩處螢幕讀值在其他非同步 probe 前連續採集，避免把工作區動畫期間的變動誤判為同次採樣矛盾；原始數值不改寫，型別與一致性檢查仍保留。

Chromium 的 `content/browser/media/media_devices_util.cc::GotSalt` 明確為每份文件產生不同的 `group_id_salt`。媒體 `groupId` 因此以裝置成員關係比較，保留原始代碼，不把跨文件換碼當成固定身分改變；裝置 ID、標籤與分組關係仍必須穩定。真實 probe 另外連續列舉兩次，要求同份文件的分組代碼一致，假裝置 capture 的 `getSettings().groupId` 也必須符合選定裝置。功能錯誤必須先由 validator 拒絕，不能靠正規化隱藏。

```sh
python3 scripts/browser/native_fingerprint_verify.py --output /absolute/private/output
python3 scripts/browser/native_fingerprint_verify.py --output /absolute/private/output --require-api
python3 scripts/browser/native_fingerprint_verify.py --output /absolute/private/output --require-complete
python3 scripts/browser/native_fingerprint_test.py
```

重驗命令只讀取私有、單一連結、非 symlink 的有界檔案；預設還要求原本 Rust `acceptance-result.json` 確認執行完成。`--require-complete` 在所有缺口仍未驗證時必須失敗。離線測試只驗證 runner 契約及判定邏輯，不代表真正瀏覽器驗收通過。

## 原生測試 hook 介面

所有環境都沿用既有 Rust Config。test-only 模組從設定檔所屬專用 output 以 `spawn_blocking` 讀取 `fingerprint-sample.js`；檢查直接子檔、owner、0600、regular file、nlink=1、O_NOFOLLOW 及 65,536 bytes 上限，與 manifest SHA-256 比對。缺少 sample 時維持 legacy no-op；存在卻沒有真正完成額外環境，不允許用 skip 結束驗收。

```python
from fingerprint.runtime.probes import sample_source
source = sample_source({"fonts": True, "speech": True, "media": True})
```

來源為 `async function sample(overrides = {})`，可在 Window／Worker 各自定義並執行。允許的測試覆寫包括 `context`、`localFonts`、`localFontBlob`、`speak`、`fontUrl`、`fakeMediaAttested`；`localFonts`／`fontUrl` 仍受 fonts 模式約束，speech 及 fake media 仍受對應 opt-in 約束。

原生 hook 用既有私人 RPC 傳送：

```json
{"v":1,"op":"fingerprint_context","account":"<canonical-uuid>","phase":1,"context":"serviceWorker","value":{}}
```

`context` 的樣本為 `document`、`serviceWorker`、`oopIframe`、`capturedDocument`；原生證明為 `attestation`、`permissions`、`serviceWorkerProof`、`oopProof`、`fontProof`、`capturedProof`。`value` 傳 sample 的真實純 JSON 或嚴格版本化證明。只接受 fixture 已分配的專用帳號，每帳號／phase／context 不可重放；證明通過驗證後才保存，絕不保存完整 native commandLine。

ServiceWorker 使用精確同源、CDP Fetch.fulfill 的固定測試 script 與實際 activate/message；不使用舊 `/gate/service-worker.js` 的另一套 sample。OOP iframe 僅使用 `https://example.org/?cm_fingerprint=<nonce>`，維持既有代理 DNS 允許清單。字型與假媒體使用明確 origin 的 test-only Browser.setPermission，再以真正 Permissions API 查詢核實，測試完成後還原 prompt；所有 Fetch 操作只 fulfill 精確允許的 GET，保留其餘 TLS／網路政策。

原生 attestation 使用 SystemInfo.getInfo 的 native commandLine 核實 fake-device、remote-debugging pipe、無 no-sandbox 與專用 profile，再用 SystemInfo browser PID 比對 ProcessIdentity 及指定簽章 bundle 的實際 executable。只記核實後的布林值及身分。假媒體實際檢查已 salt 的 deviceId 選取、live track 與 label 對應。

視窗 resize/fullscreen、原生輸入座標與 popup 立即讀值使用 `fingerprint/screen/probe.html` 的獨立實機驗證；API snapshot 不替代這些操作。另有 test-only native input hold：私人 `fingerprint-native-input-request.json` 缺席或非第一 phase 時不啟動；應在不加 packet gate 的另一輪操作，由 root 建立 request，所有原生操作結果需另行驗證。
