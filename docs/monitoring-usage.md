# 被監控席位的用量：額度、請求數與估算金額

被監控的席位（`docs/monitoring.md`）除了工作狀態，再回報 Claude 的 5 小時與 7 天額度（用了多少、何時重置）、請求數與估算金額，管理員在後台每個郵箱底下看得到。只送到我們自己的伺服器，不推送給接收端。

## 使用者的決定（2026-11-15）

- 這些數字只有 Claude Code 外掛介面讀得到（`$.session.usage()`：`rateLimits`、`cost`），所以由我們的聊天外掛 `cm` 讀取：被監控的帳號裡，`cm` 即使沒連上聊天畫面也會記錄。
- 同時讓 `cm` 記錄工作狀態。組織在 claude.ai 設了託管設定時，Linux 裡我們自己的託管設定（含監控 hook）會被忽略（依官方文件，未以真實帳號驗證），而組織的設定只要啟用了 `cm`，`cm` 就照樣運作。
- 放進 0.1.26。

## Linux 裡

**監控記號**：被監控的席位有一個歸 root 的檔案 `/etc/claude-manager/monitored`（內容 `{"v":1}`，0644，上層資料夾都歸 root、不可被其他人寫入），由監控 helper 在安裝監控時寫入、移除監控時刪除。`cm` 在工作階段開始時檢查一次，之後每 60 秒再檢查；記號不在或不安全時，`cm` 回到原本的行為（沒連上聊天畫面就完全不動作）。

**外掛目錄**：被監控的席位，監控 helper 也負責放好 `/usr/local/share/cm/marketplace`，內容、權限、雜湊檔與橋接程式寫的完全相同（`docs/organizations.md`）：外掛檔案在建置時嵌進 `cm-instance`，測試保證與外掛資料夾（daemon 送給對話的同一份）及 `bridge.py` 的 `MARKETPLACE_MANIFEST` 一致。兩邊寫入前都先取得 `/usr/local/share/cm/.lock` 的 `flock`，不會互刪暫存資料夾。

- 什麼時候寫：安裝監控時（hook 或設定不對時的重新安裝也一併寫），以及每次檢查（`docs/monitoring.md` 的〈檢查與還原〉）發現目錄不是這個版本的 `cm` 時。後者是為了只用終端機的使用者：他們不開 App 的 Claude 分頁，橋接程式不會替他們更新目錄，例如 0.1.38 的 `cm` 0.1.20 新增的到期提醒列，靠這一步才會出現。
- 每次開機最多寫一次；寫完仍不對就留到下次開機，不會反覆重寫。不算改動，不回報中斷。
- 橋接程式為這個版本寫的目錄，雜湊與 helper 期待的相同，不會引起重新安裝。

**啟用 `cm`**：監控 helper 寫的本機託管設定除了原本的監控 hook，再加上：

```json
{
  "extraKnownMarketplaces": {
    "claude-manager": { "source": { "source": "directory", "path": "/usr/local/share/cm/marketplace" } }
  },
  "enabledPlugins": { "cm@claude-manager": true }
}
```

組織有自己的託管設定時這份會被忽略，要由組織的管理員啟用 `cm`（`docs/organizations.md` 的設定已經包含）。同一份設定也有 `"parentSettingsBehavior": "merge"`，讓桌面版 Code 分頁的工作階段保留 Claude Desktop 傳下來的限制；桌面版的 Code 分頁因此一樣載入 `cm`、記錄用量，聊天分頁則不記（`docs/monitoring.md`〈桌面版〉）。

**`cm` 寫的紀錄**：在監控記號存在時，`cm` 把紀錄附加到監控 hook 用的同一個檔案 `~/.local/state/claude-manager/monitor-events.jsonl`，格式與 `hook.py` 相同，每行多一個 `"src":"cm"`：

- 工作狀態：和 `hook.py` 對同一個事件寫的內容相同（事件名稱、工作階段、資料夾最後一段名稱、工具種類、時間）。
- 用量（新）：每個主回合結束時一行，工作階段開始時（讀得到的話）一行快照：

```json
{"v":2,"src":"cm","event":"Usage","session":"<id>","at":<ms>,"limits":[{"kind":"<kind>","percentUsed":42,"resetsAt":"2026-11-15T10:00:00Z"}],"requests":1,"costUsd":0.37,"desktop":null}
```

  - `limits` 原樣取自 `$.session.usage().rateLimits` 的 `kind`、`percentUsed`、`resetsAt`（最多 8 筆）；不合規則的單筆只丟掉那一筆（`cm` 寫入前與背景服務讀取時都這樣做），同一個 `kind` 只留第一筆；`requests` 是這一行代表的已完成主回合數（回合結束 1，快照 0）；`costUsd` 是這個回合的估算金額（回合結束時的累計減去開始時的累計，讀不到就是 `null`）。
  - `desktop` 和 `hook.py` 的相同（`docs/monitoring.md`〈桌面版〉）：桌面版工作階段登入的 email，其他是 `null`，由同樣的兩個環境變數判斷；讀不到環境變數時寫 `v: 1`、沒有這個欄位。
  - 實際欄位名稱與 `hook.py` 的行格式對齊（以 `hook.py` 為準）。
- 只寫這些數字與狀態，不寫提示、回覆、工具輸入輸出、路徑或檔案內容。寫入失敗一律忽略，不影響工作階段。

## 背景服務

- 解析 `"src":"cm"` 的行。工作狀態以 `hook.py` 為準：同一個工作階段只要出現過 `hook.py` 的行，就忽略 `cm` 對它寫的工作狀態行；只有完全沒有 `hook.py` 行的工作階段（組織的託管設定關掉了我們的 hook）才用 `cm` 的。`cm` 排在其他外掛下層時，上層外掛可能讓它收不到部分事件，`hook.py` 不受影響。用量行只來自 `cm`；安全防護的拒絕行也是，hook 寫過的工作階段照樣算（`docs/monitoring.md`〈安全防護的拒絕〉）。
- 用量算工作階段的席位（`monitoring/owners.rs`）：在登入另一個帳號的桌面版裡量到的，那個帳號在清單上就以它的 email 回報，不在就不回報；都不算這個帳號自己的額度讀數（協作與手機總覽用的）。
- 同一個工作階段可能載入兩份 `cm`（`--plugin-dir` 與託管外掛目錄各一份）。外掛以整個行程共用的環境變數 `CM_MONITOR_WRITER` 決定只有先設定的那一份寫紀錄，避免用量重複計算。
- 每個 `Usage` 行變成一筆用量紀錄，和事件一起存進待送佇列、一起送出（`POST /v1/monitoring/events`，body 多一個欄位）：

```json
"usage": [{"id":"<uuid>","email":"…","account":"<uuid>","device":"<uuid>","session":"<id>","at":"RFC3339","limits":[{"kind":"…","percentUsed":42,"resetsAt":"…"}],"requests":1,"costUsd":0.37}]
```

  `id` 在這台電腦產生，伺服器以它去重，重送不會重複計算。

## 伺服器

- 接收：每次最多 200 筆用量（整個請求仍以 64 KiB 為限，客戶端依大小分批）；只收綁定在這位使用者的郵箱（與事件相同的規則）；檢查欄位範圍：`kind` 1–64 個 `[A-Za-z0-9-_.:]`、`percentUsed` 0–10000（可以有小數）、`requests` 0–100、`costUsd` 0–1000 或 `null`（負數當成 `null`）。早於 7 天的紀錄丟掉；以 `id` 去重（保留 8 天）。每天的合計到上限就停住，不會讓整個回報失敗。
- 保存：每個郵箱每種 `kind` 最新的一筆額度（`observedAt` 較新才更新）；每個郵箱每天（UTC+8 的日期）的請求數與金額合計。
- 後台 API（只有擁有者看得到用量；操作員看到的郵箱沒有 `usage` 這個欄位）：郵箱清單每筆多 `usage: {limits:[{kind, percentUsed, resetsAt, observedAt}], today:{requests, costUsd}, last7Days:{requests, costUsd}}`；`GET /monitoring/mailboxes/{id}/usage?days=30` 回每日的請求數與金額。
- 後台畫面：郵箱列表顯示 5 小時與 7 天額度（百分比與重置時間）、今天的請求數與金額；郵箱詳細頁有最近 30 天的每日圖表。金額標示為「估算」：這是 Claude Code 依 API 價格算的等值金額，訂閱方案不會實際收這筆錢。

## 使用者看得到

帳號的「團隊管理」標示說明回報的內容加上：額度用量、請求數與估算金額。

## 完成標準

- 自動測試：`cm` 的監控模式（記號存在／不存在／不安全、工作狀態行、用量行、寫入失敗不影響）；helper 寫入記號、外掛目錄與設定；背景服務的去重、用量佇列與送出；伺服器的接收、去重、每日合計與 API；後台與 App 的畫面。
- 實測：測試帳號綁定一個郵箱，跑幾輪對話，後台看得到額度、重置時間、請求數與金額；`cm` 不在聊天分頁時（終端機分頁）也有紀錄。
