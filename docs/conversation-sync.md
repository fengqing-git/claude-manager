# 對話同步：一份對話庫，所有帳號和這台電腦共用

多個帳號（和這台電腦自己的 Claude Code）在同一個專案工作時，任何一處開始或續寫的對話，其他地方立刻看得到、接得下去。取代舊的三種做法：帳號間的對話池、整個交給 Mac、以及逐檔複製合併的「同步共用資料夾的對話」（`docs/project-sessions.md`）。

## 使用者看到的樣子

- **預設開啟。** 新帳號和升級後的既有帳號都開著；設定 › 對話有一個總開關「同步對話」，每個帳號也能各自關掉。升級後第一次打開 App 時說明一次：現在各帳號在共用資料夾裡的對話會互通。
- **範圍是共用資料夾。** 帳號只看得到它能存取的共用資料夾（含子資料夾）裡的對話；其他資料夾、這台電腦上沒分享給它的專案都看不到。帳號在自己 Linux 裡、共用資料夾以外的地方開的對話只屬於那個帳號。
- **雙向。** 帳號的對話也出現在這台電腦的 `claude --resume`；這台電腦的對話出現在帳號的 `/resume` 和 App 的對話列表。
- **即時。** 不是定時複製：大家讀寫的是同一份檔案，寫下去其他地方下一次讀就看得到。
- **完整。** 主紀錄、子代理的對話（`<id>/subagents/`）、存在檔案裡的工具輸出（`<id>/tool-results/`）、標題（`<id>/custom-title.json`）和專案記憶（`memory/`）都在同一份裡。
- **來源與使用中。** App 的對話列表標出每段對話從哪裡開始（這台電腦或哪個帳號），以及現在是不是正開在某處。要續聊一段正在別處使用的對話時，詢問「分岔成新的對話」（`--resume <id> --fork-session`）或「仍要接手」。
- **狀態看得到。** 設定頁顯示每個帳號是否同步中、看得到幾個專案的對話，出錯時說原因。同步出問題不會停掉帳號的 Linux：那個帳號暫時只用自己的對話，並顯示原因。

## 架構

### 對話庫

這台電腦的 Claude Code 對話資料夾就是對話庫：macOS 的 `~/.claude/projects`、Windows 的 `%USERPROFILE%\.claude\projects`（`CLAUDE_CONFIG_DIR` 設定時用它下面的 `projects`）。這台電腦的 Claude Code 直接讀寫它，帳號經由 Claude Manager 自己的檔案伺服器讀寫它，所以只有一份。

### 對話檢視

每個開著同步的帳號，檔案伺服器多提供一個分享 `conversations`，Linux 把它整個掛在 `~/.claude/projects`。它不是普通資料夾，而是依名稱決定每個專案資料夾放在哪裡的檢視：

- **私人區**：`<資料夾>/instances/<id>/conversations/`，這個帳號自己的。
- **對話庫**：上面那份，只露出這個帳號能用的專案。

第一層的每個名稱是 Claude Code 的專案代碼（工作目錄每個非英數字元換成 `-`，過長時截斷加雜湊，見 `host_sessions/records.rs` 的 `project_key`）。對每個共用資料夾 F，`guest(F)` 是 Linux 裡路徑的代碼，`host(F)` 是這台電腦上路徑的代碼（macOS 兩者相同；Windows 是 `C--…` 對 `-mnt-cm-host-c-…`）。名稱 N：

1. N 等於 `guest(F)` 或以 `guest(F) + "-"` 開頭（取最長的 F），對應對話庫裡的 H = `host(F)` + N 的其餘部分：
   - H 已存在：確認它屬於 F（取其中對話紀錄的 `cwd`，必須在 F 之內，以這台電腦或 Linux 的寫法都算；沒有紀錄的資料夾視為屬於）才露出為 N。確認結果依資料夾記住。代碼會撞名（`/a/b-c` 和 `/a/b/c` 都是 `-a-b-c`），所以不能只比對名稱。
   - H 不存在：在 Linux 建立 N 時建在對話庫的 H。
   - 不屬於 F：N 落在私人區，對話庫那份不露出。
2. 其他名稱都在私人區。
3. 同名時對話庫優先；兩邊都有的情況只會來自搬移，搬移時就合併掉。

列出第一層時合併兩邊。第一層的改名一律拒絕。第一層以下就是那個資料夾本身，照一般分享處理。

檢視的共用資料夾就是交給帳號的那些（`docs/data-model.md`〈共用資料夾規則〉）。當下不能用的資料夾（例如外接磁碟還沒掛上）不在裡面，它的專案在 Linux 裡看不到，接續在那裡開始的對話時 Claude Code 會說 `No conversation found with session ID`；App 的對話列表在這台電腦依目前的資料夾計算，可能已經列出它。資料夾能用後約 5 秒內，執行中的帳號自己掛上，檢視的規則跟著在檔案伺服器內更新：daemon 還沒交給帳號的由 daemon 補交，已經交給帳號、只是帳號開機時剛好不在的，由帳號重新套用。

### 不讓帳號刪掉大家的對話

帳號的 Claude Code 可能有保留期限（`cleanupPeriodDays`，公司版可能由管理員強制設很短），會在啟動時刪舊對話。對話庫是大家的，所以經由檢視：

- 刪除或以改名移走、覆蓋任何 `*.jsonl` 一律拒絕（`EPERM`）。
- 刪除第一層的專案資料夾一律拒絕。
- 其他檔案（標題、工具輸出、記憶）照常可以改、可以刪。

私人區沒有限制。這台電腦自己的 Claude Code 不經過檢視，照它自己的設定清理。

### 來源

檔案伺服器在對話庫裡新建 `<專案>/<uuid>.jsonl` 時，把 `{"session","project","account","at"}` 加一行到 `<資料夾>/instances/<id>/conversation-origins.jsonl`。背景服務讀這些紀錄回答「這段對話從哪裡開始」；沒有紀錄的就是這台電腦開始的。

### 使用中

Claude Code 把開著的工作階段登記在各自機器的 `~/.claude/sessions/<pid>.json`（`sessionId`、`cwd`、`status`、`updatedAt`）。要續聊時，背景服務查這台電腦和每個執行中帳號的登記，行程還在的就算使用中，並回報在哪裡、是否正在回覆。桌面版 Code 分頁的 Claude Code 一樣登記；帳號 Linux 的小幫手把它標成 `cmDesktop`（判斷見 `docs/delegation.md`〈從桌面版派工〉），`conversations.inUse` 的那一處帶 `desktop: true`，App 寫成「X 的桌面版」。

### 搬移（升級）

帳號第一次以新版掛上檢視時，把 Linux 裡原有的 `~/.claude/projects` 逐項搬進檢視：

- 不覆蓋已存在的檔案，跳過 0 位元組的檔案（舊做法留下的佔位檔）。
- 同一段對話兩邊都有、而 Linux 那份較長且開頭相同時，補上多的部分。

完成後留下標記，之後不再重做。每次搬完（不論成敗）都把結果寫到 `~/.claude/.cm-conversations-migration.json`（`failed`、`complete`，或 `error`），沒搬完的下次開機再搬。舊對話池和舊的逐檔同步暫存區依同樣規則併入。舊的封存與衝突副本保留原處、不刪。

### 狀態

`conversations.status` 回答每個帳號 `{instance, state, projects, error, problem}`，設定 › 對話依此顯示：

- `state`：`off`（總開關或帳號自己的開關關著）、`stopped`（Linux 沒在執行）、`syncing`、`failed`（檢視沒掛上，帳號暫時只用自己的對話）。
- `projects`：檢視第一層的專案資料夾數，和檔案伺服器列出的一樣：對話庫裡有對應名稱、而且對話紀錄確認屬於共用資料夾的（每個資料夾最多讀 3 份紀錄的前 64 KiB），加上私人區的，同名只算一次。在這台電腦上計算，記住 10 秒；算不出來時是 `null`。
- `error`／`problem`：每次套用共用資料夾時記下檢視的結果。這台電腦或帳號自己的對話資料夾不能用是 `folderUnavailable`；檔案伺服器沒提供或 Linux 沒掛上是 `notMounted`（掛載腳本失敗時再讀一次 mountinfo，檢視其實已掛上就不算）。搬移結果沒完成時 `problem` 是 `migrationIncomplete`，`state` 仍是 `syncing`。`error` 是一句英文說明加上原始訊息，介面依 `problem` 用自己的語言說明，原文放在「詳細資訊」。
- 一個帳號問不到（4 秒）或算不出來，只影響它自己那一筆。

## 標題、置頂與刪除對話

對話列表的右鍵選單（`docs/ux/screens.md`〈對話列表〉）可以重新命名、置頂與刪除對話。

- **標題與置頂**存在 App 的資料庫（`conversation_labels`，以帳號與 Claude Code 的工作階段 id 為鍵），不寫進 Claude Code 的檔案；重開 App、其他視窗都一樣，刪除帳號時一起刪掉。沒有自訂標題時，列表依序用 Claude Code 自己的標題（`/rename` 的 `custom-title`、子對話開始時給的標題、Claude Code 產生的 `ai-title`／`summary`，經分頁的 bridge 讀 `read_title`）、第一則訊息（去掉 `<pasted_content>`、`<system-reminder>`、指令標籤、`[Image #1]` 等不是使用者打的字），最後才是資料夾名稱。
- **刪除**由背景服務做（`conversations.delete`），只刪名字是這個工作階段 id 的東西，id 先確認是 UUID 並轉成小寫（Claude Code 的寫法，大小寫不分的磁碟上也對得上「開著」的檢查）。先刪帳號 Linux 裡的，再刪這台電腦上的；兩邊都先刪其他東西、最後才刪紀錄（`<id>.jsonl`），所以中途失敗時對話還在列表裡，再刪一次就會完成。Linux 經檢視刪不掉的對話庫紀錄（`EPERM`，`<id>/subagents/` 裡子代理的紀錄也是）不算失敗，連同所在的 `<id>/` 留給這台電腦刪；其他失敗在背景服務的紀錄檔記下是哪一類項目與錯誤名稱（不含路徑）：
  - 這台電腦：檢視掛著時，對話庫裡這個帳號看得到的專案資料夾（名稱對得上共用資料夾，而且紀錄的 `cwd` 在共用資料夾裡）與帳號私人區的 `<id>.jsonl` 和 `<id>/`（子代理、工具輸出、標題），以及舊做法留下的 `host-project-sessions/archive/conflict-{host,vm}-<id>.jsonl`。專案資料夾本身、其他對話、`memory/` 都不動；連結只刪連結本身。
  - 帳號的 Linux（以使用者身分執行的 helper）：`~/.claude/projects/*/<id>.jsonl` 與 `<id>/`（同步關閉時紀錄在這裡）、`file-history/<id>`、`session-env/<id>`、`tasks/<id>`、`todos/<id>-*.json`、`debug/<id>.txt`。`history.jsonl` 等共用檔案不改。
  - App：標題、置頂、子對話連結（兩個方向，`conversation_links`），以及歷史清單裡的那一列。
- 對話還開著時不刪：這台電腦的 Claude Code 或其他帳號開著時回 `conversation_in_use`，請使用者到那裡結束；只有這個帳號的 Linux 開著（例如就是這個分頁）時，使用者同意後先結束那裡的 Claude Code（SIGTERM，5 秒後 SIGKILL）再刪。帳號的 Linux 沒在執行時不能刪。
- 問不出是否開著（這台電腦的登記讀不了、執行中的帳號 5 秒內沒回答或出錯）就當作開著，回 `guest_unreachable`（`place`、帳號時加 `name`），不刪。
- Linux 裡「開著」的判斷，列出與結束用同一個：登記的行程還在、命令列是 Claude Code，而且不是在登記寫下之後才啟動的（依 utmp 的開機紀錄換算，時鐘事後被往前調也不會誤判；判斷不了就當作還開著）。帳號重新開機後被別的行程拿去的編號因此不算開著，也不會被結束。
- 子對話是各自的對話，不會一起刪除；Worktree 與裡面的檔案也保留。這台電腦自己的 Claude Code 為這段對話留的檢查點（`~/.claude/file-history/<id>` 等，只有在這台電腦續聊過才有）不刪。

## 對話列表

`conversations.index` 給一個帳號的整份對話列表（App 的側欄），依專案資料夾分組。只讀 Claude Code 的紀錄，不寫。

- **來源。** 讀帳號的 Claude Code 實際在用的那一份。Linux 掛著檢視時，以及帳號停止而同步開著時（下次開機掛上的就是它），在這台電腦讀：對話庫裡這個帳號的檢視會露出的專案資料夾（和檔案伺服器同樣的名稱與歸屬規則，資料夾的歸屬依資料夾記住），加上帳號的私人區，同名時對話庫優先；共用資料夾由目前的設定算出，不必等 Linux。Linux 執行中但檢視沒掛上（同步關著、還沒套用或掛載失敗，Claude Code 用的是 Linux 自己磁碟上的對話），以及帳號停止而同步關著時，問執行中的 Linux（以使用者身分執行的 helper 走 `~/.claude/projects`，有 `CLAUDE_CONFIG_DIR` 時用它），成功的結果存到 `instances/<id>/conversation-index.json`（0600，整檔取代，列表有變才寫），Linux 停止或問不到時給這份（`saved`），從沒問過時是 `unknown`。掛載狀態用上一次套用共用資料夾記下的結果，不為此另外問 Linux。刪除的對話立刻從這份列表（記憶體與檔案）拿掉，刪除前就開始的列表晚到也不會把它帶回來。
- **哪些是對話。** 只看專案資料夾裡的 `<uuid>.jsonl`（不跟隨連結，`subagents/` 等不算），同一個 id 出現兩次時取較新的。這台電腦上，專案資料夾以不跟隨連結的方式打開，紀錄相對於打開的資料夾列出與開啟，讀之前再打開一次時也要是列出時那一個，所以列出後換成連結或別的資料夾都讀不到別處（Windows 沒有這種開法，照舊依路徑拒絕連結）。解析不了的行（不是 JSON、巢狀過深）略過；Linux 裡整份讀不了的紀錄這次不列、下次再讀，其他照常列出。開頭最多讀 1 MiB 找 `cwd`、`timestamp` 與第一則使用者打的訊息（規則同 `history.py`，標題規則同 `promptTitle.ts`），結尾最多讀 4 MiB 找 `custom-title`／`ai-title`／`summary`。沒有人打過字也沒有自訂標題的不算；沒寫 `cwd` 的取同一個專案資料夾裡最新一段有寫的，仍沒有就略過（資料夾名稱無法還原成路徑）。對話庫裡的對話還要 `cwd` 在共用資料夾內才算這個帳號的。
- **專案。** `cwd` 在共用資料夾裡時換成這台電腦的路徑（Windows 從 `/mnt/cm-host/…` 換回 `C:\…`），否則是只在 Linux 的（`isLinuxOnly`）。`<repo>/.claude/worktrees/<名稱>` 底下開始的對話歸到 `<repo>`（`worktree` 帶名稱），但只在 `<repo>` 也在同一個共用資料夾裡時。
- **排序。** 對話依紀錄的修改時間新的在前，最多 5000 筆。專案先列使用者還沒排過的（依最近活動），再依使用者拖曳的順序（`conversation_project_order`，`conversations.arrangeProjects`）；排過但已沒有對話的不列。
- **其他欄位。** 來源依〈來源〉的紀錄；子對話的上層與開出來時的標題來自 `conversation_links`（`conversations.link`）；「開著」只在帳號執行中時問 Linux 的登記，最多等 1.5 秒，否則用上一次的答案。
- **背景執行。** Claude Code 每筆紀錄的 `entrypoint`：`claude -p` 與 Agent SDK 寫 `sdk-…`，有人開著的寫其他值（`cli`、`claude-desktop`…）。讀到的紀錄（開頭到第一則訊息、結尾 4 MiB、長大時新增的部分）至少一筆有、而且全是 `sdk-…` 時標 `isHeadless`（委派任務、腳本、驗收測試），之後有人接著聊就不再是；只認紀錄本身的欄位，訊息內容裡的不算，沒有 `entrypoint` 的舊紀錄不算。列表照樣列出，App 預設隱藏。
- **速度與上限。** 每份紀錄依長度、修改時間與 inode 記住讀過的結果，只長大的紀錄只讀新增的部分，沒變的只列目錄與 stat。在這台電腦讀時連這些也省下：讀取的兩個資料夾（對話庫的 `projects` 與帳號的私人區）在有列表從它們讀時受監看（macOS 的 FSEvents、Windows 的 `ReadDirectoryChangesW`，和 git 防護同一套 `cm_platform::folder_events`），每次建列表前先要系統交出還沒送出的事件；上次讀取開始之後，專案資料夾、其中的紀錄與資料夾本身都沒有事件，共用資料夾也沒變時，直接用上次讀到的結果。更深處的檔案（`<id>/subagents/`、工具輸出）不算。資料夾監看不了、事件遺失、資料夾被搬走或換掉、上次讀取超過 60 秒、讀不完或有東西讀不了時，照舊整個重讀；10 分鐘沒有列表用到的資料夾就停止監看。每次最多花 10 秒讀紀錄，讀不完或有資料夾讀不了時 `isPartial`，下一次接著讀。問 Linux（開著哪些、從 Linux 讀時的列表）每個帳號最多 10 秒一次，由帳號 Linux 裡每次開機一個的常駐查詢 helper 回答，不必每次啟動 Python；它出錯時那一次改用原本的一次性指令（`docs/instance.md`〈對話查詢 helper〉）。列表時只讀上次之後變了的紀錄。
- **通知。** 用戶端 10 分鐘內要過列表的帳號，背景服務每 4 秒重建一次（在這台電腦讀時，資料夾沒有變動就沿用上次讀到的結果，見〈速度與上限〉。2026-11-19 實測 125 個專案資料夾、7,500 份紀錄，release build：第一次 133 ms，整個重讀每次 18～22 ms，沿用每次約 0.3 ms（偶爾 1.6 ms），另外組成列表與比對約 1.5 ms；所以列表在這台電腦上讀而且有人看時，從約占一顆核心 0.5%～0.6% 降到約 0.08%，其中約四成是每 60 秒一次的整個重讀。量法見 `host_tests.rs` 的 `warm_rescan_cost`）：有對話出現、消失、改標題、換資料夾或不再是背景執行時立刻送 `conversations.indexChanged`，只有時間或「開著」變了時 20 秒最多一則。排序、連結與刪除對話也會送；帳號啟動或停止不送（用戶端依帳號狀態自己重讀）。

## 舊做法的去留

- 移除：逐檔掛載與佔位檔（`cm-session-mount`）、Linux 端的合併（`cm-session-sync`）、背景服務每 2 秒的複製（`host_sessions`）、帳號間對話池、整份交給 Mac。
- 舊的 `share_sessions`、`share_with_mac` 欄位保留在資料庫以便降版，不再使用；`sync_host_sessions` 改名為對話同步的開關，預設開。
- CLI：`cm create/edit --conversation-sync on|off`；`--sync-host-sessions` 保留為同義。

## 第一階段不包含

- `~/.claude/file-history/<id>/`（`/rewind` 的檢查點）、`todos`、`tasks`、`plans`、`history.jsonl`、`paste-cache`：仍是各自一份。換地方續聊時對話完整，但不能 `/rewind` 到別處做的檢查點。
- 訊息內容裡的路徑不改寫。

## 完成標準

自動測試：

- 檔案伺服器：名稱規則（含撞名的兄弟資料夾、過長代碼、Windows 對應）、列出合併、禁止刪除與移走、來源紀錄。
- 狀態：專案數（歸屬檢查、撞名的兄弟資料夾、連結不跟隨）、掛載失敗與搬移結果的說明、一個帳號出錯不影響其他帳號、設定頁的每種狀態。
- Linux 掛載計畫與搬移、背景服務的設定與使用中查詢、前端。

這台 Mac 上實測（Demo、Demo1 和這台電腦）：

1. Demo 在共用資料夾開始的對話，2 秒內出現在 Demo1 的 `/resume`、App 的對話列表和這台電腦的 `claude --resume`。
2. 用過子代理和長工具輸出的對話，在 Demo1 續聊時那些檔案都在。
3. Demo 在自己 Linux 裡（共用資料夾外）的對話，Demo1 和這台電腦都看不到。
4. 這台電腦上沒分享給 Demo 的兄弟資料夾（名稱撞代碼）的對話，Demo 看不到。
5. 在 Demo 刪對話庫裡的對話紀錄被拒絕，這台電腦的那份不變。
6. Demo 的 Linux 重開後一切照舊。
7. Demo 開著的對話，在 Demo1 的 App 續聊時出現「使用中」詢問；分岔產生新對話，接手照常續聊。
8. 對話列表的來源標示正確。
9. 升級搬移前後，各處的對話數量與內容不少。

Windows：發布前在 Windows 測試電腦以同樣步驟實測。
