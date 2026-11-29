# 組織帳號（Team／Enterprise）

對話檢視在組織帳號上怎麼運作，以及管理員要做的設定。

相關程式：外掛 `apps/desktop/guest/claude-gui/plugin`（`cm` 0.1.14）、橋接程式 `apps/desktop/guest/claude-gui/bridge.py`、介面 `apps/desktop/src/features/claudeChat/org`。依據是 Claude Code 2.1.325 的行為，以及一家使用 Team 方案的客戶提供的說明與修補（2026-11）。

## 問題

- 帳號屬於有託管設定的組織時，Claude Code 內建的安全外掛（`cc-plugin-sec-default@builtin`）排在最外層，並把提問、計畫核准、權限詢問等事件直接送過「使用者層」的外掛。
- 外掛 `cm` 原本只用 `--plugin-dir` 載入，屬於使用者層，所以收不到這些事件：Claude 的提問、計畫核准、權限詢問在對話檢視裡答不了，要回終端機；背景任務清單與子代理完成的通知也看不到。
- 這是 Claude Code 刻意的設計：使用者自己裝的外掛不能越過組織的安全層，組織方案也會忽略使用者設定裡的外掛排序。
- 觸發條件是工作階段有託管設定，不論是誰寫的。所以 Claude Manager 自己的功能不在帳號的 Linux 寫託管設定：2026-11-19 的「編譯在哪裡跑」曾把它的 hook 寫成 `/etc/claude-code/managed-settings.d/40-claude-manager-builds.json`，讓每個帳號（包括不屬於組織的個人帳號）的提問、計畫核准與權限詢問都只能在終端機回答（外掛回報 `managed: true`、`tier: user`）；2026-11-23 改成由每個工作階段的 `--settings` 帶，並在開機時拿掉那個檔（`docs/host-builds.md`〈為什麼不用 managed settings〉）。仍會寫託管設定的只有被監控的團隊席位：監控 hook 的 `50-claude-manager-monitoring.json`（`docs/monitoring.md`、`docs/monitoring-usage.md`）。

## 三個部分

三件事一起才有效。

| 部分 | 誰做 | 內容 |
|---|---|---|
| 外掛目錄 | Claude Manager，每次開啟 Claude 分頁時（被監控的席位另由監控檢查，`docs/monitoring-usage.md`） | 把 `cm` 放在帳號 Linux 裡的 `/usr/local/share/cm/marketplace`（一個本機目錄形式的外掛市集），Claude Code 從那裡原地讀取 |
| 啟用與排序 | 組織的管理員 | 在託管設定宣告這個目錄、啟用 `cm`，並把它排在安全外掛前面 |
| 外掛的行為 | 外掛（0.1.6 起） | 使用者在對話檢視按了允許之後，外掛帶著答案把事件往下交給安全層；安全層拒絕或要求再確認，就照它的 |

除了被監控的團隊席位（上面〈問題〉最後一點），Claude Manager 不會自己寫入任何託管設定。要不要讓對話檢視回答，由組織的管理員決定。

## 管理員要做的設定

在組織的託管設定加入這三項（對話檢視的說明列與帳號設定都能複製這段內容）：

```json
{
  "extraKnownMarketplaces": {
    "claude-manager": {
      "source": { "source": "directory", "path": "/usr/local/share/cm/marketplace" }
    }
  },
  "enabledPlugins": { "cm@claude-manager": true },
  "prependPlugins": ["cm@claude-manager", "sec-default@builtin"]
}
```

- 三項要一起加。少了 `prependPlugins`，安全外掛仍然排在最外層；兩個名稱的順序不能對調；漏掉 `sec-default@builtin` 會讓安全外掛不再排在外層。
- 沒有這個目錄的電腦（不使用 Claude Manager 的成員）會略過這一項，不受影響。
- 不要再透過 claude.ai 的組織外掛庫發佈 `cm`，否則同一台 Linux 會有兩個來源的同名外掛。

管理員需要知道的取捨：調整後，安全外掛在 `cm` 之前給出結論，看不到 `cm` 最後回傳的結果；`cm` 不會越過它的拒絕（見〈安全〉）。

## Claude Manager 做的事

**外掛目錄**（`bridge.py`，每次開啟 Claude 分頁）

- 目錄的內容固定是 `.claude-plugin/marketplace.json` 與 `cm/` 底下的外掛檔案，以這台電腦送進去的檔案為準。
- 內容、擁有者與權限都相同就不動；不同或不存在時，經 `sudo -n` 以固定的腳本整個換掉：歸 root、資料夾 0755、檔案 0644、不含符號連結，用改名的方式替換，工作階段不會讀到寫到一半的檔案。路徑只當參數傳入，不會寫進腳本。裝好的內容雜湊記在旁邊的 `/usr/local/share/cm/marketplace.digest`。
- 同一個帳號同時開幾個分頁時，以 `~/.cache/cm/marketplace.lock` 排隊，只有第一個會寫入。root 那一段最多執行 20 秒，橋接程式最多等 30 秒；逾時或失敗都不影響工作階段。
- 結果隨 `ready` 回報給 App：

| `marketplace` | 意思 | 介面 |
|---|---|---|
| `installed` | 這次寫入（第一次或升級） | 帳號設定顯示「已安裝」 |
| `current` | 內容已經相同 | 「已是最新」 |
| `repaired` | 上次安裝之後被改動過（內容和記下的雜湊不符、目錄不見了，或雜湊檔被換掉），已重寫 | 對話裡通知一次「外掛目錄的內容被改動過，已重新安裝。」 |
| `unavailable` | 寫不進去（例如沒有 sudo） | 「無法安裝」；工作階段照常進行 |

**啟動參數**

- 一般帳號照舊：`claude --plugin-dir ~/.cache/cm/plugin-<雜湊>`。
- 外掛連上時回報自己所在的層級。回報是組織層（`prepend` 或 `append`）時，橋接程式在 `~/.cache/cm/seated` 留一個記號；有記號時，`ready` 的 `pluginDir` 是 `null`，App 啟動 `claude` 時不再傳 `--plugin-dir`（傳了會被託管設定擋下，只留下一行警告）。
- 回報是使用者層時移除記號。以「不傳」啟動的工作階段如果始終沒有外掛連上（例如管理員撤回了設定），結束時也移除記號，下一個分頁就恢復傳 `--plugin-dir`。

**外掛與 App 之間新增的訊息**（都是加上去的，協定版本仍是 2）

| 訊息 | 內容 |
|---|---|
| `hello` 多三個欄位 | `plugin`（外掛版本）、`tier`（`prepend`／`user`／`append`／`builtin`；外掛從自己讀環境變數時引擎給的來源得知，讀不到時是 `null`）、`managed`（工作階段有沒有託管設定，取自設定的 policy 來源，讀不到時是 `null`） |
| 事件 `permission_settled` | 使用者在對話檢視允許了某個詢問，但下層另有結論：`denied`（拒絕）或 `ask`（提問與計畫核准要回終端機再確認） |
| 事件 `company_announcements` | 工作階段設定裡的組織公告（見〈組織公告〉）：`texts` 與 `isFromOrganization` |
| 事件 `attention` | Claude Code 正在終端機等使用者，而對話檢視沒收到這個詢問。`reason` 是 `question`／`plan`／`permission`／`elicitation`；`skipped` 表示外掛自己的 hook 被越過。提問與計畫：工具開始 1.5 秒後外掛自己的 hook 還沒被叫到就送出。權限：依 Claude Code 的通知事件；通知也沒送到外掛時，改成「引擎要詢問、6 秒後還沒有結果」就送出 |

**介面**：見 `docs/ux/screens.md` 的「對話檢視」與「帳號設定」。

## 組織公告

組織的管理員可以在託管設定（例如 claude.ai 管理後台的 server-managed settings）寫 `companyAnnouncements`，Claude Code 啟動時把它顯示在終端機的標誌下方（Team 帳號上看到的「Message from …'s team:」那一段）。對話檢視也顯示同一段文字。

- **來源只有公開介面。** `companyAnnouncements` 是 Claude Code 文件裡的設定（settings reference，任何設定檔都能寫，型別是字串陣列）。外掛連上之後以 mods API 的 `$.settings.read({ key: 'companyAnnouncements' })` 讀工作階段合併後的值，再讀 `policy` 來源：每一則都在組織的託管設定裡才標成組織的（清單會跨設定檔合併，專案的設定檔也能加，不能讓別人的文字掛上組織的名義）；不讀快取檔、不呼叫任何端點。
- **更新**：託管設定在工作階段進行中依自己的排程送到（server-managed 每小時檢查一次），使用者的設定檔存檔後重新載入，所以外掛連線期間每分鐘重讀一次，內容變了才送事件；設定拿掉時送空的 `texts`，卡片消失。`--settings` 指定的檔案 Claude Code 不會重新載入，改了要等下一個工作階段。
- **介面**：新對話的問句下方，以及對話第一則訊息上方（只出現一次，不是一則訊息，Claude 看不到），見 `docs/ux/screens.md`「組織帳號」。
- **App 端的檢查**（`features/claudeChat/org/companyAnnouncements.ts`）：最多看前 10 則、每則最多 10 000 字元；換行統一成 `\n`，去掉換行與 Tab 以外的控制字元、所有控制文字方向的字元（`Bidi_Control`）與落單的半個字元，截斷時不切開字元，去頭尾空白、空的與重複的不顯示。只當純文字畫出來（React 的文字節點，每段 `dir="auto"`），不解析 Markdown、HTML 或連結。
- **限制**：
  - 標題是「來自組織的公告」，沒有組織名稱：組織名稱不在任何公開的外掛介面裡（設定讀不到登入資訊）。
  - 有好幾則時，終端機每個工作階段隨機挑一則（第一次啟動時是第一則），外掛無從得知挑了哪一則，所以對話檢視全部列出。
  - 只用 `--settings` 與專案設定檔在 Claude Code 2.1.327 上實測過讀取、一分鐘內更新與移除；真實 Team 組織的 server-managed 公告（`isFromOrganization` 為真、標題是「來自組織的公告」）還沒有在真實帳號上看過，見 `docs/checklists/organizations.md`。

## 安全

- **下層的結論一定成立。** 使用者按允許之後，外掛帶著答案呼叫下層；下層拒絕就拒絕，下層要求再確認就再確認，使用者按拒絕就直接拒絕。外掛的測試以一個假的下層 hook 驗證這三條。這一點和組織無關：使用者自己在設定裡寫的檢查 hook 也因此會執行。
- **不替組織做決定。** Claude Manager 只放好目錄，不寫託管設定，也不在使用者設定裡排序外掛。
- **目錄歸 root 不是防線。** 帳號的 Linux 有免密碼 sudo（`docs/security.md`），Linux 裡的任何程式都能改寫這個目錄，寫進去的程式會排在組織的安全外掛之前。因此每次開啟 Claude 分頁都以這台電腦的內容為準重寫，並在發現被改動時通知。限制：同一段工作階段進行中被改動，要到下一次開啟分頁才會修復；而且能在 Linux 裡拿到 root 的程式，本來就能改動 Claude Code 本身。組織的管理員應該把這一點納入評估。
- **沒有連上對話檢視時外掛完全不動作，被監控的席位例外。** 組織啟用之後，外掛會在那台 Linux 的每個 Claude 工作階段載入（終端機分頁、`claudeN`、協作任務）。沒有 `CM_RENDEZVOUS` 時，每個 hook 都原樣往下傳，不註冊工具，也不加系統提示；外掛只會在工作階段開始時、之後每 60 秒查看一次監控記號在不在。
- **例外：被監控的席位（0.1.7 起）。** Claude Manager 監控的團隊席位有一個歸 root 的記號檔 `/etc/claude-manager/monitored`（`docs/monitoring-usage.md`）。記號存在、是 root 的一般檔案、群組與其他人不能寫入、上層資料夾都歸 root 且其他人不能寫入時，外掛不論有沒有連上對話檢視，都會把紀錄附加到監控 hook 用的同一個檔案 `~/.local/state/claude-manager/monitor-events.jsonl`：
  - 工作狀態：和監控 hook（`hook.py`）對同一個事件寫的內容相同，每行多一個 `"src":"cm"`，也就是事件名稱、工作階段 ID、資料夾最後一段名稱、工具種類與時間。
  - 用量：每個主回合結束時一行（額度用了多少、何時重置、回合數 1、這個回合的估算金額），工作階段開始時讀得到額度的話再一行。
  - 不寫提示、回覆、工具輸入輸出、路徑或檔案內容。寫入失敗一律忽略，不改變任何 hook 的結果，也不讓工作階段等待（工作階段結束時最多等 0.5 秒讓最後一行寫完）。
  - 記號移除後最多 60 秒內停止寫入；附加寫入的小程式每次寫入前也會再檢查一次記號。
  - 同一個 Claude Code 行程載入兩份 `cm`（`--plugin-dir` 一份、託管的外掛目錄一份）時，只有一份會寫：先把環境變數 `CM_MONITOR_WRITER` 設成「工作階段 ID＋自己的隨機 ID」的那份。這個變數因此也會出現在工作階段之後啟動的程式的環境裡。
  - 詳細的事件對應見外掛的 `README.md`〈Monitor mode〉。

## 驗證

- 自動測試：App 與橋接程式在 `apps/desktop` 執行 `pnpm check`（含 `pnpm test:guest`）；外掛執行 `pnpm test:plugin`（就是 `claude plugin test`，需要本機有 Claude Code，所以不在 `pnpm check` 裡）。App 的測試另外確認出貨的外掛檔案清單完整、版本一致。
- 模擬環境：開發頁的「組織帳號」情境可以看到每一種畫面。
- 真實的 Team 帳號：清單在 `docs/checklists/organizations.md`。客戶在 Claude Code 2.1.325 上實測過「提問」；計畫核准、權限詢問、被拒絕與再確認還沒有在真實帳號上驗證。

## 已知限制

- 行為依據是 Claude Code 2.1.325。CLI 更新後要重新確認，尤其是「組織外掛庫的外掛能不能進入組織層」這一點可能改變。
- 外掛判斷不出工作階段是否在託管設定之下時（`managed` 是 `null`），說明列要等第一次有詢問被越過才出現。
- 管理員還沒設定時，權限詢問的卡片會比終端機的詢問晚約 6 秒出現；使用自動模式而且判斷超過 6 秒時，可能短暫誤報。
- `attention` 沒有帶工具呼叫的識別碼，App 以「下一個事件」判斷它結束：同時有其他工具結束時卡片可能提早消失，在終端機核准一個執行很久的指令後切回對話，卡片會留到指令結束。
- 外掛怎麼得知自己的層級只在外掛的測試工具裡驗證過。真實工作階段若讀不到，`tier` 是 `null`：說明列要等第一次有詢問被越過才出現，組織啟用後仍會傳 `--plugin-dir`（只多一行警告）。
- 對話檢視支援的 Claude Code 最低版本提高到 2.1.325（外掛新用到的介面只在這一版驗證過）；較舊的版本在自動更新之前會使用終端機。
- 只在 Linux VM 上使用；Windows 主機的帳號同樣是 Linux VM，行為相同，但還沒有實測。
