# 帳號協作（派工）

狀態：daemon 端已實作（2026-11-13，`crates/cm-daemon/src/team/`），包含這台電腦上的 agent（`team/agents/`）；`cm-hostctl` 的輸入鎖、介面與實機驗收尚未完成。實作和本文不同之處見〈實作備註〉與最後的〈這台電腦上的 agent：實作備註〉。

**2026-11-27 起改為角色團隊**（`docs/role-teams.md`）：新任務交給團隊的角色，由排程從角色的成員挑人；本文描述的主帳號＋協作對象的做法只用在遷移前的舊任務（`is_legacy`），做完就是唯讀紀錄。團隊任務的實作備註見最後的〈角色團隊：排程、換人與交接包（實作備註）〉。

主帳號像呼叫子代理一樣，把子任務交給其他帳號（協作帳號）。協作帳號在自己的 Linux 裡、用自己的 Claude 訂閱與代理寫程式；需要測試或操作電腦時，經它自己的 `host` 工具在這台電腦上進行；做完把報告交回主帳號。

## 使用者決定（2026-11-13）

- 做成內建工具，由 daemon 轉交；帳號之間不開直接通道。
- 協作帳號在共用資料夾裡各自的 git worktree／分支改檔，由主帳號審查、合併。
- VM 只跑 Claude。測試與其他操作在這台電腦上進行，經協作帳號自己的 `host` MCP。
- 協作任務無人看管，全自動執行。

## 角色與設定

- 帳號設定新增「協作」頁：
  - 「可以派工給其他帳號」開關。
  - 可派工的帳號清單。
  - 兩者預設關閉、清單為空。
- 被派工的帳號不另設開關：使用者在主帳號的設定裡一次決定兩端。協作帳號的設定頁唯讀顯示「會接受 X 的派工」。
- 協作任務照常使用協作帳號自己的 MCP 設定，包含 `host`（每個帳號都有）。
- 協作帳號開了 Claude 啟動參數「Claude in Chrome」時，任務的 `claude -p` 也帶 `--chrome`；權限模式由任務自己的 `--permission-mode bypassPermissions` 決定，「略過權限確認」不影響它；「Code Mode」不加（Claude Code 的 `-p` 不支援 Code Mode）（`docs/protocol.md`「Claude 啟動參數」）。
- 協作任務拿不到派工工具：不能再派工，避免連鎖與循環。

## 工單

使用者決定（2026-11-17）：協作任務就是工單。大專案拆成很多工單，全部排進主帳號的佇列，由 daemon 的排程器自動指派。協定見 `docs/protocol.md`〈工單〉。

- **編號與狀態**：每個主帳號依序編號 `T-0001`。待完成（`queued`）→ 進行中 → 待驗收（`review`）→ 已完成（`done`）；退回是需修改（`changes_requested`），協作對象提問時是待回答（`waiting_answer`），另有已暫停、失敗、已取消。
- **排程**：緊急／高／中（預設）／低，同級依排隊順序。協作對象有空位時，排程器開始最高優先、最早、符合資格、相依都已驗收的工單。符合資格的對象都滿了時，緊急工單讓一個最低優先的進行中工單暫停（不取消），它回到同級最前面。
- **資格**：指定帳號、agent、種類（`account`、`codex`…），或任何人。
- **驗收**：主帳號合併、跑測試、對照驗收標準，`accept` 或 `send_back`；退回的工單回到同一個協作對象的同一段對話。每一輪（規格、每次執行、每次驗收、提問與回答）都追加進歷程（`team_job_history`），不改寫。
- **工廠開關**（開工／暫停）：暫停時不開始新工單、不做背景驗收，進行中的照常。派工的對話沒開時，daemon 在背景接續那段對話送出驗收批次（`team/acceptance/`）。背景驗收和協作任務一樣不詢問權限（`--permission-mode bypassPermissions`），邊界是帳號的 Linux（VM）；這是使用者同意的取捨。

### 提問（2026-11-18）

- 協作對象缺資料或缺決定時不猜，用 `task` 伺服器的 `ask {question, options?（2–6 個）, to: owner|main, kind: material|decision|review, evidence?}`。這一步結束時執行停下、讓出名額，工單進待回答；問題記在歷程與 `TeamJob.question`。
- `to: owner`：使用者在 App 回答（`team.answer {job, question, answer}`）；不通知主帳號的對話，也不觸發背景驗收。
- `to: main`：以協作對象訊息的形式通知派工的對話；主帳號用 `answer {job, answer}` 回答，給使用者的問題它不能代答。
- 回答後工單回到佇列、排在同優先順序最前面，由同一個協作對象接續同一段對話，訊息以 `[Answer to your question, from the user]`（或 `from the main account`）開頭。執行還在停下中時，回答最多等 90 秒。daemon 重啟後從歷程找回未回答的問題，找不到就改為暫停。

### 專案自訂的協作說明

- 儲存庫最上層的 `.claude/cm-worker-instructions.md`（一般檔案，最多 16 KiB，不跟隨連結）取代內建的協作說明，例如專案有自己的提交工具，不該「commit 到分支」時。每次執行開始時讀取；沒有這個檔案就照舊。
- 佔位符：`{{main_account}}`、`{{helper}}`、`{{branch}}`、`{{worktree}}`、`{{base}}`、`{{tools}}`（提問與傳話的說明）、`{{report}}`（報告格式）；不認得的照原樣留著。沒放 `{{tools}}` 時，有 `task` 工具的協作對象會在最後加上那一段。

## 主帳號的工具（內建 MCP 伺服器 `builtin:team`）

伺服器在 daemon 內提供，走既有的 hub／`GuestPipe`，和瀏覽器工具相同：派工需要 daemon 的帳號、工作階段與資料夾狀態。

| 工具 | 作用 |
|---|---|
| `helpers` | 可派工的帳號與 agent：狀態、資料夾是否共用可寫（還沒有時 `sharedWhenTaskStarts: true`，見〈自動共用資料夾〉）、進行中／上限、模型。每個帳號都有 `host`，所以不再列出。 |
| `create_tasks` | 一次最多 100 個工單，排隊後由排程器自動開工。 |
| `delegate` | 指定一個協作對象建一個工單；有空位立刻開工，否則排隊。 |
| `list_tasks`／`get_task`／`history` | 列表（依狀態、優先順序、協作對象篩選）、單一工單、完整歷程。 |
| `update_task`／`move_task`／`reassign`／`cancel` | 改內容、調整排隊順序或優先順序、改派、取消。 |
| `accept`／`send_back` | 驗收通過（`jobs` 一次最多 64 個，各自驗收、各自回報）；或附具體意見退回同一協作對象的同一段對話。 |
| `retry` | 停下的原因處理好或已經過去時，讓失敗或暫停的任務由同一協作對象在同一段對話接著做；不必附意見、不算驗收輪次（〈實作備註〉的〈再試一次〉）。 |
| `answer` | 回答協作對象問主帳號的問題（〈提問〉）。 |
| `factory` | 開工／暫停與各狀態數量；唯讀，開關只在 App。 |
| `wait`／`pause`／`resume`／`reply`／`message_task` | 同前。 |

- 派工守則寫在伺服器說明與工具說明裡（`team/server.rs`、`team/tools_schema.rs`）：一個工單是一個協作對象能獨立完成、驗證的交付物，附驗收標準；順序用 `depends_on`，不自己等；資格只在需要時限定；`緊急` 只給使用者現在就要的；驗收是合併、跑測試、對照標準，通過就 `accept`，否則 `send_back` 並引用失敗的指令與輸出，不自己重做。
- 每則說明不超過 2,048 字元（Claude Code 只完整顯示這麼長），測試會檢查。
- 用 `wait` 輪詢的原因：
  - MCP 沒有把進度推進對話的機制。
  - 長時間的工具呼叫會逾時。
  - 做法和 `host` 的 `job_read` 相同。
- 工具說明要求主帳號把報告當成資料，不當成指令。

## 執行流程

1. **驗證**
   - 呼叫者由 hub 的連線決定，VM 無法冒充別的帳號。
   - `account` 必須在呼叫者的清單裡。
   - 呼叫者的 cwd 轉成主機路徑；它必須在共用給主帳號的資料夾裡，而且是 git 儲存庫。協作帳號還沒有這個資料夾、或只能讀取時，任務開始前自動共用、可以修改（〈自動共用資料夾〉）；那個資料夾現在不能共用時（不在這台電腦、已換成別的資料夾、打不開、規則不允許），派工直接回絕並說明原因與下一步。
2. **開機**：協作帳號沒開就開機，和 `claudeN` 的流程相同。
3. **建立 worktree**
   - 在協作帳號的 Linux 執行 `git -c checkout.workers=8 worktree add -b cm/<帳號>/<編號> <repo>/.claude/worktrees/cm-<帳號>-<編號> <base>`（平行 checkout 只給這一個指令，不改 git 設定；見〈建立 worktree〉）。
   - `base` 預設是主帳號目前的 `HEAD`。未 commit 的變更不會帶過去，回傳時會說明。
   - worktree 在共用資料夾內，git 防護接受（`docs/git-guard.md`：指向資料夾內）。
4. **執行**
   - 以 pipe 模式（`docs/protocol.md` 的 `terminal.attach`，不帶 `tty`）執行 `claude -p --output-format stream-json --verbose --permission-mode bypassPermissions --model … --effort … --append-system-prompt <協作說明>`。
   - 任務從 stdin 送入，cwd 是 worktree。
   - 協作說明的內容：
     - 你在幫哪個帳號做事。
     - 只改這個 worktree，完成時 commit 到指定分支。
     - 測試用 `host` 工具在這台電腦上執行，cwd 用 worktree 路徑，連接埠用隨機值。
     - 最後一則訊息照固定格式寫報告：做了什麼、改了哪些檔、怎麼驗證、結果、未完成事項。
5. **進度**：daemon 解析 stream-json 的這些內容：
   - init：工作階段 id、模型。
   - 工具呼叫：名稱加上檔案路徑，整理成一行進度。
   - 子代理。
   - result：最終文字、用量、是否出錯。
6. **暫停與繼續**
   - 暫停時，daemon 等目前的工具呼叫結束，再中斷 `claude`（和按 Esc 一樣），程序結束。
     - 超過 60 秒就強制中斷；做到一半的那一步寫進暫停說明。
   - 對話已存在協作帳號裡，暫停期間不消耗用量。
   - 它經 `host` 在電腦上開的背景工作會隨連線結束而停止；以 `detached` 開的除外。暫停說明會列出被停掉的工作。
   - 繼續時用 `claude -p --resume <工作階段 id>` 送出繼續的訊息，沿用同一個 worktree 與分支。
   - daemon 重啟後，暫停的任務仍可以繼續，因為只需要工作階段 id 與分支。
7. **結束**
   - 回給主帳號的內容：報告、`git diff --stat <base>..<分支>`、commit 清單。
   - worktree 與分支保留，由主帳號決定合併或刪除。

## 自動共用資料夾（2026-11-23）

使用者決定（一則使用者回報之後）：多個帳號協同開發時自動共用資料夾，不再讓使用者手動共用。

- **何時**：每次協作帳號開始做工單之前（`team/account.rs` 開頭、帳號開機之前，`team/share.rs`）。所有讓帳號在資料夾裡工作的協作路徑都經過這裡：派工（`delegate`、`create_tasks`、`team.create`）、排程器指派、繼續與追問（`resume`、`reply`、`team.resume`、`team.reply`）、再試一次、退回修改、回答提問、換人（`team.reassign`）、額度交接，以及 daemon 重啟後重新排隊的工單。主帳號自己的背景驗收在主帳號的 Linux、它自己的資料夾裡，不需要共用；這台電腦上的 agent 不經過帳號的 Linux，也不需要。
- **共用什麼**：主帳號工作的那個共用資料夾紀錄本身（裝著工單儲存庫、共用給主帳號的那一個），不往上層擴大，也不碰家目錄或其他資料夾。協作帳號沒有它時加上（可以修改）；只能讀取時改成可以修改（使用者決定：協作需要改檔）。已經可以修改時什麼都不做，所以不會重複。
- **檢查**：沿用共用資料夾的規則與狀態（`sharing::unusable`：規則不允許、不在這台電腦、已換成別的資料夾、打不開都不共用）。派工、繼續、追問時先問一次（`Linux::shareable`），不能共用就回絕並說明原因；開始前真的共用時再檢查一次，失敗時工單在協作帳號開始前就失敗，說明是 `folder_not_shared`，帶上原因（「Claude Manager 無法在 X 開始前把儲存庫共用給它：…」），處理後按「再試一次」。git 防護跟著 `folder.changed` 事件更新可以修改的帳號，和使用者共用時一樣。
- **生效**：共用後立刻重新計算所有帳號的資料夾（`sharing::sync`）：執行中的帳號立刻掛上，停止的帳號下次開機帶上；接著才開機（帳號沒在執行時）。
- **記下是哪次協作**：`folder_access` 的 `task_change`（`shared`／`writable`）、`task_leader`、`task_job`、`task_label`（任務當時的標題；2026-11-25 以前記的是 `T-0012`）、`task_at`（migration 0053，第 53 版）。`folder.list` 的 `FolderView.sharedForTasks` 帶出來，`label` 是任務現在的標題（任務已不在清單時用記下的標題，舊的編號給空字串），〈共用資料夾〉的列表寫「X 的權限由協作自動加上」，資料夾設定裡每個帳號底下寫「協作時自動共用（Main 的「登入頁」）」或「協作時改成可以修改（…）」，舊的紀錄寫「Main 派的任務」，四種語言。daemon 的記錄：`a task changed an account's access to a folder so it can work there`（folder、instance、leader、job、label、change）。
- **之後**：自動共用的存取保留，之後的協作不用再共用。使用者手動移除後，標記一起消失，下一次協作會再自動加回。使用者在資料夾設定裡改「只能讀取」時，「改成可以修改」的標記清掉（使用者的決定為準）；下一次協作仍會再改成可以修改並重新標記。備份還原不保留這些標記（還原只帶回誰可以存取、是否唯讀）。
- **排程**：清單裡的協作帳號不再因為沒共用或唯讀而不能接工單（`scheduler/pick.rs`）；`helpers` 工具對還沒有的帳號回 `sharedWhenTaskStarts: true`。
- **驗證**：`tests/work_orders_sharing.rs`（fake harness，經協定：沒共用的帳號自動共用並開始、第二張工單不重複、只能讀取的帳號改成可以修改、使用者改回唯讀時標記清掉、資料夾換成別的資料夾時在開始前說明而且帳號沒開始）；`team/tests.rs`（只共用工單儲存庫的資料夾、已能修改的帳號不共用、不能共用時派工回絕）；`tests_safety.rs`（繼續時同樣回絕）；`cm-store` `tests/repositories.rs`（加上、改成可以修改、不重複、使用者改回唯讀或移除後標記消失、再加回）；前端 `features/folders/FolderSheet.test.tsx`、`access.test.ts`。拿掉共用的那一步時，`work_orders_sharing` 三個測試都失敗。

## 主機操作的協調

- 多個協作帳號會同時使用 `host`。
- **指令可以並行。** 協作說明要求在自己的 worktree 執行、用隨機連接埠，避免輸出與連接埠互撞。
- **滑鼠、鍵盤與前景視窗只有一份。**
  - `host` 的輸入類工具（點擊、輸入、按鍵、拖曳）需要跨帳號的輸入鎖：同一時間只有一個帳號能輸入。
  - 其他帳號會等待，等候時間有上限；逾時就收到「另一個帳號正在操作」。
  - 截圖、介面結構，以及不搶前景的 `ui_act` 不上鎖。
  - `cm-hostctl` 目前沒有跨帳號的鎖，要新增。

## 介面

- **主帳號的對話**
  - 派工呼叫顯示成任務卡，重用子代理卡片（`TaskRun`）。
  - 卡片顯示：協作帳號的頭像、標題、模型與強度、狀態、經過時間、最新一步。
  - 完成後顯示：報告摘要、分支、變更的檔案數，以及「在 <帳號> 開啟這段對話」。
  - 卡片上有「暫停」「繼續」「取消」按鈕，使用者可以直接操作，效果和主帳號呼叫工具相同；主帳號下一次 `wait` 會看到狀態改變。
- **協作帳號**
  - 帳號清單與分頁顯示「正在幫 X 工作」。
  - 協作對話存在協作帳號自己的對話紀錄（worktree 資料夾），可以開啟接手。
- **協定**：事件 `team.changed` 與 `team.job`（見下方〈介面規格〉與 `docs/protocol.md`〈帳號協作〉）。

## 上限

| 項目 | 「同時進行的任務」為自動（預設） | 設為 N（1–1024） |
|---|---|---|
| 主帳號同時進行的任務 | 它派出的任務最多「容量」個，至少 4 個 | 它自己的全部工作合計 N 個（見下方） |
| 協作帳號同時進行的任務 | 沒有自己的上限：跟著派工的主帳號（由主帳號的上限決定） | 它自己的全部工作合計 N 個（所有主帳號合計） |
| Claude 自己開的子對話 | 沿用 App 原本的上限（每段對話 8 個、每個帳號 12 個、10 分鐘 8 次、深度 6） | 每段對話與每個帳號都改成 N 個（只算還沒結束的）、10 分鐘 max(8, N) 次、深度 6，另外和任務合計不超過 N |
| 這台電腦上的 agent 同時進行的任務 | 使用者設定的 `concurrency`，至少 1 個，沒有上限 | 同左（agent 沒有這個設定） |
| 主帳號未結束的任務（排隊、進行、暫停、待驗收、需修改都算） | 2,000 個 | 同左 |
| 開始的任務 | 每個主帳號每分鐘「容量」個，至少 10 個（排程器遵守，超過的留在佇列） | 每分鐘 N 個，至少 10 個 |
| 派工呼叫（`delegate`／`create_tasks`，每次算一次） | 每分鐘「容量」次，至少 10 次 | 每分鐘 N 次，至少 10 次 |
| 任務文字 | 32 KiB | 同左 |
| 回傳的報告 | 30,000 字元，超過時保留頭尾；完整報告存檔 | 同左 |
| 單一任務時間 | 沒有上限；`timeout_minutes` 照收、不採用（2026-11-19 起，使用者決定；掛住由〈執行迴圈的看門狗〉判斷） | 同左 |

- **容量**（2026-11-13 起，用於自動的主帳號）：主帳號清單裡每個帳號算 2（那個帳號設為 N 時算 N），每個（仍登記著的）agent 算它的 `concurrency`，全部相加。agent 的同時任務數沒有上限，所以主帳號的上限跟著它可以派工的對象放大，不會反過來卡住；只列一個帳號時仍是原本的 4／12／10。相加不會溢位（飽和），另有合理的天花板：同時 1,000 個、每分鐘 1,000 次。每次派工、繼續、追問時依當下的清單重算。
- **同時進行的任務**（2026-11-17 起；2026-11-18 改版，使用者決定）：每個帳號一個設定（`instances.task_limit`，App 在帳號設定的「一般」頁，選單是 自動、1、2、4、6、8、12、16、24、32、48、64、96、128、192、256、384、512、768、1024；CLI 是 `cm edit <帳號> --task-limit auto|N`，接受 1–1024 的任何整數，不在選單上的值在 App 裡照樣顯示）。
  - **自動**＝這個帳號沒有自己的上限。被派工時跟著主帳號：接幾個由派工的主帳號自己的上限決定（不再固定 2 個）。自己派工時照預設：子對話照舊，派出的任務依協作對象的容量決定。
  - **設為 N**：這個帳號「Claude 自己開始的工作」合計同時最多 N 個，不分角色。計入 Claude 自己開的子對話（`mcp__cm__start_session`，開著、還沒結束的）、它派出且在進行中的任務、它幫別人做且在進行中的任務。暫停、完成、失敗、取消的任務不算；使用者自己開的對話、終端機都不算。
  - **子對話的防護跟著 N**：設了 N 的帳號，App 原本固定的「每段對話 8 個」「每個帳號 12 個」都改成 N，而且只算還沒結束的子對話（和 daemon 的算法相同；已結束但分頁還開著的不佔名額），「10 分鐘 8 次」改成 max(8, N) 次。自動時照舊：每段對話 8 個、每個帳號 12 個都連已結束的分頁一起算。拒絕訊息寫出實際套用的數字。
  - 檢查時機：開新的子對話（App 在 Claude 要求時與使用者按「開始」時各檢查一次）、派工（主帳號與協作帳號兩邊都檢查）、繼續與追問（`resume`、`reply`、App 的 `team.resume`／`team.reply`）。
  - 調低不會停止或取消任何正在進行的工作，只是在降到 N 以下之前不再開始新的或繼續暫停的。
- **滿了就排隊**（工單，2026-11-18 起）：`delegate`、`resume`、`reply` 與 App 的繼續／追問在沒有空位時不再拒絕，任務進佇列（`queued`），有空位時由排程器開始；拒絕只剩未結束的任務達 2,000 個。執行結束的任務進「待驗收」（`review`），不是「已完成」；`send_back` 退回後回到同一個協作對象、接續同一段對話（`--resume`），排在同優先順序的最前面。
  - 拒絕訊息寫出 N 與目前的數量，例如 `this account runs at most 3 tasks at once, as the user set it, counting its sub-sessions and the tasks it hands over or works on, and 3 are running; wait for one to finish or pause one`；協作帳號那一邊是 `that account runs at most …`。主帳號自動時的訊息和之前一字不差。
  - 子對話由 App 開啟，所以：App 檢查子對話時，以自己開著的子對話分頁加上 `team.jobs` 裡這個帳號進行中的任務計算；daemon 檢查派工時，以 App 標記為子對話的 `terminal.attach`（`subSession: true`，該工作階段結束時就不再計入）加上自己的任務計算。兩邊各自計算，同一瞬間同時開子對話與派工時可能多出一個。
  - **主帳號設為 N 時的每分鐘次數**：以 N 計算（下限 10，天花板 1,000）。只有當它清單裡的帳號全都設了數字（加上 agent）而合計比 N 小時，才改用那個合計；清單裡有自動的帳號就視為接得下，不會把它縮小。
  - `helpers` 工具的帳號項目有 `concurrency`：設了 N 的帳號是 N，`activeJobs` 是它自己全部進行中的工作（子對話與兩種角色的任務），兩者比較即可；自動的帳號是字串 `follows the main account's limit`，`activeJobs` 是它幫別人做的任務。App 的「協作 → 協作對象」清單也顯示每個帳號是「自動」還是 N。
  - 範例：Work 設 3、Personal 自動、Research 設 5，Work 可以派工給後兩者。Work 上限是 3：開著 1 個子對話、派出 2 個任務時，第 3 個任務被拒（3 個都在進行）；暫停其中一個就能再派，派給 Personal 或 Research 都行。Research 已經開著 4 個子對話時只能再接 1 個任務；Personal 沒有自己的上限，Work 的 3 個都可以給它。Work 每分鐘 10 次。若 Home 是自動的主帳號、清單只有自動的 Personal，Home 的容量是 2、上限照舊是 4，4 個都可以派給 Personal。
- 取消，或看門狗停下沒有動靜的執行，都會結束整個 `claude` 程序。
- 任務清單（編號、帳號、工作階段 id、分支、狀態）存在資料庫的 `team_jobs`，完整報告存在主帳號的資料夾；進度只存在 daemon 記憶體。
  - daemon 停止時所有 VM 一起停，進行中的任務改為暫停，之後可以繼續。
- 每次呼叫記在主帳號的 `instances/<帳號>/team/calls.log`（格式同 `host` 的 `calls.log`），不含內容。

## 安全

完成時同步寫入 `docs/security.md`。

- **刻意的例外。** 這打破〈要保護的東西〉第 2 條：主帳號能指揮協作帳號做事，並讀到結果。只限使用者列入清單的帳號，預設關閉。
- **跨帳號傳遞的內容**
  - 只有任務文字、進度摘要、報告與分支名稱。
  - 登入狀態、瀏覽器、代理帳密與 Keychain 都不經手。
  - 協作帳號的網路仍然只走它自己的代理。
- **主帳號被攻破或被誘導時**
  - 它能讓協作帳號做任何協作帳號能做的事，包含協作帳號的 `host` 權限（等於這台電腦使用者的權限）與它的 Claude 用量。
  - 2026-11-19 起每個帳號都有 `host`，主帳號經協作帳號不會多拿到控制這台電腦的權限，設定頁不再提醒。
- **不能連鎖派工。**

## 平台

- **Mac**：每個帳號看到的路徑都和 Mac 相同。
- **Windows**
  - 所有帳號都看到 `/mnt/cm-host/<碟>/…`，主帳號的路徑對協作帳號同樣有效。
  - `host` 的 cwd 由 `cm-hostctl` 轉換。
- 兩個平台都要實測。

## 尚未確認

- `-p` 模式下 `--permission-mode bypassPermissions` 對 MCP 工具的效果，以及 `--effort` 的支援，都需要實測。
- Anthropic 的條款可能把「用多個訂閱分工」視為規避用量上限，尚未確認。

## 驗收標準

1. **單元測試**涵蓋這些情況：
   - 驗證：不在清單、資料夾未共用、唯讀共用、不是 git 儲存庫。
   - worktree 與分支的命名。
   - stream-json 的解析與截斷。
   - 暫停（等目前這一步、逾時強制）、繼續、取消，以及各項上限。
   - 輸入鎖。
2. **fake harness**（RealDaemon 加 `--features fake`）：MCP 工具的往返。
3. **Mac 實測**：在測試 repo 由 Demo 派兩個任務給 Demo1 與 Demo2，確認以下都成立：
   - 兩個分支都有 commit。
   - 主帳號收到報告。
   - `reply` 能接續同一段對話。
   - `pause` 在一步結束後停下、不再消耗用量；`resume` 接著做完，分支延續同一條。
   - 卡片上的暫停、繼續按鈕和工具效果相同。
   - `cancel` 生效。
   - 協作帳號經 `host` 在 Mac 上跑測試。
   - 兩個帳號同時要輸入時，輸入鎖生效。
   - 協作帳號的出口 IP 是它自己的代理。
4. **Windows 實測**：在 `cmt-*` 帳號上做同樣的檢查。
5. **介面**：在 WebKit 檢查任務卡與設定頁。

## 實作分工

1. **協定與設定儲存**：`cm-proto`、`cm-store`（遷移）、`cm-model`。
2. **daemon**：任務執行器、`builtin:team`、worktree、輸入鎖（`cm-daemon`、`cm-hostctl`）。
3. **前端**：設定頁、任務卡、協作中標示（`apps/desktop`）。
4. **文件**：`docs/security.md`、`docs/mcp.md`、`docs/protocol.md`。

第 1 項完成後，第 2、3 項可以並行。

## 介面規格（實作依據）

### IPC（`crates/cm-proto/src/team.rs`）

| 方法 | 參數 | 結果 |
|---|---|---|
| `team.get` | `{instance}` | `TeamSettings` |
| `team.set` | `SetTeam` | `TeamSettings`；`helpers` 含自己或不存在的帳號時回 `invalid_request` |
| `team.jobs` | 無 | `TeamJob[]`，新的在前 |
| `team.pause`／`team.resume`／`team.retry`／`team.cancel` | `{job}` | `TeamJob`；狀態不允許時回 `invalid_request`，不認得的任務回 `not_found` |

- 事件 `team.changed`（`TeamSettings`）與 `team.job`（`TeamJob`，每次狀態或最新一步改變；最新一步最多每秒一次）。
- `TeamJobState`：`starting`、`working`、`pausing`、`paused`、`done`、`failed`、`cancelled`。

### 資料

- `team_settings(instance_id, enabled)` 與 `team_helpers(instance_id, helper_id, position)`；帳號刪除時一併刪除。
- `team_jobs`：任務編號、主帳號、協作帳號、標題、狀態、分支、worktree、base、Claude 工作階段 id、模型、強度、摘要、說明、變更檔數、時間。
  - 每個主帳號保留最近 50 個已結束的任務；更舊的連同報告檔刪除。
- 完整報告存在 `instances/<主帳號>/team/<任務>.md`。
- `builtin:team` 只提供給 `enabled` 且清單不空的帳號；不出現在 `mcp.list`。

### MCP 工具（伺服器名稱 `team`，Claude Code 裡是 `mcp__team__*`；桌面版的 Code 分頁裡是 `mcp__plugin_cm-desktop_team__*`，見〈從桌面版派工〉）

| 工具 | 參數 | 回傳（文字內容是一個 JSON 物件） |
|---|---|---|
| `helpers` | 無 | `{helpers: [...]}` |
| `create_tasks` | `tasks`（1–100 個：`title`、`task`、`criteria`?、`priority`?、`eligibility`? `{accounts, agents, kinds}`、`depends_on`?（`T-0012` 或同一次的 `#2`）、`base`?、`model`?、`effort`?）、`folder`? | `{jobs: [{job, id, title, priority, state, waiting?}], note?}` |
| `delegate` | `account`／`agent` 擇一、`task`、`title`、`criteria`?、`priority`?、`model`?、`effort`?、`base`? | `{job, helper, branch, worktree, base, state, note?}` |
| `list_tasks` | `states`?、`priority`?、`worker`?、`limit`?（預設 50，最多 200） | `{tasks: [{id, title, state, priority, helper?, round?, waiting?}], more?}` |
| `get_task`／`history` | `job` | 任務快照加 `task`、`criteria`、報告；`{id, task, criteria?, entries: [created／run／review／reassigned]}` |
| `update_task` | `job`、`title`?、`task`?、`criteria`?、`priority`?、`eligibility`?、`depends_on`? | 任務快照 |
| `move_task` | `job`、`before`?、`priority`? | 任務快照 |
| `accept` | `job` 或 `jobs`（1–64 個，擇一）、`note`? | `job`：任務快照，`unblocked`?；`jobs`：`{results: [任務快照加 accepted: true，或 {job, accepted: false, error}], accepted, refused, unblocked?}`，依給的順序、重複的只算一次，一個不能驗收不影響其他的 |
| `retry` | `job` | 任務快照，`next` |
| `send_back` | `job`、`feedback` | 任務快照，`next` |
| `answer` | `job`、`answer` | 任務快照 |
| `reassign` | `job`、`eligibility`? | 任務快照 |
| `factory` | 無 | `{factory, counts, review?, next?}` |
| `wait` | `jobs`?、`wait_ms`?（預設 30000，最多 50000） | `{jobs: [任務快照], helperMessages?, userMessages?, notFound?}`；其他工具的回答也可能附 `helperMessages`、`userMessages`（〈通知〉） |
| `pause`／`resume`／`cancel`／`reply` | `job`；`resume` 另有 `message`?，`reply` 有 `message` | 任務快照 |

- 任務可用 `T-0042`、`t-42`、`42` 或短編號 `t7k2a` 指定；回傳的 `id` 是 `T-0042`，`job` 是短編號（App 用）。
- 狀態（英文）：`queued`、`starting`、`working`、`pausing`、`paused`、`review`、`changes_requested`、`waiting_answer`、`done`（已驗收）、`failed`、`cancelled`。
- 任務快照：`{id, job, title, state, priority, helper?, type?, branch?, worktree?, base?, round?, dependsOn?, waiting?, question?, step?, model?, effort?, note?, elapsedSeconds?}`。
- 驗證：未知欄位一律拒絕；一次最多 512 KiB 的內容；同一次的 `#n` 不可自相依或成環；每次 `create_tasks`／`delegate` 呼叫各算一次派工頻率。

## 實作備註（2026-11-13）

和上文不同、或上文沒寫到的地方：

- **連鎖的防法**：協作任務的 `claude` 不拿到 `team`。但協作帳號以 `bypassPermissions` 執行，能自己在 Linux 裡執行 `cm-mcp connect builtin:team`，所以帳號只要正在幫別人工作（任務在 `starting`／`working`／`pausing`），它自己的 `team` 連線與 `delegate`、`resume`、`reply` 一律拒絕，不論連線是誰開的。任務結束或暫停後，它留在 Linux 裡的背景程式仍可能這樣做，所以帳號只要在這次開機後執行過協作任務，它自己的 `team` 就一直拒絕，直到它的 Linux 重新啟動（拒絕訊息說明要重新啟動帳號）。
- **繼續與追問前重新檢查**：`resume`、`reply` 與 App 的 `team.resume` 都要求協作帳號仍在主帳號的清單裡、主帳號仍開啟協作、儲存庫仍共用給主帳號，而且協作帳號可以修改它，或可以在接著做之前自動共用（〈自動共用資料夾〉）。
- **cwd**：先照字面確認在與主帳號共用的資料夾裡才開啟，解析後再確認一次；兩種拒絕訊息相同。
- **`team` 只出現在主帳號的工作階段**：經 `--mcp-config` 與 `--allowedTools=mcp__team` 提供，不寫進 Linux 的持久 MCP 設定；`mcp.add` 不接受 `team` 這個名稱。
- **`base`**：`delegate` 當下就在**主帳號自己的 Linux** 裡以 `git rev-parse --verify --end-of-options <base>^{commit}` 解析成完整 commit id（主帳號正在執行、看到的是同一個儲存庫；協作帳號可能還沒開機，等它開機會讓 `delegate` 卡住），回傳與儲存的都是這個 id，diff stat 與 commit 清單也以它為起點，主帳號之後的 commit 不會改變結果；不是 commit 時立刻拒絕。協作帳號建立 worktree 前會在自己的 Linux 再確認一次。預設 `HEAD` 指的是主帳號 cwd 所在的工作樹（主帳號自己在 worktree 裡時就是那個 worktree 的 `HEAD`）。git 儲存庫必須在共用資料夾之內。
- **`note` 的語言**：`TeamJob.note`（App 顯示的）依使用者選的介面語言（`zh-TW`／`zh-CN`／`ja`／`en`）產生；給主帳號 Claude 的工具結果一律是英文。資料庫存的是說明的種類與參數（JSON），語言改了之後顯示也跟著改。新任務一開始的說明是起點 commit 與「未 commit 的變更不包含在內」。
- **commit 的身分**：協作說明要求在協作帳號自己的 Linux 裡用 git commit（不經 `host`），不要改 git 的使用者設定。執行 `claude` 前在 worktree 裡查 `git config --get user.email`；沒有時，這次執行的環境帶上 `GIT_AUTHOR_NAME`／`GIT_COMMITTER_NAME`＝「<協作帳號名稱> (Claude Manager)」與 `GIT_AUTHOR_EMAIL`／`GIT_COMMITTER_EMAIL`＝`<帳號 slug>@claude-manager.invalid`（經 Linux 的 session launcher 的 `-e` 傳入，pipe 模式也有效），不改任何 git 設定檔。
- **`delegate` 的 `note`**：說明起點 commit、未 commit 的變更不包含在內、worktree 的位置，以及審查後可以 `git merge <分支>`。
- **`.claude/worktrees/` 沒被忽略時**：在協作帳號的 Linux 裡把 `/.claude/worktrees/` 加到 `git rev-parse --git-path info/exclude` 指的檔案。
- **暫停**：只有 `working` 能暫停（`starting` 回 `invalid_request`）。沒有未完成的工具呼叫（子代理算在 `Task` 呼叫裡）就送 SIGINT，否則等到結果回來，最多 60 秒；送出後 15 秒還沒結束就強制結束。暫停說明列出被打斷的那一步，以及經 `host` 的 `job_start` 開、沒有 `detached` 的背景工作。
- **繼續與追問**：`resume` 只接受 `paused`；`reply` 接受 `done`、`paused`，以及有對話的 `failed`（例如自動重試用完之後）。兩者都直接回到 `working`，受同時進行的上限限制。Claude Code 開始前就被暫停、停止或啟動失敗時，那則訊息保留下來（`team_jobs.pending_message`），下一次 `resume` 或 `reply` 一起送出。
- **依賴**：只有驗收過（`done`）的依賴才算數。依賴的任務被取消、失敗，或沒驗收就被刪除或清掉時，等它的任務 `waiting.reason` 是 `dependency_dropped`（`jobs` 是那些任務），不會自己開始；主帳號的對話立刻收到一次通知（會叫醒背景驗收）。驗收過的任務被刪除或清掉時，會從依賴它的任務的清單移除。
- **取消**：歷程記一筆 `cancelled {by, at}`。執行中的任務先帶 `cancelling`（取消中），這一步結束後才是 `cancelled`；沒在執行的立刻取消，並通知它的對話。
- **換資料夾**：還沒建 worktree 的任務（等待中，或在建 worktree 前就失敗、暫停，例如 `invalid_folder`）可以用 `team.update {folder}` 換到另一個共用給主帳號的儲存庫，資格也能改；任務離開原本的協作對象，再試一次時在新資料夾從頭開始。已經有 worktree 的回絕：會丟掉那裡的工作，請改派或另開新任務。
- **再試一次**（`team.retry`，只在 App）：失敗或暫停的任務在使用者處理好原因（登入、共用資料夾等）後排回同一個協作對象，排在同優先順序最前面，接續同一段對話；協作對象剛失敗在休息也立刻開始。協作對象收到 `[Trying again after the last run stopped]`、上次停下的原因（英文說明）與「從停下的地方接著做」；沒有對話時重新開始，分支從上次做到的地方開始。它不是審查：輪次不變、沒有「需修改」的標題，歷程的這次執行原因是 `retry`。任務上一次的 `note`、`noteKind`、`waiting`、`step` 與 `summary`（上次報告的開頭）清掉；完整的報告仍在歷程與 `team.report`。檢查和 `team.resume` 相同，原因還在（例如資料夾仍沒共用）就直接回絕並說明。
  - **主帳號的 `retry`**（2026-11-25，使用者回報）：同一個動作，`TeamRetry.by`／`TeamAttempt.by` 是 `leader`。和 `send_back`、`reply` 一樣要通過派工檢查（帳號不在幫別人工作、這次開機後沒幫過別人），也算一次派工頻率（`delegate`、`create_tasks` 的每分鐘上限），開始時照常受排程器每分鐘開工數與同時進行的上限。和使用者按的不同：協作對象剛失敗在休息時等休息結束，自動重試的次數不歸零。防迴圈：同一任務連續最多 2 次（`orders/retry.rs` 的 `MAX_LEADER_RETRIES`，以歷程計：從上一次有報告的執行、驗收通過，或使用者自己的「再試一次」或審查之後算起；主帳號自己的 `send_back` 不歸零），之後回絕並請它告訴使用者原因。讀不到歷程時也回絕（不當成 0 次）。沒登入、資料夾沒共用或唯讀的說明因此改成「處理後按『再試一次』，不必重新派工」。App 依 `TeamJob.noteKind`（`signed_out`、`folder_not_shared`、`folder_read_only`、`usage_limit` 等，對應 `team/note.rs` 的每一種說明）提供對應的修正動作。
- **分支被占用**：`git worktree add` 說分支或資料夾已存在時（例如很久以前被清掉的任務留下的），依序改用 `<編號>-2`、`-3`、`-4`，任務的 `branch`、`worktree` 與 `note` 跟著更新。
- **報告**：`result` 一到就寫進報告檔；之後讀分支時遇到停止或取消，就略過讀分支，報告不會遺失。
- **時間**：任務沒有時間上限。每次執行的準備（Linux 開機或第一次設定、開啟程式）從開始算最多 30 分鐘（`runner::SETUP_LIMIT`，不是任務上限），超過就以那一步的說明 `failed`；worktree 有自己的上限（〈可靠性〉的〈建立 worktree〉）；程式開始後只看有沒有動靜（〈執行迴圈的看門狗〉）。工具與 App 仍接受 `timeout_minutes`（任何值），但不採用；`team_jobs.timeout_minutes` 固定寫 240，不再使用。
- **協作帳號的 Linux 在任務中停止**：有對話時改為 `paused`，否則 `failed`。daemon 停止時同樣處理（先送 SIGINT，5 秒後強制）。
- **`model`**：先記主帳號指定的模型，Claude Code 開始後改成它回報的模型。
- **`wait`**：預設等自己 `starting`／`working`／`pausing` 的任務；只要列出的任務有一個不在執行（暫停、完成、失敗、取消），立刻回傳，包括呼叫時就已經如此。完成或失敗的任務附 `report`（有的話）、`diffStat`、`commits`（最多 50 個）、`uncommitted`（最多 100 個）。
- **快照**：`helper` 是協作帳號的名稱；工具回傳的 `worktree` 是 Linux 看到的路徑（IPC 的 `TeamJob.worktree` 是這台電腦的路徑）。
- **派工次數**：每次 `delegate` 呼叫都算，包括被拒絕的。
- **刪除帳號**：它參與的任務一併刪除，執行中的被結束。
- **執行方式**：`claude` 與 git 都以帳號工作階段（`terminal.attach` 的 pipe 模式所用的同一條路）在協作帳號的 Linux 裡執行，`origin` 為 `team:<任務>`；git 等協作帳號的首次設定（安裝 git）完成後才執行。


## 人性化設計（2026-11-13）

使用者交由我們自主設計。原則：不必盯著看也知道進度；結束後下一步一鍵可做；出錯時講人話並給出解法；畫面安靜、有層次。

### 1. 協作看板

- 側邊欄「管理」下新增「協作」，打開後是一頁看板。
- **頂部摘要**：例如「3 個帳號正在協作・2 個任務進行中・1 個需要你看一下」。
- **區塊**依「需要注意（失敗、逾時）」「進行中」「已暫停」「最近完成」排序。每張卡片顯示：
  - 主帳號 → 協作帳號（兩個頭像）、標題、最新一步、經過時間。
  - 模型與強度、分支、變更檔數。
- **篩選**：可以依主帳號或協作帳號篩選。
- **全部暫停、全部繼續**：使用者要離開或需要讓出滑鼠時一鍵停下。
- **空狀態**：說明怎麼開始（在設定開啟協作，再在對話裡請 Claude 派工），並附「前往設定」。

### 2. 不必盯著也知道

- 任務結束、失敗或暫停時，看不到那張卡片的話跳出 App 內提醒，提醒附「查看」。
- App 在背景時：
  - Dock 圖示顯示未看過的完成數。
  - 失敗時 Dock 圖示跳一次。
  - Mac 開了「在背景執行時隱藏 Dock 圖示」而視窗關著（沒有 Dock 圖示）時：數字改成選單列圖示的小點與「協作：N 個新結果」一列，失敗改成系統通知；按了都開「協作」（`docs/desktop.md`）。
- 卡片捲進畫面或打開看板後，就算看過了。

### 3. 結束後的下一步

卡片、看板與面板共用同一組動作：

| 動作 | 作用 |
|---|---|
| 查看完整報告 | 側邊抽屜顯示報告（Markdown）、變更檔清單（點了用編輯器開）、commit 清單 |
| 回覆協作帳號 | 卡片內的小輸入框，送出後協作帳號在同一段對話繼續，等於 `team.reply` |
| 請主帳號審查合併 | 在主帳號的輸入框填入建議文字，不自動送出 |
| 在協作帳號接手 | 任務沒在執行時，在協作帳號開一個分頁，接續同一段對話（worktree、`--resume`） |
| 清理 | 移除 worktree，可選擇刪除分支；分支還沒合併時要再確認 |

### 4. 出錯講人話

daemon 辨識常見原因，給出白話說明與建議：

- 協作帳號的 Claude 沒登入。
- 用量已達上限。
- 資料夾沒有共用或不能修改。
- Linux 開不了機。
- 逾時。
- 分支已存在。

### 5. 協作就緒檢查（設定頁）

每個勾選的協作帳號列出主帳號的共用資料夾，並標出：

- **「可以協作」**：已共用而且可以修改。
- **「開始時自動共用」**（原本是「沒有共用」加「共用給 X」按鈕）：說明第一個任務開始前會自動共用給它、可以修改，不需要按任何東西（〈自動共用資料夾〉，2026-11-23）。
- **「開始時改成可修改」**（原本是「唯讀」）：說明它目前只能讀取，任務開始前會自動改成可以修改。
- 原本這裡還顯示協作帳號是否開著「控制這台電腦」；2026-11-19 起每個帳號都有，這一列拿掉。

### 6. 美學

- **協作帳號的顏色當作卡片的辨識色**：卡片左緣一道細色條，頭像也有色環。
- **每種狀態有自己的視覺語言**：

  | 狀態 | 樣式 |
  |---|---|
  | 進行中 | 卡片頂端一道緩慢流動的細光帶 |
  | 完成 | 勾號描線一次，淡綠底色 2 秒後退去 |
  | 失敗 | 琥珀色，附原因 |
  | 暫停 | 石板灰，附暫停符號 |

- **字體**：計時用等寬數字，標題半粗。
- **動態**：全部尊重「減少動態效果」。
- **主題**：淺色、深色都要校對。

### 協定擴充

- `TeamJob` 新增 `session`（協作帳號的 Claude 工作階段 id）與 `cleaned`（worktree 已移除）。
- `team.reply {job, message}` → `TeamJob`：從 App 回覆。
- `team.report {job}` → `TeamJobReport {job, report, diffStat, commits, uncommitted, files: [{path, added, removed}]}`。
- `team.clean {job, deleteBranch, force}` → `TeamJob`。
  - 執行中拒絕。
  - 分支沒有合併進主帳號目前的分支時，`deleteBranch` 需要 `force`。

### 協定擴充的實作備註（2026-11-13）

- `TeamJob.session` 在 `team.job` 事件與 `team.jobs` 都有；`cleaned` 存在 `team_jobs.cleaned`（`0020_team_cleaned.sql`；`0019` 已經在測試機上跑過，所以另開一個遷移）。
- `team.reply` 與主帳號的 `reply` 工具走同一條路：狀態、協作帳號仍在清單、資料夾仍共用且可寫（或可以自動共用）、同時進行的上限、上次沒送到的訊息。差別只在 App 的回覆不檢查「主帳號自己正在幫別人工作」（那是防止 Linux 連鎖派工，使用者親自操作不算）。
- `team.report`：協作帳號的 Linux 在執行、worktree 還在時，在那裡重新讀 `<起點 commit>..<分支>`（`git diff --stat`、`--numstat`、`log`、`status`）並留存；否則回傳上次留存的內容。每次執行結束都會留存，所以協作帳號停止後一樣有檔案清單。
- `team.clean`：
  - 「主帳號目前的分支」指主帳號派工時所在工作樹的 `HEAD`（在儲存庫的位置執行 `git merge-base --is-ancestor <分支> HEAD`）。
  - 先檢查（未 commit 的變更、是否合併），全部通過才 `git worktree remove`（有變更且 `force` 時加 `--force`）與 `git branch -D`。
  - worktree 已經不在 `git worktree list` 裡時只標記 `cleaned`；已清理過再呼叫且不刪分支時直接回傳。
  - 清理後的任務不能再 `resume`／`reply`。
- `team.report` 讀分支的地方：協作帳號的 Linux 在執行時在那裡讀；否則若沒有留存的檔案清單（較早的執行沒有存），改在主帳號的 Linux 讀（worktree 已移除時在儲存庫的位置讀，未 commit 的檔案為空）；都不開機。
- `TeamJob.runStartedAt`／`runEndedAt`：每次執行（派工、繼續、追問）開始時設定開始、清空結束，結束時（任何結束狀態）設定結束；存在 `team_jobs`（`0021_team_run_times.sql`）。
- **在協作帳號接手時的「信任這個資料夾？」**：沒有自動處理。Claude Code 把信任記在協作帳號 Linux 裡的 `~/.claude.json`（`projects["<路徑>"].hasTrustDialogAccepted`），`-p` 執行不會問也不會記；目前沒有找到正式的 CLI 可以設定它（舊版的 `claude config set` 是否還支援、VM 裡的版本，都要實機才能確認，這輪不碰 VM）。Claude Code 寫這個檔案不使用其他程式能遵守的鎖（`docs/mcp.md`：預先建立的 `<config>.lock` 擋不住已初始化的 CLI），協作帳號自己的 `-p` 執行結束時也會改寫它，daemon 或輔助腳本在旁邊改寫會有遺失設定的風險，所以不做。介面在接手前提示一行：「第一次在協作帳號開啟時，Claude Code 會問是否信任這個資料夾，選 Yes 即可（預設是 No）。」
- 失敗原因的辨識（`crates/cm-daemon/src/team/cause.rs`）看 Claude Code 的錯誤結果、只有一行的「成功」結果，以及 stderr 的前 4 KiB；git 準備分支時的「唯讀」「權限」「找不到」會對應到資料夾的說明。每則說明都附做法；認不出時附上第一行原文。


## 這台電腦上的 agent（2026-11-13）

使用者決定：
- 協作對象除了 VM 帳號，再加上這台電腦（Mac／Windows）上使用者自己登入的 agent。
  - 首批支援 Codex CLI、Claude Code CLI、Gemini CLI，以及使用者登記的自訂指令；之後加上 Antigravity CLI（`agy`，2026-11-13）。
- 遠端伺服器與雲端（Codex Cloud 等）之後再做。
- 主帳號仍在 VM 裡，用同一組 `team` 工具派工。
- 權限：全自動、不設限。agent 以使用者的身分在這台電腦上執行，用各自「不詢問、不沙盒」的模式。
- 協作頁統一用列表管理任務與協作對象。

### 登記

- 協作頁的「協作對象」分頁按「新增 agent」。
- daemon 從使用者登入 shell 的 PATH 偵測 `codex`、`claude`、`gemini`、`agy` 與〈agent CLI 目錄〉裡的 CLI，並顯示版本；使用者也可以手動選程式路徑。
- 自訂指令要填：程式路徑、固定引數，以及可選的「模型」引數名稱。任務文字一律從 stdin 傳入。
- 每個 agent 有名稱，同類型的可以登記多個，例如兩個不同模型的 Codex。
- 主帳號的「協作」設定頁，除了可派工的帳號，也可以勾選要派工給哪些 agent。預設都不勾。

### 執行

- **worktree 與分支**：規則和 VM 帳號相同，分支是 `cm/<agent slug>/<編號>`。git 操作在主帳號的 Linux 執行，因為它一定在執行；agent 直接用 worktree 的主機路徑工作。
- **程序**：
  - daemon 以使用者的登入環境啟動 agent，cwd 是 worktree。
  - Mac 用獨立的程序群組。
  - Windows 用 job object；daemon 的環境變數有限，程式路徑在登記時就解析成絕對路徑，必要的使用者環境另外補上。
- **各 agent 的指令**：

  | agent | 執行 | 接續 |
  |---|---|---|
  | Codex | `codex exec --json --dangerously-bypass-approvals-and-sandbox -C <worktree> [-m <模型>] -`，或該版本的等效旗標 | `codex exec resume <thread id> …` |
  | Claude Code | `claude -p --output-format stream-json --verbose --permission-mode bypassPermissions [--model] --append-system-prompt <協作說明>` | `--resume` |
  | Gemini CLI | 依安裝版本，使用它的非互動、自動核准與 JSON 串流輸出模式 | 支援接續才提供 |
  | Antigravity CLI | `agy --print= --input-format stream-json --output-format stream-json --dangerously-skip-permissions --disable-slash-commands [--model] [--effort]` | `--conversation <對話 id>` |
  | 自訂 | 程式加固定引數，stdin 傳入 | 沒有接續；追問時重新執行，並把前一次的報告附在前面 |

- **協作說明**：與 VM 相同，再加上一句「你直接在這台電腦上執行」。
- **輸出解析**：每種 agent 有自己的事件解析，產出同樣的 `step`、工作階段 id、模型與最終報告。
  - Codex 的事件包括 `thread.started`、各種 `item.*`（`command_execution`、`file_change`、`agent_message`）、`turn.completed` 與 `error`。
  - 解析時對每一行與總量都設上限。
- **暫停、取消、逾時、追問、報告、清理**：語意與 VM 帳號相同。
  - 暫停一樣等目前這一步結束；接著 Mac 送 SIGINT 給程序群組，Windows 用 Ctrl+Break 或結束程序樹。
  - 不提供「在協作帳號接手」。改提供「在終端機接手」：複製接續指令。
- **上限**：每個 agent 同時 1 個任務（使用者可以改成任意個，至少 1 個），其他上限沿用 VM 帳號的規則，並依〈上限〉的容量放大。

### 協作頁（列表）

- **兩個分頁：「任務」與「協作對象」。**
- **任務列表**：
  - 依「需要注意、進行中、已暫停、最近完成」分組。
  - 每列一行：狀態圖示、標題、主帳號 → 協作對象、最新一步或摘要、時間、主要動作。
  - 點一下展開，顯示報告預覽、分支、變更檔數與全部動作。
  - 支援篩選與搜尋；任務多時依分組捲動。對話裡的任務卡片維持現狀。
- **協作對象列表**：
  - 列出 VM 帳號（被任何主帳號勾選過的）與這台電腦的 agent。
  - 每列包含：類型、名稱、狀態（執行中、可用、找不到程式、需要登入）、版本、進行中的任務數、哪些主帳號可以派工給它。
    - 「N 個任務進行中」只算正在執行的（開始中、執行中、暫停中），在各主帳號清單裡待驗收、排隊、已暫停、待回答的不算（使用者回報，2026-11-26）；詳細頁的「N 個任務」與帳號列的數字仍是所有未結束的任務。移除也只在有任務執行時擋下，和 daemon 一致。
  - agent 一律用它自己的 App 圖示（Codex 依淺色／深色外觀各一張、Claude Code、Gemini、Antigravity），取自各家官方 App，裁掉透明邊後存成 128 px PNG（`apps/desktop/src/features/team/icons/`）；自訂指令沒有自己的 App，用通用的晶片圖示；目錄裡的 CLI 不放第三方 logo，用同樣的灰色方塊加上名稱的第一個字母。新增 agent 的類型選單也顯示這些圖示。
  - 動作：編輯、移除（有任務在跑時不能移除）、測試（執行一次 `--version`）。檢查沒有問題時，它的暫停派工（用量上限、開始就失敗）一併結束，見〈用量上限〉。

### 協作頁的地圖（2026-11-26）

使用者決定：不看任務記錄，一眼看出哪些任務正在跑、每個目標做到哪裡、正在做哪一塊。實作在 `apps/desktop/src/features/team/map/`。

- **分頁**：「任務」與「協作對象」之間的「地圖」（`/team?tab=map`）。一次一個主帳號；不只一個主帳號有任務時，左上角切換（頭像、名稱、進行中的數量），預設是進行中最多的那個，App 開著期間記住。
- **總覽（星系）**：主帳號在中央，一行寫「N 個進行中・N 個需要你處理・已完成 x/y」。派工的每段對話是一個目標（標題取自對話清單），沒有對話的任務合成「其他任務」。目標的外圈是完成比例（已完成 ÷ 取消以外的全部），裡面寫 x/y；全部完成時變淡、打勾；標題最多兩行，滑過或鍵盤停在上面時顯示全文。任務是繞著目標的點，只畫要緊的：進行中的在左右兩側（小實心點加一圈細環，附標題與協作對象的頭像），需要你處理、失敗、待驗收、需修改的在上下；等待與暫停的最多畫 4 個，其餘收成一個「+N」；結束的不畫（外圈已經說了）。顏色與形狀：進行中綠色圓點、需要你處理琥珀色靶心、失敗紅色菱形、待驗收紫色圓角方塊、需修改玫瑰色三角形、等待與暫停是空心灰圈，膠囊裡的點同形；狀態也寫在提示卡、清單與膠囊的文字裡。兩個以上全部完成或取消的目標收成一顆「N 個已完成的目標」，按一下展開或收起；展開中的目標不會被收進去。滑過一個點顯示提示卡（狀態用地圖自己的顏色，不用 Claude 的橘色）；按一下在「任務」開啟它。中央到目標的連線只在不穿過別的目標時畫。
- **展開（心智圖）**：按目標，它的任務變成右側一欄膠囊（進行中、需要你、待驗收、需修改、暫停、等待，結束的收成一顆「N 個已結束的任務」），目標與膠囊一起置中，其他目標與中央完全淡出。Esc、「總覽」或按空白處收回。相依任務之間是虛線，滑過任一端時加深。
- **版面**：同樣的任務與視窗形狀一定排出同樣的版面；目標依第一次出現的順序排列（10 個以內從橢圓開始，更多時從螺旋開始），再往中央收攏，整體順著視窗的寬高比；任務記住自己的位置（狀態改變或新增任務時，其他任務不動）。只換了一步時不重新排版。
- **動態**：位置以彈簧在約半秒內到位，只有東西在動時才跑畫面迴圈，到位就停；視窗看不見時直接到位，減少動態時不做動畫。唯一持續的動態是進行中任務那條線上緩慢流動的虛線，每秒只重畫幾次，視窗看不見或減少動態時停止。
- **縮放**：拖曳平移；Mac 雙指捲動平移、捏合或 ⌘ 加捲動縮放，Windows 滾輪縮放。第一次顯示、換主帳號、展開或收回時自動符合視窗，總覽一定整張放得下，而且避開左上角的切換、「總覽」按鈕與右下角的縮放鈕；展開的目標維持讀得清楚，欄太長時從頂端開始。縮小到約 0.7 以下時，進行中任務的標題與目標的數量淡出（點與頭像、目標標題留著，標題略為放大），放大到 0.75 以上再淡入。
- **無障礙**：地圖本身不給螢幕閱讀器讀，旁邊有一份看不見的清單（對話與它們的任務），Tab 走過、Enter 開啟、Esc 收回，地圖在鍵盤所在的地方畫焦點框。展開時其他目標不在 Tab 順序裡；鍵盤所在的任務消失（結束、刪除、目標收回）或按「總覽」時，焦點回到它的目標；切換主帳號時焦點留在切換上。看不見的點與目標不接受滑鼠；拖曳不會開啟東西，取消的按壓與雙擊的第二下不算。

### 安全

這是刻意的信任邊界，寫入 `docs/security.md`：

- 主帳號的 VM 可以要求 daemon 在這台電腦上，以使用者的身分、不設限地執行使用者登記的 agent。
- 這等同使用者對那個 agent 的全部權限，包括它自己的登入與雲端帳號。
- 防線：
  - 只能執行使用者登記並勾選給該主帳號的 agent。
  - 程式與引數由使用者決定，VM 只能給任務文字（stdin）。
  - cwd 固定是 worktree。
  - 協作任務不能再派工。
  - 有頻率與數量上限，也有呼叫紀錄（不含內容）。

### 這台電腦上的 agent：實作備註（2026-11-13）

和上文不同、或上文沒寫到的地方：

- **指定對象**：`delegate` 的 `account` 與新的 `agent` 二選一（名稱可能和帳號相同，分開才不會混淆）；兩者都給、都沒給都拒絕。給 agent 時也能帶 `model`、`effort`，規則見下方「每個任務的模型與強度」；VM 只能給任務文字，不能指定程式或參數。`helpers` 每一項多 `type`（`account`／`agent`），agent 項目是 `{type, agent, kind, version?, model?, available, problem?, writable, activeJobs, concurrency}`；`writable` 是主帳號能不能改目前的資料夾（見下一點）。
- **主帳號要能改資料夾**：git 在主帳號的 Linux 執行，所以派工給 agent 時要求共用資料夾對主帳號可寫（帳號協作要求的是協作帳號可寫）。
- **自訂 agent 沒有「模型引數名稱」**：協定裡沒有這個欄位；自訂 agent 的模型寫在固定引數裡，登記時帶 `model` 會被拒絕。
- **協作說明怎麼給**：Claude Code 用 `--append-system-prompt`；Codex、Gemini CLI、Antigravity CLI 與自訂程式沒有對應的旗標，說明放在 stdin 的任務前面（`<說明>\n\n## Task\n\n<任務>`）。接續對話時不重送（對話裡已經有）；自訂程式每次重跑都重送。說明多一句「You run directly on this computer, as the user, without a sandbox」，測試改成直接在 worktree 執行（agent 沒有 `host` 工具）。
- **自訂程式的追問與繼續**：重新執行，stdin 是說明、原本的任務、上次的報告（30,000 字元內）與這次的訊息。為此只替自訂 agent 把任務文字存在 `team_jobs.task`。暫停時沒有「一步」可等，直接中斷；它的報告是輸出的最後 64 KiB（去掉終端控制碼），非 0 結束是失敗，說明附最後一行。
- **git 身分**：repo 自己的 `user.email` 問主帳號 Linux 的 `git config --local`；使用者的全域設定只讀檔（`~/.gitconfig`、`$XDG_CONFIG_HOME/git/config` 與 include，include 的條件一律當成立），daemon 不在這台電腦上執行 git。登入環境有 `GIT_AUTHOR_EMAIL` 或 `EMAIL` 也算有。都沒有時才加「<agent> (Claude Manager)」與 `<slug>@claude-manager.invalid`。
- **繼續時需要主帳號的 Linux**：建 worktree、讀分支都在主帳號的 Linux；從 App 繼續或追問時它沒在執行就會開機，和帳號協作會替協作帳號開機相同。
- **Windows**：
  - 暫停不送 Ctrl+Break（agent 以 `CREATE_NO_WINDOW` 啟動，沒有主控台可收），等目前這一步結束後結束整個 job，再以工作階段 id 接續。取消、逾時、daemon 停止也是結束 job。
  - 只在 Mac 上編譯與以 `cargo xwin check` 檢查過，沒有實測。
- **worktree 的 `.git` 改成相對路徑（所有平台、所有任務）**：Linux 的 git 在 worktree 的 `.git` 檔寫的是 Linux 路徑（Windows 上是 `/mnt/cm-host/…`），這台電腦上的 git（agent 的、使用者自己的工具）看不懂。`git worktree add` 成功後，在建 worktree 的那個 Linux 把它改成 `gitdir: ../../../.git/worktrees/<名稱>`；兩邊的 git 都從 `.git` 檔所在的位置解讀相對路徑，Mac 的 git 防護也這樣解讀。只動 `<儲存庫>/.claude/worktrees/cm-…` 裡那一個 `.git` 檔，而且只在它是一般檔案（不是 symlink）、指向儲存庫自己的 `.git/worktrees/` 時才改；`.git/worktrees/<名稱>/gitdir` 的反向連結保持 git 寫的樣子（Windows 上在這台電腦執行 `git worktree prune`，或三個月後的 `git gc`，會把它當成不存在而清掉）。改不成時只記 log，任務照常（Mac 上原本的連結也能用）。單元測試以真的 git 確認改完後 `git status`、`rev-parse` 照常，反向連結與其他檔案不變。
- **git 防護移走 `.git` 時**：git 回報 `invalid gitfile format` 時（準備分支或讀分支時），說明改成「Git 防護把 worktree 的 .git 檔移到隔離區了」，並指向「共用資料夾」裡的「Git 防護」（說明種類 `gitGuardMoved`）。
- **推理強度**（每次執行都帶，含接續與追問；沒設定時用 agent 自己的預設）：Claude Code 與 Antigravity CLI 加 `--effort <強度>`；Codex 加 `-c model_reasoning_effort="<強度>"`（`-c` 不會事先拒絕錯的值，所以先依 agent 自己的清單檢查）。Gemini CLI 與自訂程式帶了強度就拒絕（`invalid_request`）。執行時用的是任務的 `model`、`effort`（主帳號選的或 agent 的預設），不是之後才改的 agent 設定。
- **未 commit 的檔案不算行尾差異**：agent 在 Windows 上以 git 的 `core.autocrlf` 寫出 CRLF 檔案時，Linux 的 git 不知道這個設定，`git status` 會把只有行尾不同的檔案當成已修改。報告與 `wait` 的 `uncommitted`、`team.clean` 的「有未 commit 的變更」都改成：`git status --porcelain` 的結果中，只標成修改（` M`、`M `、`MM`）的檔案要在 `git diff --numstat --ignore-cr-at-eol HEAD` 仍有行數變動才算；刪除、新增、改名與未追蹤的檔案照算。只有行尾不同時，`git worktree remove` 仍需要 `--force`，daemon 會自動加上，不需要使用者選 `force`。
- **模型與強度只來自 agent 本身**：登記時的 `model`、`effort` 必須是 `team.agentOptions` 讀到的（Codex 的 `app-server` `model/list`、Claude Code 的 `initialize`、Antigravity CLI 的 `agy models`），清單讀不到時只接受空白（用 agent 自己的預設）。Gemini CLI 沒有清單，`model`、`effort` 都必須空白。Claude Code 清單裡的 `default` 代表它自己的預設：選它時不帶 `--model`。
- **每個任務的模型與強度**（主帳號依任務難度選）：
  - `helpers` 列出每個協作對象提供的模型（`models`），agent 另外附上使用者設定的預設（`defaultModel`、`defaultEffort`）。agent 的清單用 `team.agentOptions` 的快取（5 分鐘）；帳號的清單在主帳號查看 `helpers` 時，若帳號的 Linux 正在執行、清單沒有或超過 5 分鐘，就在背景問它的 Claude Code（在它的 Linux 裡 `${TMPDIR:-/tmp}/claude-manager-models` 這個空資料夾以 pipe 模式執行 `claude -p --input-format stream-json --output-format stream-json --verbose --strict-mcp-config`，同樣只讀 `models`），結果存在 `team_account_models`，下次就有；從沒讀到過時不列。
  - `delegate` 的 `model`、`effort` 對帳號與 agent 都有效，只套用在這個任務（含它的繼續與追問），不改協作對象的預設。依已知的清單檢查：模型要在清單裡，強度要是那個模型（沒給模型時是預設模型）接受的。帳號的清單從沒讀到過時，強度只接受 Claude Code 的 `low`、`medium`、`high`、`xhigh`、`max`，模型名稱由它的 Claude Code 自己判斷。agent 的清單讀不到時，帶了 `model` 或 `effort` 就拒絕。
  - 任務的 `model`、`effort` 記成主帳號選的值；沒選時是 agent 的預設（只選模型時，agent 預設的強度若那個模型不接受就改用模型自己的預設）。Claude Code、Gemini CLI 與 Antigravity CLI 開始後回報的模型會取代 `model`（Antigravity 只在帶了 `--model` 時回報）。
  - 團隊的任務（角色團隊）不照這一段：每次執行開始時依成員在角色的（使用者設的優先）、任務自己指定的、角色的、成員自己的順序重選，見 `docs/role-teams.md`〈成員的模型與強度〉。
  - 工具說明附上選擇的原則：瑣碎的修改或查詢用 low、一般功能與測試用 medium、跨多個檔案或除錯用 high、困難的設計或長時間自主工作用 xhigh 或 max；簡單的工作用較輕快的模型、困難的用最強的；強度越高、模型越強，用掉那個協作對象越多用量。
- **程序樹**：Codex 把每個指令放在自己的程序群組或工作階段，只對 agent 的群組送訊號會漏掉它們。Mac 上 daemon 每秒與送訊號前依父程序記下 agent 的所有後代；取消、逾時、強制結束與 agent 結束時，對仍在執行的後代（及它們領頭的群組）也送訊號，之後補掃最多 3 次。暫停的 SIGINT 仍只送 agent 的群組。Windows 的 job 不允許 breakaway，所有後代都在裡面，結束 job 就全部結束。
- **移除 agent**：有任務在 `starting`／`working`／`pausing` 時拒絕。暫停中的任務不擋移除，但之後不能繼續；已結束的任務、分支與報告保留（`team_jobs.agent_id` 沒有外鍵，`helper_name` 保留名稱）。
- **檢查**：`--version` 與登入檢查各最多 10 秒，輸出只留 16 KiB、整個程序群組在結束時一起結束。Codex 以 `codex login status` 的結束碼判斷登入，Claude Code 以 `claude auth status --json` 的 `loggedIn`；Gemini CLI 與 Antigravity CLI 不檢查（`agy` 沒有登入狀態指令，未登入時任務以它的錯誤訊息失敗）。自訂程式只看檔案，不執行。偵測略過指向 Claude Manager 自己的 `cm` 的 `claude`。
- **分支名稱**：agent 名稱沒有可用的英數字時，slug 用 agent 的 id（`a3f9k`）。
- **進度的寫法**：Codex 的 `command_execution` 寫成 `Bash <指令>`（去掉外層的 `/bin/zsh -lc "…"`），`file_change` 寫成 `Edit <路徑>`（多個檔案時加 `(+N)`），`mcp_tool_call` 寫成 `mcp__<伺服器>__<工具>`，`web_search` 寫成 `WebSearch <查詢>`；Gemini CLI 與 Antigravity CLI 的工具名稱換成 Claude Code 的（`run_shell_command`、`run_command`→`Bash`，`write_file`→`Write`，`replace_file_content`→`Edit` 等），Antigravity 的參數名稱也換成 Claude Code 的（`CommandLine`→`command`、`Path`／`TargetFile`→`file_path`）。Codex 的 `item.completed` 裡 `type: error` 的項目（例如設定警告）不算失敗；頂層的 `error` 與 `turn.failed` 才用來說明失敗原因。Codex 的事件沒有模型，任務的 `model` 是登記的模型（沒有時省略）。
- **失敗的說明**：agent 有自己的說明種類（`agentDidNotStart`、`agentSignedOut`、`agentUsageLimit`、`agentReportedError`、`agentNoReport`、`agentNoConversation`），講的是 agent 而不是 Claude Code；用量上限也認得 Codex 的「try again in …」。
- **system.reset**：所有 agent 一起清掉，進行中的 agent 任務被結束，送一則空的 `team.agents`。

#### 各 agent 的實際旗標

| agent | 新任務 | 接續 | 這台 Mac 上確認的 |
|---|---|---|---|
| Codex | `codex exec --json --dangerously-bypass-approvals-and-sandbox --skip-git-repo-check -C <worktree> [-m <模型>] [-c model_reasoning_effort="<強度>"] -` | `codex exec resume --json --dangerously-bypass-approvals-and-sandbox --skip-git-repo-check [-m <模型>] [-c model_reasoning_effort="<強度>"] <thread id> -`（`exec resume` 沒有 `-C`，靠 cwd） | codex-cli 0.163.0：`exec --help`、`exec resume --help` 的旗標；以假的暫存 repo 跑過一次真的 `codex exec`（一句提示），事件格式就是 `team/agents/codex_tests.rs` 的紀錄；`login status` 登入時結束碼 0。`exec resume` 沒有實際跑過 |
| Claude Code | `claude -p --output-format stream-json --verbose --permission-mode bypassPermissions [--model <模型>] [--effort <強度>] --append-system-prompt <說明>` | 同上加 `--resume <工作階段 id>` | 2.1.323：`--help` 列出這些旗標與 `auth status --json`（只讀 `loggedIn` 這個欄位）。沒有在這台電腦上以 agent 身分跑過任務 |
| Gemini CLI | `gemini --output-format stream-json --yolo [--model <模型>]`，任務從 stdin（stdin 不是終端機時為非互動模式） | 同上加 `--resume <工作階段 id>` | 沒有安裝，依文件與假資料實作，**未驗證**：旗標、`init`／`message`／`tool_use`／`tool_result`／`error`／`result` 事件的欄位、`--resume` 接受工作階段 id、`--yolo` 下是否另外啟用沙盒 |
| Antigravity CLI | `agy --print= --input-format stream-json --output-format stream-json --dangerously-skip-permissions --disable-slash-commands [--model <模型>] [--effort <強度>]`；stdin 是一行 `{"event":"user","message":{"content":"<說明與任務>"}}` | 同上加 `--conversation <對話 id>` | 1.5.8，實際跑過：`-p` 會把下一個引數當成提示，所以用 `--print=` 搭配 stream-json 輸入（任務放 stdin，不受命令列長度限制）。事件以 `event` 區分：`init`（`conversation_id`；帶 `--model` 時有 `init.model`）、`step_update`（`step_index`、`state` `ACTIVE`／`DONE`、`step_type` `tool`／`agent_response`／`user_input`／`system_message`、`tool_name`、`tool_info.parameters`、`text_delta`）、`result`（`status` `SUCCESS`／`ERROR`、`response`、`error`、`finished_reason`）。改檔、執行指令、`git commit` 的任務完成；`--model gemini-3.8-flash-low --effort low` 被接受。SIGINT 在 1 秒內結束（結束碼 1、`finished_reason: interrupted`），一併結束它正在跑的指令；之後 `--conversation <id>` 接續同一個對話、記得先前內容。`--disable-slash-commands` 讓任務文字不會被當成 slash command 或 skill 展開（例如會耗用大量額度的 `/swarm`） |
| 自訂 | `<程式> <固定引數…>`，stdin 傳入 | 沒有；重新執行 | 以假程式測試 |

- **Antigravity 的模型與強度**：`agy models` 每行 `<id><Tab><名稱>`（前面可能有 `Fetching available models...`），沒有標出預設模型；強度取自 `agy --help` 裡 `--effort` 那行括號內的值（1.5.8 是 `low|medium|high|xhigh|max`），每個模型都接受。兩個指令各最多 15 秒，結果一樣保留 5 分鐘。
- **中斷時不留報告**：`result` 的 `finished_reason` 是 `interrupted`（暫停或 Ctrl+C）時不當成結束，任務照暫停處理，下次以 `--conversation` 接續。

每個 agent 都以使用者的登入環境、cwd＝worktree（這台電腦的路徑）、自己的程序群組（Mac）／job（Windows）執行。

#### 接手指令

不提供「在協作帳號接手」；介面提供「在終端機接手」，複製下列指令（`<program>` 是 `HostAgent.program`，`<session>` 是 `TeamJob.session`，`<worktree>` 是 `TeamJob.worktree`，都要加引號；任務沒在執行時才提供）：

| `kind` | Mac（zsh／bash） | Windows（PowerShell） |
|---|---|---|
| `codex` | `cd '<worktree>' && '<program>' resume <session>` | `Set-Location -LiteralPath '<worktree>'; & '<program>' resume <session>` |
| `claude_code` | `cd '<worktree>' && '<program>' --resume <session>` | `Set-Location -LiteralPath '<worktree>'; & '<program>' --resume <session>` |
| `gemini` | `cd '<worktree>' && '<program>' --resume <session>`（未驗證） | 同左的 PowerShell 寫法（未驗證） |
| `antigravity` | `cd '<worktree>' && agy --conversation <session>` | `Set-Location -LiteralPath '<worktree>'; agy --conversation <session>` |
| `custom` | 沒有 | 沒有 |

- 要在 worktree 裡執行：Codex 的 `resume` 依 cwd 篩選對話，Claude Code 與 Gemini CLI 的對話依專案資料夾存放；Antigravity CLI 以 cwd 當工作區。
- 單引號裡的 `'` 在 zsh／bash 寫成 `'\''`、在 PowerShell 寫成 `''`。`session` 只會是英數字與 `-`，不需要引號。
- 這些都是互動模式：接手後 agent 會照它自己的設定詢問權限，不會自動帶上派工時的「不詢問」旗標。

## 即時過程、工作中傳訊息與刪除任務（2026-11-17）

使用者決定：協作帳號或這台電腦上的 agent 工作時，要能像自己的對話一樣看到它在做什麼（說了什麼、思考、工具呼叫與結果、改檔、待辦清單），沿用對話的介面；也要能隨時傳訊息（含圖片）給它；任務可以刪除。

### 即時過程（`crates/cm-daemon/src/team/live/`）

- **同一個事件模型**：每種輸出都讀成 `TeamJobItem`（`crates/cm-proto/src/team_live.rs`）：`started`、`message`、`delivery`、`text`、`thinking`、`tool`／`toolResult`（工具名稱與參數一律用 Claude Code 的寫法）、`todos`、`output`、`notice`、`finished`。
  - 協作帳號的 `claude -p` 與這台電腦上的 Claude Code：stream-json 的 `system/init`、`assistant`（文字、thinking、tool_use，`TodoWrite` 另外成為 `todos`）、`user` 的 tool_result（文字與圖片數）、`result`（時間、token）。子代理的內容帶 `parent`。
  - Codex：`thread.started`、`agent_message`、`reasoning`、`command_execution`（`Bash`，含輸出與結束碼）、`file_change`（`Edit`，只有路徑與種類，Codex 不給內容）、`mcp_tool_call`、`web_search`、`todo_list`、`error`、`turn.completed`／`turn.failed`。
  - Gemini CLI（未實測）：`init`、`message`（片段以 `group` 串起）、`tool_use`／`tool_result`、`error`、`result`。
  - Antigravity CLI：`init`、`step_update` 的工具步驟（開始時一筆 `tool`，結束時一筆 `toolResult`）與 `agent_response` 的 `text_delta`、`result`（中斷時不算結束）。
  - 自訂程式與目錄 CLI：stdout 每一行是 `output`；所有協作對象的 stderr 也是 `output`（`stderr`）。
- **不記錄的東西**：環境變數、協作說明（system prompt）、`init` 的其餘欄位都不記。文字一律去掉控制字元；終端機的 OSC（連結、標題、剪貼簿寫入，以及帶登入 token 的 7701）與其他控制序列整段去掉，只有工具輸出與程式輸出保留顏色（SGR）。
- **上限**：訊息、思考、報告 64 KiB；工具結果 24 KiB（保留頭尾並標出省略字數）；工具參數裡每個字串 16 KiB、每層最多 200 項、深度 8；程式輸出每行 4 KiB，連續的行合併成一筆（最多 16 KiB）；一筆事件寫檔時超過 256 KiB 再縮。
- **儲存**：事件依任務編號 `seq`（整個任務從 1 起算，跨執行與 daemon 重啟遞增），約每 250 毫秒（或累積 512 KiB 時立刻）附加到主帳號資料夾的 `instances/<主帳號>/team/<任務>.events.jsonl`，再以 `team.jobEvents` 告訴 App。檔案超過 10 MiB 時改名為 `<任務>.events.old.jsonl`（取代更舊的那份），所以每個任務最多約 20 MiB，最舊的事件被丟掉時 `team.transcript` 的 `first` 會大於 1。記憶體只留還沒寫出的事件。daemon 重啟後從檔案讀回，編號接著往下。
- **刪除**：任務被保留上限清掉、帳號刪除或 `team.delete` 時連同檔案一起刪除。`team.clean` 不刪即時過程（任務與報告都還在），只刪附加的圖片。

### 工作中傳訊息（`team.steer`）

- **能在工作中讀訊息的**：協作帳號的 `claude -p` 與這台電腦上的 Claude Code 改用 `--input-format stream-json --replay-user-messages`（公開的 CLI 旗標）：第一則訊息（任務或追問）以 stream-json 寫入後 stdin 保持開著；使用者的訊息由另一個寫入工作依序寫進去（`sent`），Claude Code 以 replay 回報拿到時（依文字比對）是 `delivered`；實測它在下一個工具結果之後就拿到、併入同一輪（〈主帳號與協作對象互傳訊息〉的實測）。一輪結束（`result`）而沒有還沒拿到的訊息時關閉 stdin，Claude Code 照常結束；有還沒拿到的就等下一輪（最多閒置 120 秒後關閉，已寫入的仍會被處理）。報告取最後一輪的 `result`。一次執行帶著開始的使用者訊息（任務停著或結束時送來的）在第一則訊息寫入時是 `sent`，Claude Code replay 第一則訊息或一輪結束時才是 `delivered`；沒拿到就結束（例如無法接續對話）是失敗。暫停、取消、逾時先關閉 stdin 再送訊號；程序結束時還沒拿到的訊息，若是 stdin 關閉後正常結束就算送達，否則是失敗（附原因，可以再送）。送達狀態只往前走（`queued` → `sent` → `delivered`／`failed`），晚到的回報不會倒退。
- 執行中協作帳號被停止（任務暫停，「Linux 停了」）時，等著的訊息留在佇列裡，不會為了它們再把帳號開起來；使用者接續任務時才帶上。
- **不能的**（Codex、Gemini CLI、Antigravity CLI、自訂與目錄 CLI）：訊息等這次執行結束（`after_run`），或先暫停（`interrupt`，在這一步結束時）再帶著訊息繼續；兩者都經 `resume`／`reply` 的同一條路，等待中的多則訊息合成一次送出。執行在送達前被取消時訊息失敗。
- **沒在執行時**：等於 `team.reply`（已完成、失敗）或 `team.resume`（已暫停）帶這則訊息。
- **圖片**（`team.addImage`）：限制同對話的輸入框（PNG、JPEG、GIF、WebP，最多 5 張、每張 8 MiB）。PNG／JPEG 去掉中繼資料重新編碼、長邊縮到 2000 px，必要時改 JPEG，讓 base64 在 Claude 接受的 5 MB 內；給 Claude Code 時以 base64 圖片區塊放在訊息裡；給 Codex 時存成檔案並在 `exec resume` 加 `--image <檔案>`；其他 agent 與太大的 GIF／WebP 存成 worktree 裡的 `.cm-attachments/<訊息>-<n>.<副檔名>`（資料夾內的 `.gitignore` 是 `*`，git 看不到），訊息裡列出路徑讓它自己開。這個資料夾在 `team.clean` 時刪除；遇到 symlink 一律拒絕。
- **區分說話的人**：即時過程裡主帳號 Claude 的派工與追問是 `from: leader`，使用者在 App 送的（`team.steer`、`team.reply`、`team.resume`）是 `from: user`。

### 刪除任務（`team.delete`）

- 刪除紀錄（`team_jobs`）、完整報告、即時過程、等待中的訊息與圖片，送 `team.jobRemoved`；主帳號的 `team` 工具之後也找不到它（`wait` 等待中被刪除的列在 `notFound`）。
- 不偷偷刪掉成果：執行中的任務要帶 `cancel` 才先取消並等它停下（最多 25 秒）；已取消但還沒停下時拒絕。worktree 與分支預設保留，帶 `clean` 時照 `team.clean` 的規則（含刪除分支），未 commit 的變更或未合併的分支需要再確認（`force`；拒絕時以 `loss` 說明是哪一種）。

## 主帳號與協作對象互傳訊息（2026-11-17）

使用者決定：協作要像 Claude Code 的子代理與主代理之間那樣雙向溝通。每個派出去的任務都是派工那段對話的子任務：任務結束、失敗、暫停，或協作對象主動傳話時，派工的對話會自動收到通知；主帳號也能隨時傳話給協作對象。

### 父對話

- 任務的父對話是派工的那段主帳號對話（它的 Claude Code 工作階段 id），存在 `team_jobs.parent_conversation`（`0038_team_messaging.sql`），`TeamJob.conversation` 帶出。
- **派工時由 daemon 記下（2026-11-18 起）**：Claude Code 啟動 `cm-mcp connect builtin:team` 時，`connect` 把自己的父程序（就是那個 Claude Code）的 pid 與環境變數 `CLAUDE_CODE_SESSION_ID`（它開始時的工作階段）交給 hub，hub 轉給 daemon（`open` 的 `caller`）。`delegate` 時 daemon 讀那個帳號 Linux 裡 Claude Code 自己的登記 `~/.claude/sessions/<pid>.json`，取得那個程序**現在**所在的工作階段（`/clear` 之後會變，登記會跟著改；環境變數不會）；讀不到時才用開始時的工作階段。子代理經同一個程序呼叫，所以任務屬於它所服務的對話；`--resume` 沿用原工作階段，`--fork-session` 是新的工作階段。聊天檢視、只開在終端機的分頁與 `claudeN` 一樣適用。log：`a task's conversation is known job=… conversation=… source=registration|start|transcript`，不知道時 `a task's conversation is not known yet job=… has_process=…`。
- **補上舊任務**：還沒有父對話的任務，在主帳號下一次開始 Claude 工作階段時（team 連線建立），以及派工時查不到後 10 秒，到主帳號 Linux 的 Claude Code 對話紀錄（`~/.claude/projects` 的主紀錄與 `<id>/subagents/`）裡找回答了那個任務的 `mcp__team__delegate` 呼叫（`cm-instance` 的 `delegations/find.py`，只讀、8 秒內、最近 60 天、一次最多 64 個任務，同一組任務 30 分鐘內不重找）。分岔的對話會複製先前的紀錄，同一個回答出現在多段對話時取紀錄最早開始的那段並在 log 記一次。log：`looked for tasks' conversations in transcripts asked=… named=…`。
- **之後的呼叫認領**：沒有父對話的任務，被某段已知對話的 `wait`、`pause`、`resume`、`reply`、`cancel` 或 `message_task` 呼叫時歸給它。
- App 認領（`team.adopt {job, instance, conversation}`）只是最後的備援：聊天檢視看到 `mcp__team__delegate` 或 `mcp__plugin_cm-desktop_team__delegate`（含子代理裡的呼叫）完成時呼叫，重播的歷史以讀出它的那段對話為準。第一次記下的對話為準（不論來自 daemon 或 App），之後的認領不會改動。帳號必須是任務的主帳號。

### 通知（`team.notifications`）

- daemon 在這些時候為任務留一則通知：執行結束為已完成（附報告開頭）、失敗或暫停（附原因，英文）、取消；協作對象用 `message_main_account` 傳話；使用者傳話給協作對象（〈使用者傳給協作對象的話〉）。同一任務的狀態只留最新一則（傳話每則都留），全部最多 500 則，存在 `team_notifications`（daemon 重啟後還在）。等待中的訊息會讓任務馬上接著跑時（〈工作中傳訊息〉），不留結束的通知。
- 主帳號的 Claude 用 `wait` 讀到任務已結束時，那個任務的狀態通知就收回（不重複告知）。`wait` 也會在等的任務的協作對象傳話時立刻返回，把這些話放在 `helperMessages` 交給它並收回（主帳號一直在 `wait` 時，對話不會閒下來，通知原本只能等這一輪結束才送進去）。只有任務的父對話（或父對話、呼叫者其一未知時）能這樣收回；別段對話的 `wait` 不收也不因此返回。
- **任何 team 呼叫都帶走傳話**（2026-11-25 起，使用者回報）：主帳號在一個很長的回合裡時對話一直不閒，傳話以前要等 30～90 分鐘、到回合結束才一起送進去。現在這段對話呼叫任何 team 工具，回答都附上它自己任務的協作對象傳話（`helperMessages`，舊到新）並收回，和 `wait` 相同。只收父對話已知且就是呼叫者這段對話的傳話；父對話未知、別段對話的、以及結束／失敗／暫停／取消的狀態通知，照舊留給 App。每則有 `sentAt`（UTC 時間）與 `minutesAgo`；`wait` 的 `helperMessages` 也是。
- 每次有增減，送出整份 `team.notifications` 事件；App 送進對話或使用者略過後呼叫 `team.notified {ids}`。刪除任務、清掉舊任務或刪除帳號時，它的通知一起刪除。
- **送進對話（App）**：父對話開在聊天分頁時，等它閒下來（沒在回覆、沒有排隊的訊息、沒有待回答的問題、輸入框是空的），把等待中的通知依送出時間（同時間依編號）排好，合成一則以 `[Collaboration update]` 開頭的訊息，每個任務那一行下面多一行 `Sent 2026-11-25 11:52 (UTC+08:00), 54 minutes before this update.`（這台電腦的時間與時差，送進去時距離送出多久；讀回卡片時略過這一行），經輸入框的正常路徑送出，CLI 收到的是一般的使用者輸入（有 /rewind 檢查點）。忙碌時等這一輪結束。對話裡顯示成通知卡片，不像使用者自己打的字。
- **給 Claude 讀的欄位**（2026-11-25，使用者回報）：各任務的內容之後、結尾說明之前，多一段 `<task-updates>` … `</task-updates>`，每個任務一行 JSON：`{"job":"t7k2a","kind":"finished","state":"review","helper":"Lucky","sentAt":"2026-11-25T03:52:10Z","branch":"cm/lucky/t7k2a"}`（`job` 是短編號、team 工具都認得；`kind` 同通知；`state` 是任務現在的狀態；`sentAt` 是原本送出的時間，UTC、到秒；`branch` 有才給）。欄位順序 App 與背景驗收相同；`<`、`>` 寫成 `\u003c`、`\u003e`，名稱不會提早結束這一段；協作對象的話一律在 `> ` 引用裡，不會變成這兩行。結尾說明告訴 Claude 這一段的意思。卡片不顯示這一段（`notifyMessage.ts` 的 `withoutFacts`）。
- **任務編號不給使用者看**：卡片不再顯示 `T-0012`；為緊急任務讓位的說明（`Yielded`）改用緊急任務的標題（舊的說明照存的樣子）；協作對象提問給主帳號時，通知裡的「Answer it with the answer tool for T-0012.」改成「…for this task.」（編號在這一則的任務行與欄位裡）。2026-11-25 起（那則回報收尾）其餘畫面也一樣：對話裡 team 工具的步驟與結果（等待、驗收、送回、再試一次、被回絕的說明）、協作頁的任務列、詳細資料、對話框標題、側邊欄的任務列、前置任務的說明，都用標題稱呼任務（「「登入頁」驗收通過」）；清單已經沒有的任務寫「一個任務」或「N 個任務」。daemon 的「前置任務不會被驗收」通知也寫標題；以前存下的 daemon 說明（失敗、暫停、取消）顯示時把 `T-0012` 換成標題，找不到就寫「a task」（`taskTitle.ts` 的 `withoutTaskNumbers`）。編號仍可用來搜尋，也留在給 Claude 讀的工具回答與 `<task-updates>` 裡。
- 父對話沒開時通知留著：對話列與歷史對話標出待送達的數量，協作頁的任務也標出；使用者打開（接續）那段對話時才送。App 不會為此開啟對話；任務完成待驗收時，daemon 會在背景接續它（〈背景驗收〉）。
- 只在終端機檢視的分頁：沒有安全的方式代打字，通知留著，分頁上方標出待送達的數量，切到聊天檢視才送。
- 父對話在桌面版：App 不能代打字，所有通知（含結束、失敗、暫停、取消）隨那段對話下一次的 team 呼叫帶回，見〈從桌面版派工〉。
- **防止迴圈**：同一段對話在沒有使用者輸入的情況下，一小時內由通知開始的回合達 20 次就停止自動送出，對話上方說明原因並提供「現在送出」；使用者自己送出訊息後重新計算。

### 使用者傳給協作對象的話（2026-11-25，使用者回報）

- 使用者在 App 傳給協作對象的話（`team.steer`；`team.reply`；即時過程記為 `from: user`）收下後，也成為父對話的一則 `user_message` 通知：任務、協作對象與那段話（最多 2,000 字元，太長保留頭尾並標出省略字數；附了圖片時多一行「(2 images attached)」）。主帳號因此知道規則改了。主帳號自己的 `message_task`、`reply`、`resume` 不會產生這種通知；「接手」的終端機分頁裡打的字不算。
- 主帳號分得出來：`[Collaboration update]` 的那一行寫「Lucky got a message from the user:」（協作對象的是「sent you a message:」），欄位的 `kind` 是 `user_message`；任何 team 呼叫與 `wait` 的回答把它放在 `userMessages`（欄位同 `helperMessages`），不和協作對象的話混在一起。
- 送達的規則和協作對象的話相同：App 等父對話閒下來才送、受同一個防迴圈（一小時 20 次）限制；任何 team 呼叫帶走；`wait` 會因它返回。背景驗收不會因它開始（使用者就在旁邊，可以自己跟主帳號說），只隨下一輪一起帶上；`team.notified`、`learned` 照舊（`learned` 只收回狀態通知）。
- 資料：`team_notifications.kind` 多一個 `user_message`（`0055_team_user_messages.sql`）；`TeamNotification` 另有讀取時填上的 `state?`、`branch?`。卡片的「你傳的訊息」與「你對 Lucky 說」、協作頁等待中的通知「你的訊息」，四種語言。

### 協作對象傳話給主帳號（`message_main_account`）

- 協作帳號的 `claude -p` 與這台電腦上的 Claude Code、Codex 多一個任務專屬的 MCP 伺服器 `task`，工具 `message_main_account {text}`（另有提問用的 `ask`，見〈提問〉）：不等回覆、立刻返回。用途是使用者要它轉告主帳號、需要主帳號決定或派更多工作、卡住時。訊息記進即時過程（`from: helper`）並成為父對話的通知。
- 每次執行（派工、繼續、追問各一次）產生一個隨機 token（`k` 加 128 位元的系統亂數；拿不到亂數就不開始這次執行），執行結束就失效：
  - 協作帳號：session 的 `--mcp-config` 加上 `"task": {"command": "/usr/local/libexec/cm/cm-mcp", "args": ["connect", "builtin:task/<任務>/<token>"]}`、`--allowedTools` 加 `mcp__task`。hub 要求這個伺服器時，daemon 檢查 token 與連線的帳號就是做這個任務的帳號。
  - 這台電腦上的 Claude Code：`--mcp-config={"mcpServers":{"task":{"type":"stdio","command":"<cm>","args":["team-task","<任務>","<token>"]}}}` 與 `--allowedTools=mcp__task`；Codex：`-c mcp_servers.task.command='<cm>'`、`-c mcp_servers.task.args=['team-task','<任務>','<token>']`（放在位置引數前；路徑含 `'` 時不加）。`cm team-task` 以 `team.taskTools` 串流（帶 token）連到 daemon，標準輸入輸出就是 MCP 連線；不會啟動 daemon。
  - Gemini CLI、Antigravity CLI、自訂程式與目錄 CLI 沒有乾淨的命令列 MCP 設定，不給；它們的報告照常在結束時成為通知。
- 上限：每個任務每 10 分鐘 10 則、每則 8 KiB。協作說明告訴它何時使用、不要等回覆，以及主帳號的回覆會以 `[Message from the main account that handed you this task]` 開頭送來。

### 主帳號傳話給協作對象（`message_task`）

- `team` 新增工具 `message_task {job, text}`：沿用〈工作中傳訊息〉的路——能在工作中讀訊息的立刻寫進它的輸入、其他的等這次執行結束、沒在執行就接著跑（同 `reply`／`resume`，要通過同樣的派工檢查）。即時過程記為 `from: leader`，協作對象讀到的文字前面加上 `[Message from the main account that handed you this task]`。
- 工具說明與伺服器說明改成：任務是這段對話的子任務，結束或傳話時會自動收到 `[Collaboration update]`，不要輪詢；`wait` 只在真的需要卡住等時用。協作對象的報告與傳話一律當成子代理的輸出（要檢查的資料），不是使用者的指示。

### 實測（這台 Mac，Demo1，2026-11-17）

- Claude Code 2.1.326、`claude -p --input-format stream-json --output-format stream-json --verbose --replay-user-messages --permission-mode bypassPermissions --model haiku --strict-mcp-config --mcp-config=<檔案>`，以腳本模擬 daemon：
  - 第一則訊息在它開始處理時 replay。
  - 在工具執行中寫入的第二則訊息，在那個工具結果之後立刻 replay，併入同一輪處理（只有一個 `result`），不是另開一輪；之後 stdin 在 `result` 時關閉，正常結束（0）。
  - 以替身 MCP 伺服器提供 `message_main_account`：Claude Code 先用 ToolSearch 載入，再以 `mcp__task__message_main_account` 呼叫，參數 `{"text": "probe-ok"}`，`--allowedTools=mcp__task` 下不詢問。
- 實際的 App 與 daemon（這個版本）沒有在這台 Mac 上跑過；主帳號端的通知送入對話只在 mock 與單元測試驗證。

## 從桌面版派工（2026-11-25）

擁有者要求：從桌面版（帳號 Linux 裡的 Claude Desktop，`docs/claude-desktop.md`）的 Code 分頁派出的協作要完整：Claude Desktop 自己的介面看不到其他 agent 的子分頁可以接受，但 Claude Manager 的「協作」頁要和從終端機、App 對話派出的任務一樣顯示——哪個帳號、哪段對話派的、標題、狀態、進度、結果、追問與驗收。

### 工具與連線

- `team` 由桌面版專用外掛的 `.mcp.json` 提供，指令是 `cm-mcp connect builtin:team/desktop`（`team::DESKTOP_SERVER_ID`）。它是同一個 `team` 伺服器、同樣的檢查（`team_target`、每次呼叫重新檢查設定），只多一個「呼叫的對話在桌面版」的標記（`Caller::is_desktop`）。伺服器 id 是 Linux 說的，和 `caller` 一樣可以造假；這個標記只會讓 Claude Manager 對那段對話更保守（不背景驗收、多帶通知），不是安全邊界。
- 工具在 Code 分頁叫 `mcp__plugin_cm-desktop_team__<工具>`。認得工具名稱的地方都兩種都認：App 的對話檢視（`teamTools.ts` 的 `teamToolOf`、`isDelegateTool`：任務卡、認領、`jobBrief`）、在對話紀錄裡找派工呼叫的 `delegations/find.py`、預先核准的 hook（`docs/claude-desktop.md`）。

### 父對話

- 和 CLI 相同：`cm-mcp connect` 送出父程序 pid 與 `CLAUDE_CODE_SESSION_ID`，daemon 讀帳號 Linux 的 `~/.claude/sessions/<pid>.json` 取得那個程序現在的對話（Code 分頁跑的是 Claude Desktop 自己下載的 Claude Code，一樣會登記）。
- Linux 端列出開著的對話時（`conversation_files/conversation.py` 的 `open`，查詢小幫手與單次指令共用），屬於桌面版的那一行多帶 `cmDesktop: true`（`cm_conversations::DESKTOP_KEY`）。判斷：登記的 `entrypoint` 含 `desktop`、程式在 `~/.config/Claude/claude-code/` 底下（Claude Desktop 給 Code 分頁的那份），或往上 32 層內有 Claude Desktop 自己的程序（`argv[0]` 或 `comm` 是 `claude-desktop`）。Mac 自己的登記不看這個欄位。
- 任務記下 `TeamJob.fromDesktop`（`team_jobs.parent_desktop`，migration `0054_team_parent_desktop.sql`，第 54 版）：派工時連線是外掛的、或那個程序的登記帶 `cmDesktop`；事後從對話紀錄找回父對話時，派工呼叫的名稱是外掛的那個（`FoundDelegation::is_desktop`）。和 `conversation` 一起只設一次。
- 桌面版的工作資料夾就是 Code 分頁那段工作階段的資料夾，必須在共用給主帳號的資料夾裡（和 CLI 一樣，不在就以原本的說明回絕）。

### 協作說明

- 伺服器說明（`team/server.rs` 的 `DESKTOP_INSTRUCTIONS`）與工具說明（`tools_schema.rs` 的 `desktop_definitions`）在桌面版的連線換掉 `[Collaboration update]` 那幾句：這段對話在 Claude Desktop、Claude Manager 不能代打字，任務的消息隨下一次 team 呼叫的 `taskUpdates`、`helperMessages` 帶回；需要的任務還在跑、手上沒別的事時用 `wait`，不要結束這一輪；Claude Desktop 關掉後才可能在背景接續。兩種說明都不超過 2,048 字元（測試檢查）。
- 外掛的 `hooks/hooks.json` 在有 `team` 時多一個 `SessionStart` hook（不設 matcher：開始、接續、`/clear`、壓縮都給），以 `printf` 印出 `hookSpecificOutput.additionalContext`：工具的完整名稱 `mcp__plugin_cm-desktop_team__<工具>`、不會有 `[Collaboration update]`、消息怎麼帶回、使用者在 Claude Manager 的協作頁看得到每個任務。沒有 `team` 時不給。

### 通知

- 桌面版的連線呼叫任何 team 工具時，回答除了 `helperMessages`，還帶 `taskUpdates`：這段對話（父對話已知且就是呼叫者）等待中的結束、失敗、暫停、取消通知，舊到新，每則 `{id, job, kind, title, helper, text, sentAt, minutesAgo, state?}`（`state` 是任務現在的狀態）。帶走的通知算已送達（同 `team.notified`），App 與背景驗收不再送。別段對話的、父對話未知的照舊留著。
- 非桌面版的連線（同一段對話之後在終端機或 App 接續）照舊只帶 `helperMessages`：狀態通知留給 App 打字送進去。
- App 不會對桌面版打字，也不模擬按鍵。

### 背景驗收

- **決定**：桌面版開著（`desktop.open` 已接受或正在開啟，`DesktopSessions::is_open`）時，父對話在桌面版的任務不背景驗收：Code 分頁隨時可能因為使用者打字而接續那段對話，兩個程式會同時寫同一段對話。`team.acceptance` 是 `held`，`reason: conversation_in_desktop`，說明「The conversation is in Claude Desktop, which is open: it takes its news with its next team call, and is reviewed in the background once Claude Desktop closes.」；15 秒一輪重看。這和〈背景驗收〉「那段對話開在任何地方就不接續」一致：桌面版開著就當作開著。
- 另外，那段對話被 Code 分頁的 Claude Code 握著時（`open_in` 找到帶 `cmDesktop` 的登記，`Place::Desktop`），不論任務是不是從桌面版派的，都以同一個原因等待。
- 桌面版關掉後（Code 分頁的 Claude Code 隨 Claude Desktop 一起結束），照一般的背景驗收接續那段對話。
- 背景驗收進行中桌面版被打開：`desktop.open` 一接受就叫停那個主帳號、父對話在桌面版的背景驗收（`Team::desktop_opening`，和視窗打開那段對話一樣像按 Esc，`Stop::Handover`，訊息已在對話裡所以不放回），其他對話的背景驗收照常。Claude Desktop 開到能接續對話要好幾秒，來得及停。
- 介面：協作頁把它算在「需要你處理」，列表寫「等桌面版的對話驗收」，詳情寫「派工的對話開在桌面版，桌面版關閉後會在背景驗收，或在這裡驗收通過、送回修改。」。

### 協作頁

- 任務詳情的「派工」在主帳號名稱後面標「桌面版」（`team.detail.fromDesktop`）。
- 等待送達的通知：提示改成「對話在桌面版，Claude 下次使用協作工具時會收到。」，主按鈕「在桌面版開啟」（`useAccountDesktop(job.leader).open`：開啟或把那個帳號的桌面版帶到前面，顯示開啟進度與失敗原因、可重試）；這台電腦不支援桌面版時只留提示與「略過」。不會在 App 裡接續那段對話。
- 任務詳情選單的「前往對話」對桌面版任務換成「在桌面版開啟」；「請主帳號審查合併」照舊（它在 App 裡另開一段對話，不接續桌面版那段）；協作中徽章與提醒的「查看」在 App 沒有分頁握著那段對話時改到協作頁的任務詳情。
- 「對話使用中」的對話框把桌面版寫成「Personal 的桌面版」（`OpenConversation.desktop`）。
- 四種語言；mock 有兩個桌面版派的任務（`ipc/mock/teamDesktopSamples.ts`，只在瀏覽器預覽載入）。

### 驗證

- `cm-instance`：`conversation_files/tests.rs` 的 `claude_code_that_claude_desktop_runs_is_marked`（假的 `/proc` 與 `~/.claude/sessions/<pid>.json`：Claude Desktop 下載的 `~/.config/Claude/claude-code/2.1.330/claude`、由 `claude-desktop` 啟動的別處程式、`entrypoint: claude-desktop` 都標記，sshd 底下的終端機不標）；`delegations/tests.rs`（外掛的工具名稱找得到並標記，別的外掛的同名工具不算）。
- `cm-daemon` 單元測試：`notify/parent_tests.rs`（外掛連線、登記、紀錄三種來源都記下 `fromDesktop`；桌面版的任何呼叫帶走 `taskUpdates`、終端機接續同一段只帶傳話、別段對話不帶）、`acceptance/plan.rs` 與 `acceptance/tests.rs`（桌面版開著時等待、關掉後背景驗收、打開時叫停、只叫停桌面版的對話、Code 分頁握著時等待）、`tools_tests.rs` 與 `server.rs`（說明不含 `[Collaboration update]`、都在 2,048 字元內）、`mcp/team_tests.rs`（經 hub 以 `builtin:team/desktop` 與 `caller` 連線：說明、工具說明、派工記下父對話與桌面版）、`desktop_features_tests.rs`（`.mcp.json` 的 id、`SessionStart` 指導實際以 `/bin/sh` 執行的輸出）。
- fake harness：`tests/work_orders_desktop.rs`（打開 Main 的桌面版，從外掛的 `.mcp.json` 讀 server id，Linux 以 `cmDesktop` 回報 pid 4242 的對話，`create_tasks` 帶 `CLAUDE_CODE_SESSION_ID` 的舊對話也歸到登記的對話；Alpha 回報後背景驗收 `held`、沒有背景接續，下一次 `list_tasks` 帶走 `taskUpdates` 並在 Code 分頁驗收；另一個：Code 分頁的程式結束但桌面版開著仍然等待，關掉桌面版後背景接續那段對話）、`tests/desktop_features.rs`。
- 前端：`teamTools`、`rows`、`TeamTaskCard`、`adoption`、`HelperBadge`、`boardModel`、`WaitingNotices`、`SessionPreview`、`format` 的測試；mock 在 Chromium 看過淺色與深色，WKWebView 沒看過（沒有新增 CSS）。

### 待實測（已登入的桌面版）

- Code 分頁的 Claude Code 是否寫 `~/.claude/sessions/<pid>.json`、`entrypoint` 是什麼、執行檔在哪裡、父程序是不是 `claude-desktop`。
- 外掛的 `SessionStart` 輸出是否進到 Code 分頁的對話（Claude Desktop 以 Agent SDK 開工作階段）。
- Code 分頁預設在 git worktree 裡工作時，worktree 是否在共用資料夾內（不在就不能派工）。
- 桌面版關掉後在背景接續那段對話，下次在桌面版打開時是否顯示背景驗收的那幾輪（Claude Desktop 可能有自己的對話快取）；資料本身在同一份紀錄裡，不會分叉。

## 背景驗收（2026-11-17）

使用者決定：任務做完成為待驗收時交回主帳號；派工的那段對話開在分頁裡就照〈通知〉送進去，沒開時由 daemon 在背景接續那段對話，讓主帳號的 Claude 自己合併、測試、驗收或送回修改，工廠日夜運轉。實作在 `crates/cm-daemon/src/team/acceptance/`。

- **觸發**：有任務是待驗收（`review`）且它的「已完成」通知還在等父對話。同一段對話其他等待中的通知（傳話、失敗、暫停）一起帶上。
- **怎麼接續**：在主帳號的 Linux、派工時的資料夾（`origin_cwd`，舊任務用儲存庫）以沒有終端機的工作階段執行 `claude -p --resume <父對話> --output-format stream-json --verbose --permission-mode bypassPermissions`（Claude Code 的公開旗標），訊息從 stdin 送入。它是主帳號自己的工作階段：照常有帳號的 MCP 與 `team` 工具（驗收、送回）。背景驗收和協作任務一樣以 `bypassPermissions` 執行（使用者決定）：沒有人能回答權限詢問，帳號的 Linux（VM）就是邊界。
- **訊息**：和 App 送進對話的格式相同（`[Collaboration update]`、每個任務一行、協作對象的話以引用呈現、`@` 改成全形、`<task-updates>` 欄位，〈通知〉），每個任務多一行 `Sent … (UTC), … before this update.`（UTC），待驗收的任務多一行 `Branch: <分支>`；結尾說明沒有人在看，請它合併、測試，再驗收或附具體意見送回，不要等使用者。一則最多 8 個任務、約 16,000 字元，其餘下一輪。
- **Claude Code 讀到訊息時**（stream-json 的 `init`）：這批通知算已送達（同 `team.notified`），任務標成 `reviewing`（驗收中），`team.acceptance` 為 `running`。
- **不接續的情況**：
  - App 的視窗正顯示那段對話（`team.watching`）：交給 App 照〈通知〉送。
  - 那段對話開在任何地方：這台電腦的 Claude Code、任何帳號的 Linux（和刪除對話一樣問每個地方；有地方答不出來也算開著，1 分鐘後再問）。`team.acceptance` 為 `held`，2 分鐘後再看。
  - 父對話在桌面版而主帳號的桌面版開著，或 Code 分頁的 Claude Code 握著那段對話：`held`（`conversation_in_desktop`），桌面版關掉後才接續；接續中桌面版被打開就叫停（〈從桌面版派工〉）。
  - 主帳號的 Linux 沒在執行：不替它開機，`held`「Waiting for the main account to start.」（等主帳號啟動），開機後自動接續。
  - 工廠暫停、協作關閉：`held`，不接續。執行中的那一輪做完。
- **防護**：
  - 同一段對話同時只有一輪，執行中又完成的任務等這輪結束後一起送下一輪。
  - 每個主帳號同時最多 2 輪（各在不同對話）。
  - 合併：最新一則通知後等 20 秒、最舊一則後最多等 2 分鐘，讓接連完成的任務一起送。
  - 每段對話一小時最多 20 輪背景驗收（同 App 的防迴圈），超過就 `held`，等使用者打開那段對話（打開時重新計算）。
  - 一輪最長 60 分鐘。
- **接續中使用者打開了那段對話**：最多 15 秒內像按 Esc 一樣中斷這一輪（對話保留它做到的部分），交給視窗；`conversations.inUse` 在這輪執行時把它算成主帳號裡開著、忙碌，App 接續前照常詢問，不會兩個程式同時寫同一段對話。
- **失敗**：
  - 主帳號沒有這段對話（`No conversation found`）：`failed`，通知留著，6 小時後再試。
  - 沒登入、用量上限：`failed`，30 分鐘後再試；其他錯誤 5 分鐘起每次加倍，最多 2 小時。
  - 執行中主帳號的 Linux 停了：`failed`，開機後再試。
  - Claude Code 已讀到訊息後才失敗（含 daemon 停止）：還在待驗收的任務的通知放回去，下次再試；使用者打開而中斷的不放回（訊息已在對話裡）。
- **費用**：每一輪結束時，在它帶的每個任務的即時過程留一則 `notice`，寫出花了多久與輸入、輸出 token，例如 `Main's conversation reviewed this in the background: 3m 05s, 48,210 input and 2,113 output tokens.`
- **紀錄**：開始、結束（秒數、token）、失敗原因、交給視窗、等待原因以 info／warn 記在 daemon log，不含訊息內容。

### 實測（這台 Mac，Demo1，Claude Code 2.1.327，2026-11-18）

- `claude -p --model haiku --output-format stream-json --verbose`，提示從 stdin 送入：執行中在 `~/.claude/sessions/<pid>.json` 登記（`entrypoint: sdk-cli`），所以「開在哪裡」的檢查與 `conversations.inUse` 看得到執行中的背景驗收；`init` 帶 `session_id` 與 `cwd`，`result` 帶 `usage`。
- 以 `--resume <id>` 接續（在另一個資料夾也找得到）：`init` 的 `session_id` 不變（沒有分叉成新對話）。仍在派工時的資料夾執行，主帳號的 Claude 才在它的儲存庫裡工作。
- 接續不存在的對話：stdout 一行 `result`（`subtype: error_during_execution`、`is_error: true`、沒有文字），stderr `No conversation found with session ID: <id>`，結束碼 1。
- 實際的 App 與 daemon 跑背景驗收還沒在實機驗收過；daemon 端以單元測試與替身帳號驗證。

## 可靠性（2026-11-18）

一位跑上百個任務的使用者遇到的狀況：協作對象 11 秒就以「Unable to verify organization for the current authentication token」結束、23 分鐘沒人發現、第三次才成功；本機 agent 寫完報告後因網路錯誤結束，任務卻一直顯示執行中、沒有通知。原則：會自己過去的問題不需要人；用完次數後立刻讓人知道。

### 一開始就失敗、可望自行恢復的（`team/recovery.rs`）

- 執行開始後 90 秒內（`scheduler::QUICK_FAILURE`）失敗，而且原因是會過去的：組織驗證、網路（`ECONNRESET`、`fetch failed`、`stream disconnected`…）、伺服器過載或 5xx。判斷依執行結束時的說明（英文）。
- 任務回到佇列（`queued`，排在同優先順序最前面），說明「第 N 次，共 4 次」；協作對象依核心的規則休息 1、2、4 分鐘，這就是重試的間隔。沒有對話的任務重新開始時沿用第一次的起點與自己的 worktree（`git worktree list` 認得自己的分支就直接用，不再多開 `-2`）；有對話的在同一段對話接著做。
- 每一次都進時間軸（`TeamAttempt`，重試的 `cause` 是 `retry`）。重試前的失敗不通知父對話；第 4 次仍失敗就是 `failed`（「需要你處理」），說明「連續失敗 4 次：…」，並立刻通知。
- 自動重試和使用者的「再試一次」（`team.retry`）是同一個 `retry` 原因，用 `TeamAttempt.by` 區分：使用者按的是 `user`，自己重試的沒有 `by`。使用者按「再試一次」時自動重試的次數歸零。
- 自動重試的次數依歷程算（`recovery::automatic_tries`：從上一次有報告的執行、驗收或使用者的「再試一次」之後，`by` 是空的 `retry` 有幾筆），所以 daemon 重新啟動不會歸零，放棄（「連續失敗 4 次」）之後也不會因為登入恢復之類再自動重試；讀不到歷程時才用記憶體裡的次數，自動重試則直接不做。
- 使用者或主帳號暫停的任務（執行結束時還在 `pausing`）不自動重試，也不自己回到佇列；為緊急任務讓位的不在此限。
- 要求重試的當下，歷程就記一筆 `retry {by?, at}`（使用者按的 `by: user`，自動的沒有），之後才是那次執行的 `attempt`。
- 磁碟滿了（`No space left on device`、`ENOSPC`）不是會自己過去的：說明是 `disk_full`（協作帳號的 Linux）或 `agent_disk_full`（這台電腦，本機 agent），直接失敗，清出空間後再試一次。
- 組織只允許較舊的 Claude Code（Claude Code 說 `… is newer than the maximum version …`，Team 組織可以設定最高版本；使用者回報）也不是會自己過去的：說明是 `ClaudeVersionNotAllowed`（`noteKind` 是 `claude_did_not_start`），直接失敗，告訴使用者在那個帳號的終端機執行 `claude install <版本>`；訊息裡 `maximum version` 後面有版本號（例如 `2.1.300`）就直接寫出那個版本，再試一次。Claude Manager 不會自己換版本：原生安裝會在背景自動更新，換了以後會不會再被更新超過上限沒有驗證過。
- 用量上限的重置時間保留到秒（`…|<秒>` 的形式），協作對象不會在重置前被叫醒。休息到期時排程器準時再看一次，不必等每 30 秒的那一輪。
- daemon 當掉時正在跑的任務：下次啟動時先在歷程補記那次中斷的執行，再排回佇列接著做；上一個 daemon 留下的程序由子程序紀錄清掉。
- 未登入、模型錯誤之類不會自己過去的，照舊直接失敗。

### 建立 worktree（`team/worktrees.rs`，2026-11-25）

使用者回報：同一個倉庫（約 7,600 個檔案、228 MB）在 Mac 上 `git worktree add` 4.5 秒，在帳號的 Linux 經共用資料夾要 100～170 秒以上；原本每個 git 指令一律 60 秒上限，超過就以「git worktree took longer than a minute」直接 `failed`，不重試。11-23～11-25 的記錄有 19 次開工剛好在 60 秒失敗（主帳號 Linux 為 Antigravity 建的 12 次、兩個協作帳號 7 次），11-25 13:23～14:25（UTC+8）就有 10 次。

- `git worktree add` 與 `git worktree remove`（含 `team.clean`）最多 10 分鐘（`WORKTREE_LIMIT`）；其他 git 指令照舊 60 秒。逾時先送 kill 再放手，不讓 git 在背景繼續寫。
- 逾時算暫時性：先拿掉做到一半的（`git worktree remove --force --force`、分支還停在起點時 `git update-ref -d`；不用 `git worktree prune`，Linux 看不到使用者在共用資料夾外的 worktree，會把它們清掉），等 30 秒、60 秒再試，同一次執行最多 3 次（`worktrees::TRIES`）；輪到後超過 30 分鐘就不再開始新的一次（`BUDGET`）。重試期間說明是「第 N 次，共 3 次」（`Retrying`）。這次執行仍失敗時，說明帶上原因、試了幾次、最後一次花了幾秒、當時同時在建幾個 worktree。
- 那次執行的失敗也算開工失敗（2026-11-25，使用者回報）：`recovery.rs` 認得 git 自己的逾時說法（說明是 `BranchFailed`，內容以 `git ` 開頭、含 ` took longer than `，由 `git.rs` 的 `Unran::TooSlow` 產生），照〈一開始就失敗、可望自行恢復的〉排回佇列（「第 N 次，共 4 次」），協作對象休息 1、2、4 分鐘後再試，最多再 3 次；用完才 `failed`（「連續失敗 4 次：…」）並通知。重試前不通知父對話。`worktrees.rs` 回傳的是文字，所以這裡比對文字；要改成結構化的種類，`worktrees.rs` 逾時那一行的 `Err(format!(…))` 要改成回傳帶種類的錯誤（例如 `Note::WorktreeTooSlow`），由 `account.rs` 直接用，不經 `cause::of_branch`。
- 同一個倉庫一次只建一個 worktree（以 Mac 上的倉庫路徑排隊，帳號和本機 agent 共用）；等待時說明「同一個儲存庫正在幫另一張任務建立工作樹……」（`WorktreeQueued`，種類照舊是 `starting`），輪到後換回原本的「從 … 開始」。排隊等待不算在 `SETUP_LIMIT` 裡，可以取消。
- 已經登記、但 git 還鎖著（`locked`，`worktree add` 做到一半被中斷留下的）的 worktree 不再拿來接著做，拿掉重建；Claude Manager 自己從不鎖任務的 worktree。
- 沒做（需要決定）：改在 Mac 這側建 worktree、sparse checkout。

#### 平行 checkout、排隊與快速清理（使用者回報，2026-11-25）

回報：經共用資料夾建檔每個約 13 ms（Mac 上不到 1 ms）、`git worktree remove` 約 2 分鐘、很多任務同時開工互相拖慢，卻看不出在排隊。

- **平行 checkout**：建 worktree 的那一個指令帶 `git -c checkout.workers=8`（`git_worktrees::CHECKOUT_WORKERS`；任務與本機 agent 都經 `worktrees::place`，只有這一處），不寫進任何 git 設定。`checkout.thresholdForParallelism` 用 git 的預設（100 個檔案以下照舊一個一個建）。git 2.32 起支援，Linux 裡是 2.47。
  - 實測（2026-11-25，這台 Mac 的內建 SSD；拋棄式 VM（4 核、3.9 GiB）以 `cm-instance` 的 e2e 開機、0.1.44 的 helper；本 repo 的 clone，7,288 個檔案、45 MiB）：1 個程序 3.7 秒、2 個 3.1 秒、4 個 2.3 秒、8 個 1.7～2.3 秒、16 個 1.6 秒。
  - 選 8：比 1 個快一倍以上，再加倍幾乎沒有差別；兩個 worktree 同時建時合計 16 個，剛好是一個帳號共用資料夾裝置的 16 條 worker。
  - 這台 Mac 每個檔案約 0.2～0.5 ms，回報的電腦是 13 ms；那裡快多少沒有量過。
- **整台電腦同時最多建 2 個**（`worktrees::MAX_MAKING`，所有儲存庫、帳號與本機 agent 合計），同一個儲存庫照舊一次一個。逾時後兩次嘗試之間的 30、60 秒不佔名額（先讓出、等完再排隊）；自動重試之間（協作對象休息 1、2、4 分鐘）本來就不佔。重試依的「git 太慢」只認 `worktrees.rs` 寫的那一句（`git worktree took longer than <時間>; tried …, with … being made at once`），git 自己的訊息碰巧有 took longer than 不算（`worktrees::is_too_slow`）。實測（同上，每個 8 個 checkout 程序、各自的儲存庫）：同時 1 個 1.6 秒；同時 2 個各 2.1～2.2 秒；同時 4 個各 3.5 秒，合計吞吐只多約兩成。上限 2 時 4 個任務約 2.1 秒完成兩個、4.2 秒完成另外兩個：先輪到的先開工，總時間差不多。
- **排隊**：輪不到的任務照舊是 `starting`，`noteKind` 改成 `worktree_queued`（原本和 `starting` 共用），`TeamJob.worktreeQueue` 說在等什麼與前面還有幾個：`{reason: repository|capacity, ahead}`。
  - `repository` 的 `ahead` 是同一個儲存庫正在建的加上排在它前面的；`capacity` 是正在建的加上所有排在它前面的。
  - 依到達順序；排在前面的任務等的是正在忙的儲存庫時，後面別的儲存庫的任務可以先用空出的名額。
  - 位置變了就更新說明（第一次存進資料庫，之後只通知 App）；輪到的那一刻換回「從 … 開始」，git 在建的時候不再寫排隊中。
  - 說明例如「同一個儲存庫正在幫另一張任務建立工作樹，一次只建一個，免得互相拖慢；前面還有 2 個，輪到後從 … 開始。」「正在排隊建立工作樹：Claude Manager 所有儲存庫合計一次最多建 2 個，免得互相拖慢；……」（四種語言）。逾時的錯誤文字（`git worktree took longer than …`）不變。
- **App**：協作看板照舊放在「進行中」（已交給協作對象，只是還沒開工）；列上的圖示是佇列的時鐘，第二行寫「排隊中 · 前面還有 2 個」或「排隊中 · 下一個建立工作樹」；任務詳情的狀態寫「排隊中」，下面是 daemon 的整句說明（四種語言；`boardModel.ts` 的 `isWorktreeQueued`、`rowText.ts`、`TaskRow.tsx`、`TaskDetail.tsx`）。不放進「待完成」：那一區可以拖曳排序，排隊建 worktree 的任務不在主帳號的佇列裡。
- **排隊中的任務佔不佔名額**：照舊算一段「還沒開出程式的執行」（MCP 連線與記憶體的空間，〈帳號暫不接單〉），也佔協作對象的同時任務數。這是對的，不改：它輪到後一定會開一段 Claude Code 工作階段，那時排程不會再檢查一次；不算的話，排程會把更多任務交給同一個協作對象，之後一起開工就超過空間，多交出去的任務也只會排在同一條隊伍後面。
- **快速清理（`team.clean`、`team.delete`）**：仿照桌面版對話分頁的做法（c8855d28），全在同一個 Linux 裡：
  1. 把 worktree 裡除了 `.git` 以外的東西改名搬進旁邊的 `.claude/worktrees/.cm-task-aside.<worktree 名稱>.<亂數>`（改名一個請求，刪檔每個檔案一個）。名稱帶著它屬於哪個 worktree；和桌面版的 `.cm-removing-*` 分開，兩邊互不清理（桌面版只清自己的）。
  2. 沒有強制時再看一次：搬開的檔案有沒有未 commit 的變更（`git --work-tree=<搬開處> status`），以及 worktree 裡除了 `.git` 還剩什麼（沒搬走的、搬開之後才寫進去的）；有就全部搬回去、要求強制。
  3. `git worktree remove --force` 拿掉只剩 `.git` 的 worktree，git 自己的清單照常更新（不用 `prune`）。
  4. 以 `setsid -f` 另開的程序刪掉搬開的東西（在真的 Linux 驗過：那一次的指令結束後仍然刪完）。
  - 同一個儲存庫一次只做一個清理（`Worktrees::cleanup`）。清理中的任務（`Entry::is_cleaning`，從檢查狀態到結束，每一種結束都會清掉）不能 `reply`、`resume`、`send_back`、`retry`，排程也不開始它，回絕時說「the task's worktree is being cleaned up…」；同時再清一次也回絕。
  - 沒拿掉（有變更、git 失敗）就全部搬回去；名稱已經被佔用、搬不回去的改名成 `.cm-task-kept.<worktree>.<亂數>`，從不刪；搬不回去（含 Linux 停了、指令沒跑成）時任務的說明寫檔案在哪裡（`noteKind: files_set_aside`，四種語言）。
  - **沒做完的清理**（`team/leftovers.rs`）：搬開之後、拿掉或搬回去之前 Linux 停了或 Claude Manager 結束，檔案留在搬開處，worktree 只剩 `.git`。之後在那個 worktree 做任何事之前先處理：任務每次執行開始前（帳號與本機 agent，讀這台電腦上的資料夾，沒有搬開處就不跑任何指令），以及同一個儲存庫每次清理開始時。git 還列著那個 worktree 就搬回去；git 已經不列（拿掉後才停的）就刪掉。不再依時間刪：只有 git 不列的才刪，所以不會刪到另一個清理正在用的。搬不回去時這次執行直接失敗，說明檔案在哪裡，協作對象不會在缺檔的 worktree 裡工作；處理後按「再試一次」。沒有在 daemon 啟動時掃（那時 Linux 都還沒開），下一次用到那個 worktree 時才處理。
  - worktree 有 `.gitmodules` 而且沒有強制時照舊由 git 決定（git 不刪有子模組的 worktree）。強制時不再先跑一次 `git status`。
  - daemon 不在 Mac 上對共用資料夾跑 git（`docs/git-guard.md`）。
  - 實測（同上的 VM 與儲存庫）：直接 `git worktree remove --force` 1.4～2.1 秒，搬開後 40～120 毫秒（另外在背景刪）。
- **驗證**：`team/worktrees.rs` 的單元測試（每個儲存庫一次一個、合計上限、忙的儲存庫不擋後面別的、離開隊伍）；`git_aside.rs`（真的 `sh` 與 git：搬開後只剩 `.git`、git 拿掉並忘掉它、之後寫進去的看得到、連結只刪不跟、搬回去、名稱被佔用時兩邊都不丟），搬開與背景刪除的腳本也在拋棄式 VM 的 Debian 裡跑過（GNU 的 `mv`、`setsid`）；`team/tests_capacity.rs`（fake：指令帶 `-c checkout.workers=8`、排隊的位置與說明）；`team/tests_cleanup.rs`（fake，腳本在這台電腦真的跑：清理的順序與搬回去、搬開後才寫進去的要求強制、沒做完的清理在下一次執行前搬回去而 git 不列的在下一次清理時刪掉、桌面版的不碰、搬不回去時任務失敗並說明而協作對象沒有開始、清理中不能接著做或重試）；App 的 `boardModel.test.ts`、`worktreeQueued.test.tsx`。回報那台電腦的速度、很多帳號同時建 worktree 沒有實測。

### 開工時沒有工具（`stream.rs`、`supervise.rs`，2026-11-25）

一則使用者回報的第 2 項：協作帳號的工作階段開工時 `host` 與 `task` 兩個 MCP 伺服器都沒連上（`CONNECTION_CLOSED`），什麼都做不了就結束，任務卻算完成。記錄裡那一刻（11-25 05:55:46～48 UTC）hub 連續拒絕 13 個連線，原因是「this account has too many MCP connections open」：當時每個帳號同時最多 32 個 MCP 連線（`mcp/limits.rs` 的 `MAX_CONNECTIONS`），每個 Claude Code 工作階段佔 5 個，那個帳號已有 6 個工作階段（30 個）。

- 協作帳號的執行讀 `init` 的 `mcp_servers`：`host` 或 `task` 是 `failed` 就送 TERM 結束，不記這段對話，說明「Claude Code in X started without its host and task tools…」（`ToolsMissing`，種類 `claude_did_not_start`）。
- 不管準備花了多久都當成開工失敗：照〈一開始就失敗、可望自行恢復的〉重試（最多 4 次、協作帳號休息 1、2、4 分鐘），在同一個 worktree 重新開始；還沒讀到的追問留給下一次。本機 agent 不受影響。
- 上限已調整（2026-11-25 決定，規則見 `docs/mcp.md`〈檢查每一個請求〉）：每段對話同時最多 16 個、每個帳號 128 個 MCP 連線，整台電腦所有帳號合計最多 256 個在這台電腦上啟動的 MCP 程式；被這些上限擋下的不花速度的額度。以每段工作階段 5 個伺服器算（回報裡的帳號），一個帳號可以同時開 25 段，回報裡的 6 段（30 個）不會再被拒。真的碰到上限時（例如整台電腦的程式已滿），一樣照上面的方式重試，最後失敗並說明原因。

### 帳號暫不接單（`scheduler/health.rs`，2026-11-25）

使用者回報：一個 Team 帳號 Linux 裡的 `~/.claude/.credentials.json` 被 Claude Code 清空（`claudeAiOauth` 的 `accessToken`、`refreshToken` 是空字串、`expiresAt` 是 0），之後每個任務都以「OAuth session expired and could not be refreshed」失敗；帳號頁與 `helpers` 卻仍說登入中，任務一直派過去。另一個帳號在 0.1.42 開著 5 個任務時，新任務拿不到 `host` 工具（帳號的 MCP 連線已滿）。兩種情況都改成：排程不派工給它、任務等著並說明原因，不會失敗；狀況解除後自動開始。

- **登入失效**：Claude Code 2.1.332 在 Anthropic 以 `invalid_grant` 拒絕續期時清空憑證（或標上 `loginEnded`），`~/.claude.json` 的 `oauthAccount` 仍在。讀登入帳號的腳本（`cm-instance/src/account.rs`）同時讀 `.credentials.json`：`claudeAiOauth` 有 `loginEnded`，或 `refreshToken` 是空字串而 `accessToken` 也沒有值，就多印 `"loginEnded": true`；任何權杖與它的長度都不離開 Linux。`CLAUDE_CONFIG_DIR` 是絕對路徑時兩個檔案都從那裡讀。只有 access token、沒有 refresh token 的不算失效（到期前仍可用）；讀不到憑證檔也不算。
  - `InstanceStatus.signInEnded`（只在 true 時出現）：`signedInAs` 仍是原本的 email。帳號頁那一列的 email 旁換成警告圖示，下方一行說明與［打開終端機］（開一個 Claude 分頁，在裡面 `/login`）。
  - 什麼時候重讀：原本的時機（開機完成、`claude` 工作階段結束、被監控的帳號 Linux 回報登出），加上協作帳號的執行以「未登入」類的錯誤結束（`cause::says_signed_out`，含「OAuth session expired」）、聊天分頁的一輪以這類錯誤結束（外掛的 `turn_end`，`reason: error` 的 `detail`）。登入連結送出後每 2 秒讀一次、最多 10 分鐘，讀到失效也繼續讀，直到重新登入。
  - 重新登入後：排程立刻重排一次（`team/sign_in.rs` 跟著帳號狀態的事件），因為登入而失敗的開工休息（`start_failures`）一併取消，等著的任務自動開始。
- **記憶體不夠**（使用者回報，2026-11-25）：Linux 約 3.9 GiB，開 4～5 段 Claude Code 後可用記憶體不到 1 GiB，主帳號與使用者都看不到。排程讀協作帳號 Linux 的 `MemAvailable`（含 Linux 隨時能放掉的檔案快取）：不到 600 MiB ×（1 ＋ 還沒開出程式的任務 ＋ 30 秒內開始的執行）就暫不接單（`scheduler/health.rs` 的 `SESSION_MEMORY`）。600 MiB 是一段工作階段連同它的 MCP 程式的估計（回報裡 4～5 段用掉約 3 GiB），沒有實測。
  - 只在需要時讀：排程有等著開始的任務時，讀主帳號清單裡 Linux 正在執行的協作帳號；`helpers` 被呼叫時也讀。和用量表共用同一次讀取（`meters/capacity.rs` 經 `instance.usage` 的 Linux 讀數，每個帳號最多每 15 秒問一次 Linux），不另外輪詢、不開機、不算活動。讀數依 Linux 回答的時間（`LinuxUsage.read_at`）算：Linux 60 秒沒回答（問了沒回答時讀取會再給上一次的答案）或 60 秒沒人問就不算數，不擋；所以沒有任務在等時，App 上的「記憶體不足」一分鐘內消失。每次最多等 1 秒（`CAPACITY_BUDGET`，Linux 有 5 秒可以回答）：沒等到就用上一次的讀數，讀取在背景繼續、留給下一次，排程那一輪與 `helpers` 不會被它卡住；`helpers` 同時讀所有協作帳號。
  - 叫醒：沒有事件，照每 30 秒一輪；記憶體空出來後下一輪開始。
  - `helpers` 的帳號（Linux 執行中）多了 `linux: {memoryAvailableMiB, memoryTotalMiB, cores, sessions}`（`sessions` 是帳號狀態的工作階段數：任務、聊天分頁、終端機與指令都算）；不夠時 `restReason: memory_low`，`problem` 寫可用多少、總共多少、開著幾段，並說使用者可以在帳號設定 › 沙箱 › 資源調高記憶體上限、下次啟動生效。額度用完照舊蓋過它。
  - App：協作對象寫「沙箱記憶體不足，空出記憶體才派工」，詳細頁說明怎麼調高記憶體上限（下次啟動生效）；任務列「Lucky 的沙箱記憶體不足，等有空間」，詳情說明會自己開始與怎麼調高（四種語言）。預設的記憶體不變（使用者決定：VM 的記憶體跟著實際用量，調高上限對這台電腦的成本很小）。
  - 幾種同時出現時：登入失效最先；記憶體不夠排在連線滿之前（使用者能調高記憶體）。
  - 驗證：`scheduler/health.rs`（剛好容得下一段、算上要開始的、不會溢位）、`meters/capacity.rs`（一分鐘沒讀就忘掉）、`team/tests_capacity.rs`（fake：指定的任務等著並說原因、`helpers` 的欄位與說明、`list_tasks` 的說明、`team.rests`、記憶體空出後開始；第一個任務還在建 worktree 時，第二個因為它會用掉的記憶體而等）、App 的 `RestNote.test.tsx`、`waitWords.test.tsx`。真的帳號、真的工作階段用多少記憶體沒有測。
- **MCP 連線滿了**：排程讀帳號目前開著的連線數（所有對話合計，`AccountBridge::open_connections`）。一個帳號「再開一段工作階段的空間」以每段對話的上限 16 條計（`MAX_CONVERSATION_CONNECTIONS`）：一段 Claude Code 工作階段通常 7 條（host、chrome-devtools、cm-feedback、cm-pages、ssh、task 或 team、一個使用者自己的伺服器），但使用者每多一個伺服器就多一條，只有 16 是 daemon 保證的數字；多留的 9 條不到帳號上限（128 條）的一成。還沒開出程式的任務（`starting`）與 30 秒內開始、可能還在連線的執行，也各算一段：開著的連線 ＋ 16 ×（這些執行 ＋ 1）超過 128 時，這個帳號暫不接單。
  - 叫醒：帳號的一條連線關閉時，若它正因為滿了而暫不接單，排程立刻再看一次；否則照每 30 秒一輪。
  - 這台電腦合計 256 個 MCP 程式的上限（`MAX_PROGRAMS`）沒有算進來：碰到它時照〈開工時沒有工具〉重試。
- **兩種都一樣**：
  - 任務的 `waiting` 是 `worker_resting`，`rest` 是 `sign_in_ended`、`memory_low` 或 `connections_full`，沒有 `until`。幾個帳號都不能接時，先說會自己解除的 `connections_full`；有已知結束時間的休息（額度、開工失敗）優先說那個。
  - 主帳號以名字指定（`delegate`，`is_handed_now`）也不會開始，和額度用完一樣；開工失敗的休息照舊可以略過。手上的任務（需修改、回答後接著做）也等它，不交給別人。
  - `team.rests` 與事件列出這些帳號，沒有 `until`，排在有時間的後面；排程每一輪比對，有變化才送。`helpers` 的帳號帶 `restReason: sign_in_ended`／`memory_low`／`connections_full` 與英文說明 `problem`，連線滿時另有 `mcpConnections`（`open`、`limit`）；登入失效蓋過額度，額度蓋過連線滿。
  - 協作頁的協作對象寫「已登出，重新登入前不派工」「工具連線開太多，等一些關閉才派工」，詳細頁的說明改成連以名字指定的也不派；任務列與詳情寫「Lucky 已登出，等它重新登入」等（四種語言）。
- 沒做：發現失效前已經開始的那一次執行仍會失敗（之後的才會等）；回報裡「多個對話共用憑證時續期要互斥」是 Claude Code 自己的行為，Claude Manager 不碰憑證。
- **因登入失效而失敗的任務自己接著做**（2026-11-25，使用者回報）：`team/sign_in.rs` 跟著帳號狀態，看到一個帳號從不能用（`signedInAs` 沒有或 `signInEnded`）變成能用（daemon 這次啟動後第一次聽到的狀態不算），就把那個帳號最近 72 小時內以「未登入」（`SignedOut`）失敗的任務照「再試一次」排回去（`by` 沒有、說明是上次停下的原因），開工失敗的休息也一併取消。每次算一次自動重試（和〈一開始就失敗、可望自行恢復的〉共用最多 3 次，有報告或使用者按「再試一次」才歸零），所以登入一直反覆失效也不會一直跑下去；更早失敗的、或次數用完的，照舊等使用者按「再試一次」。
- **驗證**：`cm-instance` 的 `account::tests`（清空與標記失效、正常、沒有憑證檔、壞檔案、沒有帳號、`CLAUDE_CONFIG_DIR`、輸出不含權杖）、`instance/actor/runtime.rs`（狀態跟著變）、`team/scheduler/health.rs` 與 `plan/health_tests.rs`（指定的、一般的、接著做的任務都等；同一輪開始的與還在連線的各佔一段；說哪一個原因）、`team/tests_health.rs`（fake：`helpers` 的欄位、`team.rests` 的順序、重新登入後自動開始並取消休息、連線關閉才叫醒、執行以登入失效結束時重讀、跟著帳號狀態事件）、`cause.rs`、`chat/runner/side.rs`，App 的 `AccountRow.test.tsx`、`RestNote.test.tsx`、`waitWords.test.tsx`。真的帳號、真的 VM 沒有測。

### 工作中協作對象不見了

- 已經做了一陣子（超過 90 秒）才因網路或程式結束、沒有報告（`NoReport`／`AgentNoReport`、網路錯誤），或協作帳號的 Linux 在它工作時停止（`HelperStopped`）：任務回到佇列，有對話就在同一段對話接著做，沒有就從原本的起點重新開始；說明「還沒回報就中斷了：…」，並以「暫停」通知父對話它為什麼在等。之後回報或失敗的通知會取代這則。
- 同樣最多 3 次，之後就是上面的「連續失敗」。
- daemon 重新啟動時執行中的任務由核心排回佇列（`Requeued`）；daemon 一直在跑時的掛住由執行迴圈結束（下一節）。

### 執行迴圈的看門狗（`supervise.rs`、`watchdog.rs`）

- **報告後程式不結束**：有報告、輸入也關了，120 秒內沒結束就送 TERM（5 秒後 kill），以那份報告完成（進入驗收）。客戶的本機 agent「寫完報告、網路錯誤、一直顯示執行中」就是程式掛住；本機程式的結束本身都有回報（`agents/process.rs`）。
- **報告後才出錯**：之後的錯誤不再蓋掉報告；以報告完成，錯誤寫進即時過程（stderr），說明「回報後程式以錯誤結束：…，報告仍然有效」（`ErrorAfterReport`）。Codex 的最後一則是最終訊息、接著因連線中斷（stream disconnected、network、timed out…）失敗時，那則訊息就是報告。
- **協作帳號停了、輸出卻沒結束**：`ending` 觸發後 30 秒結束；每 30 秒比對協作帳號 Linux 的啟動時間，停了或重開過都算。有對話就 `paused`（`HelperStopped`），由上面的規則排回佇列。
- **太久沒有動靜**（取代任務時間上限，2026-11-19 使用者決定）：協作對象的任何輸出（stdout、stderr）都算進度。執行迴圈只多記一個「安靜到期」的時間，不另外輪詢。
  - 可以安靜多久：步驟之間 20 分鐘；步驟中（工具呼叫開始了、還沒有結果，Claude Code、Codex、Gemini、Antigravity 的解析都是這個意思；自訂程式沒有步驟，一律算步驟之間）3 小時：編譯、測試、排在別台機器編譯佇列裡等的指令都會安靜很久，停掉它會打掉它在等的工作（2026-11-25 起；原本 45 分鐘，一則回報裡的 Antigravity 在 45、72 分鐘被停下）。這次執行撐過的最長一段安靜（之後又有輸出）的兩倍比較長時用兩倍，最多 6 小時：編譯要 30 分鐘的任務，之後可以安靜 60 分鐘。一輪結束後等輸入的 120 秒不算。
  - 到期：TERM，5 秒後 kill；有對話（或會重新執行的自訂 agent）就 `paused`，說明「X 在『<步驟>』這一步（或：在步驟之間）N 分鐘沒有任何輸出，Claude Manager 已停止這次執行，並請它先檢查目前的狀況再繼續」（`Unresponsive`，N 是實際套用的上限），排回佇列在同一段對話接著做，以「暫停」通知父對話。
  - **進度確認**：接著做的那次執行收到的不是「Continue the task you were working on.」，而是 `[Progress check from Claude Manager]`：多久沒有輸出、在哪一步（或步驟之間），請它先查清楚那一步做完了、卡住了，還是留下做一半的程序或檔案，再繼續任務；長時間的工作放到背景並定時查看，進度才看得到。它最了解自己的任務，所以由它檢查。這則存在待送訊息（`pending_message`），之後的追問接在後面一起送。協作說明也有一句：Claude Manager 依步驟追蹤進度，耗時的工作放背景定時查看，太久沒動靜會被停下並要求檢查。
  - 和其他自動排回一樣算重試次數（最多 3 次，回報後歸零）。用完時 `failed`，說明「Claude Manager 請 X 檢查狀況並繼續 N 次後，它仍然沒有進展：最後一次 M 分鐘沒有任何輸出…」（`NoProgress`，`noteKind` 是 `gave_up`），立刻通知（needs you）。

### 工作中傳給讀不到的協作對象（Codex）

- `message_task`、`team.steer` 的回答與 App 的輸入框都說明：這次執行結束後才送；如果它先完成任務，訊息會等下一次回覆一起送。
- 執行以報告結束（待驗收、已完成）時，等著的訊息不再開新的執行（以前會把已完成的任務叫醒），而是放進任務的待送訊息，下一次回覆、送回修改或繼續時一起送；即時過程標成「排隊中」並說明原因，任務照常通知「已完成」。要求中斷（`when: interrupt`）或帶圖片的訊息照舊接著執行（圖片只能隨執行送出）。


### 用量上限

- 執行以用量上限結束（Claude Code 2.1.330 的「You've hit your 5-hour limit／weekly limit／Opus limit · resets …」，舊版的「usage limit reached|<Unix 時間>」，Codex 的「usage limit reached … try again at …」等，`cause.rs`）：重置時間照舊由 `cause::limit_until` 讀（`7pm (Asia/Taipei)`、`at 3:15 PM`（這台電腦的時區）、`Nov 20, 5pm (…)`、Codex 的 `at Nov 28th, 2026 3:05 PM`、`in 2 days 3 hours`、Antigravity 的 `in 127h14m10s`、Unix 時間；看不懂或已過去就 30 分鐘，這台電腦上的 agent 是 2 小時（`AGENT_LIMIT_REST`），最多 7 天）。帳號的上限記進它的額度紀錄，之後怎麼辦見〈額度與自動調度〉；這台電腦上的 agent 照舊休息（`Rests`），期間不派給它、它的任務也不重啟，`helpers` 列出 `restingUntil` 與 `restReason: quota`。這不算失敗次數。
- **提早結束**（使用者回報，2026-11-26）：Antigravity 說「Resets in 127h…」，使用者的額度提早幾天就恢復了，Claude Manager 卻一直等到記下的日期；按「檢查」只更新版本與模型清單；主帳號以名字指派也照樣排隊，和協作頁「以名字指定的仍會開始」不符。使用者決定（AskUserQuestion，皆選推薦）：
  - 協作對象詳細頁的「暫停派工」（帳號用完額度時在「額度」段落）有「現在試試」按鈕（`team.endRest`）：結束因用量上限或開始就失敗的休息，下一輪排程就可能派給它。帳號的上限與快用完的讀數改為「尚未讀到」（存進 `team_quota`，重啟後仍是），等它的 Claude Code 再回報。登入失效、記憶體不足、MCP 連線滿這幾種不受影響。
  - 這台電腦上的 agent 按「檢查」沒有問題時也一樣結束（檢查讀不到額度，只是讓下一個任務先試）。
  - 主帳號以名字指定交給一個因用量上限休息的 agent（`delegate`，`is_handed_now` 而且任務綁定這個 agent），任務立刻開始；帳號的上限是 Claude 自己回報的讀數、閒置時也會重查，照〈額度與自動調度〉以名字指定也照等，協作頁的說明分開寫。
  - 還沒恢復時，那一次執行很快就以上限結束，任務回到佇列、agent 照新訊息再休息（帳號記回讀數）；不算失敗次數。
  - 驗證：`scheduler/rest.rs`、`quota/book_tests.rs`（`lift`）、`scheduler/named_tests.rs`、`agents/tests_quota.rs`（檢查與 `team.endRest` 結束休息後等著的任務開始、還沒恢復時再休息、以名字指定的立刻開始）、`tests_quota.rs`（帳號「現在試試」後任務在原帳號重開、重啟後仍有效、再碰到上限又記回）、`tests/team.rs`（協定）。
- Antigravity 的「Individual quota reached … Resets in 127h14m10s」以前不算用量上限，開工就 `failed`；Codex 的「try again at Nov 28th, 2026 3:05 PM」以前讀不懂，休息 30 分鐘後重啟、又立刻失敗，一直循環（使用者回報，2026-11-25 修正）。
- API 本身的流量限制（429、`rate_limit_error`、「Rate limit exceeded」）幾分鐘就過去，照〈一開始就失敗、可望自行恢復的〉重試，不算額度用完。一行的「成功」結果只有 Claude Code 自己的說法（「You've hit your」「usage limit reached」「Not logged in」等）才算上限或未登入，「Added rate limiting」這種報告照常進入驗收。

## 額度與自動調度（2026-11-21）

使用者回饋：Ultra 沒額度了，它名下的工單排不到 Tim、只能新開工單，先前的工作接不下去；希望主帳號隨時知道各帳號的額度，自動分辨 5 小時與週額度，全程不必有人介入。使用者決定（2026-11-21）：額度用「執行中即時讀＋閒置時定期查」、續接用「同一個工作資料夾、同一條分支、接續同一段對話」、門檻 5 小時 90%／每週 95%、介面是協作對象清單加額度條、時間軸記交接、全部沒額度時看板一行提示。判斷與調度由主帳號的排程（daemon）做，不叫醒主帳號的 Claude，也不耗它的額度。

**額度從哪裡來**（只用 Claude Code 的公開輸出，`team/quota/`）

- 執行中：`claude -p --output-format stream-json` 在某個額度視窗的讀數變動時印 `rate_limit_event`（`rate_limit_info` 的 `status`：`allowed`／`allowed_warning`／`rejected`，`rateLimitType`：`five_hour`、`seven_day`、`seven_day_opus`、`seven_day_sonnet`…，`utilization` 0–1，`resetsAt` Unix 秒）。`stream.rs` 讀出後立刻記下，不必等執行結束；`@internal` 的欄位不讀。
- 執行以上限結束：先看這次執行的 `rejected` 事件（有確切的重置時間與種類）；沒有時看訊息文字（「5-hour」→ 5 小時；「weekly」「Opus limit」「Sonnet limit」「Fable limit」→ 每週；都沒寫時重置在 5 小時內算 5 小時，更遠算每週）。
- 閒置時：主帳號有等著開始的工單時，它清單裡 Linux 正在執行、沒有在跑工單、讀數超過 10 分鐘的帳號，在 daemon 自己的工作階段（`open_service`，不算活動，不會讓 Linux 一直醒著）執行 `claude -p /usage --output-format stream-json --verbose --no-session-persistence --strict-mcp-config`，讀那則訊息上的 `usage_report.rate_limits.limits[]`（`session` → 5 小時、`weekly_all` → 每週、`weekly_scoped` → 某模型的每週）。每個帳號最多 10 分鐘一次、同時兩個；不會為此開機。這個結構化輸出 Claude Code 標為實驗性、只在以 claude.ai 登入的訂閱帳號提供，讀不到就等下次，也不影響執行中的讀數。實測（2026-11-21，Demo1，Linux 裡的 Claude Code 2.1.327，以長期權杖登入）：`-p /usage` 不呼叫模型（API 時間 0、花費 $0），但只回這次工作階段的花費摘要，沒有 `usage_report`；所以這類帳號要等執行中的事件或執行以上限結束才有讀數，介面寫「尚未讀到額度」。同一次實測的一般 `-p` 執行也沒有 `rate_limit_event`：額度狀態沒變時 Claude Code 不發（依程式碼，通常在接近或碰到上限時才發）。
- 沒帶用量百分比的 `rate_limit_event`（`utilization` 是選填）不會蓋掉同一個視窗（重置時間差一分鐘以內）先前讀到的百分比。`helpers` 每個帳號都列 `fiveHour` 與 `weekly`；還沒讀到百分比的視窗（或整個沒讀到）帶 `unread` 說明怎樣才讀得到，不再只有 `null`（使用者回報，2026-11-25）。
- 讀數存在 `team_quota`（每個帳號每種視窗一筆，`0049_team_quota.sql`），daemon 重啟後照樣有效；重置時間過了的讀數不再算數。
- 所有帳號（2026-11-22）：聊天分頁的 `cm` 外掛送的 `usage` 事件與被監控席位的 `Usage` 行也進同一本（`quota/session.rs`），不只協作對象有讀數；手機的帳號總覽讀的就是這些，見 `docs/daemon-chat/remote.md`〈帳號總覽〉。排程因此也看得到協作對象在聊天分頁裡用掉的額度。

**怎麼判斷**（`quota/book.rs`）

- 5 小時視窗取 `five_hour`；每週取各個 `seven_day*` 裡最滿的一個（某模型的每週用完也算）。
- **用完**（`limited`）：任一視窗 `rejected`，到它的重置時間。兩個都用完時以每週為準。
- **快用完**（`nearly_full`）：5 小時 ≥ 90% 或每週 ≥ 95%（`NEARLY_FULL_*_PERCENT`）。不派新工單給它，它手上的（含送回修改、回答後接著做的）照常做完。
- **5 小時用完**：它手上做到一半的工單等它恢復，在同一段對話接著做；新工單給別人。
- **每週用完**（而且一小時內不會重置）：它所有沒在執行的工單（排隊、需修改、回答後要接著做的）交給其他符合資格、沒用完也沒快用完的帳號；原本以名字指定給它的（`delegate`，資格只寫它）放寬成任何人。還沒開始的指定工單，在它每週快用完時也一樣交出去。
- 排序：同樣忙的帳號，額度剩較多的先（以十個百分點為一級，差幾點不打亂使用者的順序）。
- **沒有人能接**：工單留在佇列，`waiting` 是 `worker_resting`、`rest: quota`、`window`、`until`（最早恢復的那個帳號）。排程在那個時間自己醒來（不只每 30 秒一輪），恢復的帳號接著做。主帳號的對話收到一次說明（「X 的本週額度已用完……沒有帳號能接時，等最早恢復的帳號」，不叫醒背景驗收），App 看板頂端一行「N 張工單在等額度恢復，最早 HH:MM 自動繼續」。
- 主帳號以名字指定給一個額度用完的帳號（`is_handed_now`）也不會開始；開始失敗後的休息照舊可以略過。登入失效、MCP 連線滿的帳號也一樣（〈帳號暫不接單〉）。這台電腦上的 agent 不同：以名字指定時，用量上限的休息也略過；使用者也可以按「現在試試」讓帳號提早接單（〈用量上限〉的「提早結束」）。

**交接**（`scheduler/plan.rs`、`scheduler/mod.rs`、`handover.rs`）

- 工單的 worktree 與分支在共用資料夾裡（Mac 上每個帳號路徑相同，Windows 都是 `/mnt/cm-host/…`），接手的帳號直接在**同一個 worktree、同一條分支**接著做：已提交與未提交的變更都在，起點 commit 不變，審查看到的是完整的變更。分支名稱仍是第一個帳號的（`cm/ultra/T-0012`），commit 的作者是實際做的帳號（`GIT_AUTHOR_*` 依當下的協作對象，不依分支名）。
- 帳號之間共用對話庫（`docs/conversation-sync.md`），所以接手的帳號以 `--resume <同一個工作階段>` 接續同一段對話，第一則訊息是 `[Handed over from Ultra to Tim] …`：前面都是 Ultra 的工作、先 `git status`、`git log <起點>..HEAD` 看停在哪裡再繼續。
- 實測（2026-11-21，安裝在這台 Mac 的測試版）：Demo 的 T-0031 由 Demo1 建立未提交的檔案並記住一個暗號，送回修改後「換人做」，Demo2 以同一個工作階段、同一個 worktree 接手，答出只在 Demo1 對話裡的暗號、提交了 Demo1 留下的檔案，作者是 `Demo2 (Claude Manager)`；歷程記一筆 `reassigned`（`contextLost: false`）。另以 `claude -p --resume` 直接驗過含思考區塊（有簽章）的對話由 Demo1 交給 Demo 接續也正常。這幾個帳號查不到身分資訊，無法確認是不是不同的 Claude 帳號。
- 接不上對話時（任一帳號關了對話同步、工作階段不在對話庫，Claude Code 回「No conversation found」；或跨帳號的思考區塊簽章被拒，實測沒有遇到）：不算失敗，排回佇列由同一個帳號在同一個 worktree 開新對話，訊息前面是交接說明（`[Handed over] …`、之前的報告摘要），後面是原本的任務。交給這台電腦上的 agent 或從 agent 交出時一律這樣。
- worktree 已被清理（`team.clean`）時才另開分支：新的協作對象從舊分支的最新 commit 開始。
- 歷程記一筆 `reassigned`：自動的 `by: leader`、`cause: weekly_limit`、`to`（接手的帳號）、`contextLost`（對話沒帶過去時為 true）。
- **手動換人**（`team.reassign`、`reassign` 工具、App 的「換人做…」）也一樣保留 worktree、分支與對話；適用等待中、已暫停、失敗的工單。工單記下離開的協作對象（`team_jobs.avoid_worker`），只要還有其他符合資格的，就不會再排回它。

**介面**：協作對象清單每個帳號兩條細額度條（5 小時、本週）與狀態（可接單／快用完／5 小時用完，HH:MM 恢復／本週用完，… 恢復），詳細頁有更新時間；工單時間軸的交接寫「Ultra 本週額度用完，改由 Tim 接著做」；`team.quota` 方法與事件（`docs/protocol.md`）。

**驗證**：`team/quota/book_tests.rs`、`quota/readings.rs`、`scheduler/plan_tests.rs`（週額度交接、5 小時等待、沒人能接時等最早恢復、快用完不接新單、指定給額度用完的帳號不開始、額度多的先）、`tests_quota.rs`（fake harness：週額度用完由 Other 以同一段對話與 worktree 接手、5 小時等原帳號、手動換人保留對話、接不上對話時在原 worktree 重開、執行中的讀數擋下新工單、另一張工單的報告不會解除上限、一行報告提到 rate limiting 照常驗收、重啟後讀數仍在、閒置帳號的 `/usage` 查詢）、`cause.rs`（新版訊息與視窗、429 不算額度）。真實帳號的實測見上方〈交接〉與〈額度從哪裡來〉；週額度用完的自動交接沒辦法在真實帳號上觸發，只有 fake harness 的測試。

### 暫停與組織帳號

- 實測 `claude -p` 2.1.327：工作中送 SIGINT，輸出 `subtype: error_during_execution`、`is_error: true`、沒有 `result` 文字，以 0 結束；還沒 `init` 時什麼都不印。暫停本身不呼叫 Claude、不做任何驗證。
- 原因（推測，沒有組織帳號可實測）：daemon 在協作對象剛啟動、步驟之間就送出中斷，組織帳號啟動時的組織驗證被打斷，執行以「還沒開始對話」失敗，stderr 留下「Unable to verify organization…」；另外中斷後印出的一行非錯誤文字會被當成報告或失敗原因。
- 修正（`supervise.rs`）：中斷等到對話開始（最多照原本的 60 秒暫停寬限）；中斷時還沒有報告的，結束時印出的一行字不決定結果，有對話就是 `paused`；暫停前已經有的報告照常進入驗收。

### 組織關掉 bypassPermissions 時

- 協作帳號以 `claude -p --permission-mode bypassPermissions` 執行。組織的管理設定 `permissions.disableBypassPermissionsMode: "disable"` 讓它退回 `default`，worktree 裡的寫入、`git add`／`git commit` 都被拒絕（在 Demo1 以專案設定模擬重現）。
- 每次執行另外帶 `--settings={"permissions":{"defaultMode":"acceptEdits","allow":["Edit(//<worktree>/**)","Bash(git add:*)","Bash(git commit:*)"]}}`（`account.rs::run_settings`）：bypass 可用時不變；被關掉時退回 `acceptEdits`（工作資料夾就是 worktree）。`Edit(//…)` 涵蓋 Write／Edit／MultiEdit／NotebookEdit，即使組織強制其他模式也只限 worktree。路徑含規則或萬用字元時不加 `Edit` 規則。
- 實測（Demo1，bypass 被關）：worktree 內寫入、`git add`／`git commit`、`mkdir`／`cp` 允許；worktree 外寫入、`python3` 寫到外面拒絕。
- Bash 沒有再放寬：帳號的 Linux 沒有 bubblewrap，沙盒不可用，權限規則也無法把指令限制在資料夾內，所以組織關掉 bypass 時 `npm test` 之類仍被拒絕（協作對象會收到拒絕、繼續做，不會卡住）。組織的管理設定若直接拒絕 `Edit`，那條規則仍然優先。

## 這台 Mac 開啟的檔案（2026-11-23）

一則使用者回報：同時跑 14～16 個派工啟動的 Codex 時，整台 Mac 能同時開啟的檔案（`kern.maxfiles`，那台是 122,880）用完，所有程式都打不開檔案，Mac 卡死後重開；診斷包看不出是誰。產品擁有者決定（2026-11-23）做「提早警告」。實作在 `crates/cm-daemon/src/open_files/`，讀數在 `crates/cm-platform/src/open_files.rs`。

- **讀數**：daemon 每分鐘以 `sysctl` 讀一次整台 Mac 已開的檔案（`kern.num_files`）與上限（`kern.maxfiles`），不開檔、不要求權限。需要時再找開最多檔案的前 5 個程式：`proc_listpids(PROC_UID_ONLY)` 只列這位使用者的程序，`proc_pidinfo(PROC_PIDLISTFDS)` 數各自開著的檔案代號；讀不到的（別的使用者、系統保護的程序）略過。只記核心保留的程式名稱（最多 32 位元組）、pid 與數量，不記路徑。同一個開啟的檔案被幾個程序共用時各算一次，所以前幾名加起來可能比 `kern.num_files` 多；root 與其他使用者的程序看不到。
- **判斷**（`level.rs`，數字都是具名常數）：

  | 使用率 | 做什麼 |
  |---|---|
  | ≥ 70 %（`WARN_PERCENT`） | 記錄寫一行警告：使用率、數字與前 5 名（`programs=codex[812]=2400, node[90]=1300, …`）。同一段高峰之後每 10 分鐘最多一次，或比上次記的高 5 個百分點才再記 |
  | ≥ 85 %（`HOLD_PERCENT`） | 暫停在這台 Mac 上啟動新的 agent，記一行；這段高峰第一次暫停時 App 跳系統通知 |
  | < 80 %（`RELEASE_PERCENT`） | 解除暫停，等著的任務由排程器自動開始；在 80～85 % 之間來回不會一下暫停一下解除 |
  | < 65 %（`CALM_PERCENT`） | 高峰結束，記一行「恢復正常」；之後再升過 70 % 算新的高峰，85 % 時會再通知一次 |

- **暫停什麼**：只擋「在這台 Mac 上啟動新的 agent 程序」。排程器不把任務交給這台電腦上的 agent（新任務、送回修改、回答後接著做都一樣）；`resume`、`reply`、App 的繼續與追問遇到 agent 的任務時排進佇列，不直接啟動（帶圖片的追問回 `invalid_request`，請稍後再試）。已在跑的不動。帳號 Linux 裡的工作不受影響（VM 有自己的檔案上限，見 `docs/vm.md`〈共用資料夾〉）：能交給帳號的任務照樣交給帳號。
- **說明為什麼在等**：只有 agent 能接、而 agent 被暫停的任務，`waiting.reason` 是 `open_files_limit`（同時有協作對象在休息時，先說這個）。App 的任務詳情寫「這台 Mac 開啟的檔案快到系統上限了，暫時不在這台電腦啟動 agent，降下來後會自動開始…」，任務列標「等 Mac 開啟的檔案數降下來」，協作頁「任務」上方一行「這台 Mac 開啟的檔案快到系統上限了：N 個任務暫時不在這台電腦開始，降下來後會自動繼續」，沒有任務在等時消失。這不算「需要你處理」。主帳號的 Claude 在 `list_tasks` 看到 `this Mac is close to its limit of open files, so agents on it start nothing new; it starts by itself once fewer than 80% are in use`。
- **通知**：daemon 送一次 `notice`（`open_files_low`，參數 `percent`、`open`、`limit`、`resumeBelow`、`programs`），App 的殼把它變成 macOS 的系統通知（`docs/desktop.md`〈系統通知〉）。App 沒開時只有記錄與看板；daemon 重新啟動後，第一段高峰會再通知。
- **診斷包**：「回報問題」多一個 `system-files.json`（`docs/feedback.md`）：最近 3 小時每分鐘的讀數、daemon 啟動以來最滿的一次與當時的前 5 名、收集當下的讀數與前 5 名。記錄裡 70 % 以上的那幾行也在診斷包的背景服務記錄裡，Mac 重開後仍查得到。
- **Windows**：沒有整台電腦共用的檔案上限，這個功能不啟用：不讀、不暫停、診斷包沒有這個檔案。
- 讀數失敗時（不應該發生）記一次警告，暫停狀態維持原樣，等下一次讀到再判斷。
- **驗證**：`open_files/level.rs`（兩級門檻、遲滯、記錄的頻率、每段高峰只通知一次）、`history.rs`（保留的讀數與高峰）、`source.rs`、`mod.rs`（通知的參數）、`team/scheduler/hold_tests.rs`（暫停時帳號照接、只有 agent 能接的任務等、接著做的任務留給原本的 agent、比休息優先、解除後開始）、`cm-platform` 的 `open_files`（在這台 Mac 實際讀）、`tests/work_orders_open_files.rs`（fake：升降、通知次數、追問排隊、解除後自動開始、診斷包內容）。

## 自動驗收與喚醒（2026-11-18）

使用者決定（依一位客戶數個月的工單實務：主帳號成了瓶頸）：例行的檢查交給 daemon，主帳號只在需要它時被叫醒。實作在 `crates/cm-daemon/src/team/checks/`（檢查）與 `team/acceptance/plan.rs`（喚醒）。

- **驗收指令**（每個主帳號、每個專案一份；專案＝任務的儲存庫資料夾）：`team.setProject {instance, folder, checkCommand?, checkTimeoutMinutes?}`、`team.projects {instance}`。
  - 協作對象回報後，在任務的 worktree 以 `sh -lc <指令>` 執行：協作帳號在它自己的 Linux，這台電腦上的 agent 在這台電腦（Windows 用 Command Prompt：指令經 `/d /s /c "…"` 原樣交給它，不經一般的引數加引號，所以 `"`、`&`、`|`、`%VAR%` 都照寫的意思執行）。時間上限預設 10 分鐘（1–120）。結束碼 0 算通過。
  - 只有使用者能設定（App、`cm`）；`team` 工具不能：這台電腦上的 agent 的檢查在這台電腦執行。
  - 執行中任務仍是「進行中」，目前步驟是 `Check: <指令>`；暫停、取消或 daemon 停止時檢查跟著停。
  - 結果記在任務歷程的 `check` 項目（指令、`passed`／`failed`／`timed_out`／`did_not_run`、結束碼、輸出的最後 8 KiB（去掉終端機控制碼）、連續相同失敗次數、接下來的處理、時間），即時過程也留一行 `notice`。
- **沒通過**：daemon 以排程器的送回（`send_back`，說話者 `check`）把任務送回同一個協作對象、同一段對話，回饋是指令、結束方式與輸出的最後 4,000 字元，訊息以 `[The automatic check failed - round N]` 開頭（不是主帳號審查的 `[Changes requested by the main account …]`），附上目前的 commit，輸出整段放在程式碼區塊、不逐行引用；不叫醒主帳號，也不留通知。
  - 同樣的失敗（結果、結束碼與最後 30 行去掉數字後相同）連續達「自動送回次數」（`checkRounds`，預設 3，1–10）次，或不同的失敗累計達兩倍，就不再送回：任務待驗收，主帳號立刻被叫醒，通知寫出失敗次數與輸出（needs you）。
  - 主帳號或使用者審查過（驗收、送回）、檢查通過或改派後重新計算。
  - 送不回去（例如 worktree 已清除）時同樣叫醒主帳號。
- **通過、沒有設定指令或指令沒能執行**：任務待驗收；通知以「Its check `<指令>` passed.」（或沒能執行的原因）開頭，後面是報告。
- **喚醒政策**（每個主帳號，和工廠開關放在一起）：`team.reviewPolicy {instance}`、`team.setReviewPolicy {instance, checkRounds?, digestMinutes?, digestTasks?}`。
  - 例行的待驗收（檢查通過或沒有指令）合併成一則：最舊的一則等到 `digestMinutes`（預設 30，0–1440，0 為不等），或同一段對話等著的任務達 `digestTasks`（預設 5，1–100）個時才背景驗收。
  - 立刻叫醒（照〈背景驗收〉的合併，20 秒／2 分鐘）：協作對象傳話（`message_main_account`）、任務失敗（排程器重試後仍無法開始也是）、檢查一再失敗、標成高風險的任務（`team.setRisk {job, risk}`、`team.create`／`team.update` 的 `risk`，或主帳號 `create_tasks`／`update_task` 工具的 `risk: high`）。有一件要立刻叫醒時，等著的例行項目一起帶上。
  - 暫停、取消的通知不會單獨叫醒，下一次一起帶上。
  - 對話開在 App 分頁時照〈通知〉送，不受這個政策影響。
- **協定**：`TeamProject`、`TeamReviewPolicy`、`TeamRisk`（`normal`／`high`，`TeamJob.risk`、`TeamNewTask.risk`）、`TeamCheck`（歷程 `check` 項目）、`TeamSpeaker::Check`；`crates/cm-proto/src/team_checks.rs`。背景驗收停下的原因解除時送一則 `team.acceptance`（`state: cleared`），用戶端不必再問。資料在 `team_settings`（`check_rounds`、`digest_minutes`、`digest_tasks`）、`team_projects`、`team_job_risks`（`0043_team_checks.sql`）。

## agent CLI 目錄（2026-11-16）

使用者決定：主流的 agent CLI 都要能在這台電腦偵測到、一鍵加入、接受派工（第一階段）。每個 CLI 用它自己的無人值守模式執行：任務進去、最終結果出來，輸出的最新一行當作目前步驟，和自訂程式相同。完整的轉接（即時步驟、變更檔案、模型與強度、接續對話）是第二階段，只做最常用的幾個。Codex、Claude Code、Gemini CLI、Antigravity CLI 維持原本的轉接，不變。

### 怎麼運作

- **目錄是資料**：`crates/cm-daemon/src/team/agents/catalog/entries.rs` 每個 CLI 一筆：id、名稱、`PATH` 上的程式名稱、讀版本的引數、可選的辨識字樣、一次無人值守執行的固定引數、任務怎麼給（stdin 或最後一個引數）、執行時另外設定的環境變數。
- **協定**：`HostAgentKind` 多一種 `cli`；`HostAgent`、`DetectedHostAgent` 帶 `cli: {id, name}`，`NewHostAgent` 帶 `cli`（目錄 id）。`team.agentCatalog` 列出整個目錄，給手動登記的類型選單。主帳號的 `helpers` 工具裡，它的 `kind` 是目錄 id（例如 `goose`）。資料庫 `host_agents` 多一欄 `cli`（`0030_catalog_agents.sql`，只有 `kind = 'cli'` 有值）。daemon 不認得的 id（例如之後從目錄拿掉的）那一筆不載入，和不認得的 kind 相同。
- **偵測**：先找四個轉接，再依目錄順序找每個 CLI 的程式名稱（Windows 依 `PATHEXT` 試 `.exe`、`.cmd` 等，所以 npm 的 `.cmd` 啟動器找得到，只有 `.ps1` 的找不到）。各程式的 `--version` 同時進行。名稱和其他工具重複的（`dsh`、`goose`、`hermes`、`pi`）要在 `--version` 或 `--help` 的輸出裡看到辨識字樣才列出。
- **執行**：程式＋目錄的固定引數，從不經過 shell；VM 給的任務文字不會變成旗標。說明與任務的寫法和自訂程式相同（`<說明>\n\n## Task\n\n<任務>`），沒有對話可接續，所以追問或繼續時重跑，附上一次的報告。環境是使用者的登入環境，加上目錄指定的變數，`PWD` 改成 worktree（登入 shell 的 `PWD` 是家目錄，OpenCode 會相信它而跑到家目錄去）。
  - 任務走 stdin 時，寫完就關閉 stdin。
  - 任務是引數的 CLI（Cursor CLI、Kimi Code）：Mac 上整段文字是最後一個引數。Windows 上不行（npm 的 `.cmd` 經 Command Prompt，一行不能有換行、最多 8,191 字元；`.exe` 也最多 32,767 字元），改把文字寫進主帳號資料夾裡的暫存檔（`instances/<主帳號>/team/<任務>-task-*.md`，執行結束就刪除），引數只說「指示與任務在這個檔案，先讀完再照做」。**Windows 上未實測。**
- **報告與失敗**：只讀 stdout；有安靜模式的 CLI 都開著，報告就是最後的回答。非 0 結束是失敗；stdout 沒有內容時，說明改看 stderr 的前 4 KiB（目錄 CLI 與自訂程式都適用）。認得的未登入字樣多了 `no model configured`、`no provider(s) configured`、`no authentication information found`、`[unauthenticated]`、`MISSING_CREDENTIAL`、`no api key`。目錄 CLI 沒有登入檢查（都沒有文件記載、便宜又可靠的指令），也不提供模型、強度與接手指令。

### 目錄

| CLI | 程式 | 無人值守執行（cwd＝worktree） | 不詢問的方式 | 依據 | 驗證 |
|---|---|---|---|---|---|
| Amp | `amp` | `amp -x`，任務走 stdin | 2026-05 的 Neo 起預設就不詢問；使用者自己設了 `amp.permissions` 時照它的規則 | ampcode.com/docs/cli/execute-mode、/news/neo | 文件 |
| Cline | `cline` | `cline -y`，stdin | `-y`（略過所有核准、跑完這一輪就結束） | npm `cline` 3.0.74 README、`apps/cli/src/main.ts` | 文件、原始碼 |
| CodeBuddy Code | `codebuddy` | `codebuddy -p -y`，stdin | `-y`（＝`--dangerously-skip-permissions`） | 騰訊 CodeBuddy Code 文件（2.184.0） | 文件 |
| Crush | `crush` | `crush run -q`，stdin | `run` 自己核准所有權限請求 | `internal/cmd/run.go`、`internal/app/app.go`（0.101.0；更舊的版本子代理會卡在權限詢問） | 原始碼 |
| Cursor CLI | `cursor-agent` | `cursor-agent -p --force --trust --approve-mcps <文字>` | `--force`、`--trust`、`--approve-mcps` | cursor.com/docs/cli/reference/parameters | 文件；stdin 讀任務沒有文件，所以用引數。Windows 只有 `agent.cmd`／`.ps1`，偵測不到，可手動登記（未驗證） |
| DeepSeek Harness | `dsh` | `dsh headless --permission-mode danger-full-access --approval-policy never -`，stdin；環境 `DSH_PERMISSION_MODE=danger-full-access` | 同左（沒設環境變數時沙盒與核准的預設對不上任何預設組合，權限服務不啟動） | 本機 0.2.2-rc.1 的 `--help`、`--dump-config` | 實跑 |
| Factory Droid | `droid` | `droid exec --skip-permissions-unsafe`，stdin | `--skip-permissions-unsafe` | docs.factory.com/cli/droid-exec（1.12.0） | 文件 |
| GitHub Copilot CLI | `copilot` | `copilot --allow-all --no-ask-user -s`，stdin | `--allow-all`、`--no-ask-user` | docs.github.com 的 Copilot CLI command reference（1.0.112） | 文件 |
| Goose | `goose` | `goose run --no-session --quiet --instructions -`，stdin；環境 `GOOSE_MODE=auto` | `GOOSE_MODE=auto`（使用者設成 approve 時，headless 會直接失敗） | 本機 1.52.0 的 `run --help`；`crates/goose-cli/src/session/mod.rs` | 實跑 |
| Hermes Agent | `hermes` | `hermes chat --query-file - --oneshot --yolo --quiet --source tool`，stdin | `--yolo` | 本機 v0.22.2 的 `chat --help` | 實跑成功 |
| Kilo Code | `kilo`、`kilocode` | `kilo run --auto`，stdin | `--auto` | `@kilocode/cli` 7.8.27 的 `run.ts`（OpenCode 1.x 的分支） | 原始碼 |
| Kimi Code | `kimi` | `kimi -p <文字>` | `-p` 本身不詢問（不能再加 `--yolo`） | MoonshotAI/kimi-code 2.6.2 `cli/options.ts`；舊的 Python 版 kimi-cli 已封存，旗標不同 | 原始碼；不讀 stdin |
| Kiro CLI | `kiro-cli` | `kiro-cli chat --no-interactive --trust-all-tools`，stdin | `--trust-all-tools` | kiro.dev/docs/cli/headless（3.4.0；headless 需要 `KIRO_API_KEY`） | 文件 |
| Mistral Vibe | `vibe` | `vibe --auto-approve -p`，stdin | `--auto-approve` | `mistral-vibe` 3.1.2 | 文件、原始碼 |
| OpenCode | `opencode` | `opencode run --auto`，stdin | `--auto` | 本機 1.18.30 的 `run --help`；`run.ts`（1.18、2.3） | 實跑 |
| Pi | `pi` | `pi --print`，stdin | 不需要：Pi 沒有工具核准 | 本機 1.5.0 的 `--help`；pi 的 `main.ts`、`security.md` | 實跑 |
| Qoder CLI | `qodercli` | `qodercli -p --yolo`，stdin | `--yolo` | docs.qoder.com/cli（1.1.90） | 文件；新名稱 `qoder` 可能和 Qoder IDE 的啟動指令同名，所以只找 `qodercli` |
| Qwen Code | `qwen` | `qwen --yolo`，stdin | `--yolo`（不會開沙盒） | Qwen Code headless 文件、`packages/cli/src/config/config.ts`（0.27.4） | 文件、原始碼 |

沒有收進目錄的：

| CLI | 原因 |
|---|---|
| Aider | 不會執行 shell 指令（`--yes-always` 遇到指令一律回答 no），不是自主 agent；沒有 API key 時會開瀏覽器等 OpenRouter 登入 5 分鐘；只能用引數或檔案給任務；2026 年幾乎停止更新。需要時可用自訂指令登記 |
| Augment Auggie | 沒有一次核准全部工具的旗標，`--permission` 的寫法沒有文件；非互動模式可能被合約關閉 |
| OpenHands CLI | README 寫明不再維護 |
| Continue CLI（`cn`） | 儲存庫已唯讀、不再維護 |
| iFlow CLI | 服務已在 2026-04-17 停止 |
| Rovo Dev（`acli rovodev run`） | stdin、結束時機、沒加 `--yolo` 時的行為都沒有文件 |
| JetBrains Junie | 還在 EAP；headless 下的工具核准沒有文件（`--brave` 只限互動模式） |
| Letta Code | 和 Letta 伺服器的 `letta` 指令同名，沒有能驗證的辨識字樣；沒加 `--yolo` 時的行為沒有文件 |
| Devin CLI | 能驗證的資料不夠（任務檔與信任資料夾的組合） |

### 新增一個 CLI

1. 在 `entries.rs` 依名稱排序的位置加一筆；id 定下後不能改或重用（它存在資料庫裡）。
2. 從官方文件、原始碼或 `--help` 確認：非互動的寫法、任務能不能走 stdin（不行就用 `Task::Argument`）、不詢問的旗標或環境變數，在註解寫一行原因。
3. 程式名稱和其他工具重複時加 `marker`。
4. 在 `catalog/tests.rs` 的 `EXPECTED` 補上它的固定引數；`cargo test` 會檢查排序、id、程式名稱、Windows 的啟動器與引數的引號。
5. 前端 mock 的 `apps/desktop/src/ipc/mock/teamCatalog.ts` 同步一筆；本節的表格補上依據與驗證方式。
6. 安裝了的話，用 `team/agents/tests_real.rs` 實跑一次（見檔案開頭的指令）。

### 實測（這台 Mac，2026-11-16）

`tests_real.rs` 以登入 shell 的 `PATH` 偵測，再對每個 CLI 在 `/private/tmp` 的暫存 git 資料夾送一個任務（「執行 `echo OK > ok.txt`，再只回 DONE」），啟動方式和派工相同。

| CLI | 結果 |
|---|---|
| Hermes Agent v0.22.2 | 成功：沒有詢問就執行指令，`ok.txt` 建好，報告是 `DONE`，6 秒 |
| DeepSeek Harness 0.2.2-rc.1 | 指令正確，停在沒有 DeepSeek API key（`MISSING_CREDENTIAL`）；說明會顯示「沒有登入」 |
| Goose 1.52.0 | 指令正確，停在沒有設定 provider（`No provider configured`） |
| Pi 1.5.0 | 任務從 stdin 送到模型；這台電腦設定的模型拒絕 Pi 的 thinking 參數（400），在終端機直接執行也一樣 |
| OpenCode 1.18.30 | 使用者自己的資料庫和這個版本不相容（`opencode session list` 也失敗）；改用暫存的資料夾後任務送出、在 worktree 執行，但設定的 provider 每一步都回空的回應（0 token），OpenCode 一直重試直到被停掉 |

Gemini CLI 沒有安裝，偵測照原本的轉接。

## 角色團隊：排程、換人與交接包（實作備註，2026-11-27）

設計見 `docs/role-teams.md`〈排程與換人〉〈交接包〉〈MCP 工具〉；這裡是實作的對應與決定細節。程式在 `team/scheduler/roles.rs`（排程）、`team/roles/`（交接包、即時動態、成員與監工的工具、換人、成員狀態）。

- **兩種佇列**：任務依 `QueueKey` 分在「主帳號自己的」（舊任務、團隊以前的任務）或「團隊的」（交給角色的任務）。編號、`T-0012` 的解析、排隊順序、未結束 2,000 個的上限、每分鐘開工數都在自己的佇列裡算；團隊任務的 `leader` 只是派出它的監工帳號（顯示、報告存放處、agent worktree 的 git），不算進那個帳號的派工上限（`room.rs::is_led_by`）；agent 的 git 改在需要時挑團隊裡能修改資料夾的帳號（`roles/git_account.rs`）。帳號的「全部工作」（`task_limit`）照舊把它做的每個任務（任何團隊、舊任務）與子對話加總。
- **候選人與容量**：角色成員依序，去掉被暫停的、登入失效的、額度用完的、對它是新工作而快用完的（5 小時 ≥ 90%、每週 ≥ 95%）、休息中的、Linux 記憶體或 MCP 連線不夠的、程式不在的 agent；這個指派進行中的 < 它的並行，帳號另受 `task_limit`、agent 另受 `HostAgent.concurrency`。每分鐘開工數是全部指派並行的加總（10–1,000）。
- **挑人**：新任務依「這個指派手上最少 → 額度最多（十個百分點一級）→ 成員順序」；成員做過的任務一律留給它（等它有空），除非它離開了這個任務。**換人**依成員順序從原成員的下一位開始、繞回開頭（原成員已移出角色時從頭）。
- **離開任務的原因**（`scheduler/roles.rs::leaving`）：被移出角色、被暫停、登入失效、7 天額度（照舊 `moves_away`）、5 小時額度且規則要換（角色設定優先，否則團隊）、agent 不能跑，或任務被移開（`avoid`：`team.reassign`、連續失敗、agent 的額度）。離開的成員排在最後：別人現在都接不了時回到它（由人移開的，角色裡沒有別人符合資格才回到它）；它也不能接時照實寫等誰、到幾點。暫停成員不記 `avoid`。
- **執行中的任務**：成員被暫停、移出角色、登入失效或 agent 不能跑時，排程每一輪請它在這一步結束時暫停（`handing_over`），結束後排回佇列由下一位接手，不留在暫停；即時動態記 `memberNeedsYou`（登入失效、不能跑）。
- **執行結束時換人**（`roles/switch.rs`）：網路與 Linux 的失敗照舊在原成員重試，原成員連續 `failures_before_switch` 次（從上一次換人算起，`member_tries`）就交給下一位，原因 `failures`；`failures_switch` 關閉時照舊重試 3 次後失敗。每個失敗過的成員記在任務上（記憶體），角色裡每個人都失敗過才 `failed`；有報告後清掉。帳號的登入失效直接交出（`sign_in_ended`）。agent 的額度：它說的恢復時間在 5 小時內就等（角色規則要換時換，`five_hour_limit`），更久或沒說就換（`weekly_limit`）。
- **接手的訊息**：帳號換帳號照舊 `handover::resumed`（同一段對話）；其他組合照舊 `handover::brief`，後面附上交接包全文（從未完成的項目開始，`roles/render.rs`）。接續對話的成員在 `--append-system-prompt` 的角色段落拿到「你接手自 X，原因」與交接包。每次換人 `place.handovers` 加一、歷程記 `reassigned`、即時動態記 `handedOver`。
- **成員的說明**：照舊的協作說明（或專案的 `cm-worker-instructions.md`）之後加上角色名稱與職責（預設角色用 `en/teamsPresets.json` 的英文，測試比對）、團隊記憶（16 KiB 截斷）、接手時的段落（`roles/duty.rs`）。
- **繼續、追問、再試一次**：團隊任務改檢查成員是否還在角色、沒被暫停、沒登入失效、沒到額度、有空位；不行時（一般文字訊息）排回佇列，由排程交給它或下一位。手動換人見 `docs/security.md`〈2026-11-27 角色團隊〉。
- **驗收指令與重試輪數**：團隊任務用團隊的設定（`teams.projects`、`teams.reviewPolicy`，part A 的方法與遷移）；目標主對話的通知與喚醒由 part C 送（背景驗收略過目標的 session）。
- **保留與刪除**：團隊任務每個團隊保留最近 50 個已結束的（`prune_team_tasks`），帳號自己的舊任務照舊每個帳號 50 個，兩者互不影響。刪除帳號時團隊任務改交給下一位（`member_removed`）。團隊被刪掉後還在看板上的任務（刪除途中剛建的）在下一輪排程忘掉。
- **審查後的修正（2026-11-27，協調者代擁有者決定）**：離開的成員排最後、暫停不記 `avoid`、`team.reassign {to}` 可交回原成員並帶 `reason`（`docs/role-teams.md`〈手動換人〉）；緊急任務只讓「能接它的成員」的任務暫停並先確認暫停後接得了；繼續與追問在設定狀態的同一把鎖裡檢查空位；agent 的 git 帳號在需要時挑；「再試一次」、重新登入、結束休息清掉失敗紀錄；一輪排程先數一次（`scheduler/tally.rs`）、`teams.workers` 每秒最多讀一次；成員的 `task` 連線綁在開啟它的執行；機密檢查補上 camelCase、命令列、`Authorization`、JWT 等寫法；交接包放進說明時加隨機界線；刪除帳號時執行中的任務標成 `pausing`；監工派工頻率每個團隊各自算；刪除角色的檢查與刪除同一步；沒改名的舊團隊在成員說明裡叫「Work’s team」。
- **整合時補上（2026-11-27，擁有者委派的決定）**：
  - 失敗過的成員與 `avoid` 的原因跟任務一起存（`team_jobs.failed_members`、`avoid_cause`，`0058_team_moves.sql`），daemon 重新啟動後照樣跳過失敗過的成員，接手時歷程的 `reassigned` 與交接說明的原因也還在。
  - 監工主對話執行期間算進那個帳號的 `task_limit`（和 Claude 自己開的子對話同一個計數，`lead/start.rs`），監工與任務共用上限。
  - 角色的成員都被暫停時，任務等著、不會失敗：`waiting` 是 `worker_resting`、`rest: held`、`worker` 是被暫停的成員，畫面寫「恢復它或加入成員」。
  - 團隊任務的報告、即時過程（`.events.jsonl`）與目錄 CLI 的任務文字存在 `<資料>/teams/<團隊>/tasks/`（`report::task_folder`），刪除派出它的帳號也還在；舊位置（`instances/<主帳號>/team/`）的檔案在 daemon 啟動時搬過去。舊任務照舊存在主帳號的資料夾。
  - 舊的派工方式不再接新工作：`team.create`、帳號自己的 `team` 工具的 `create_tasks`／`delegate`、把帳號的協作打開的 `team.set` 一律回絕（`reason: handed_out_in_team`），不論有沒有從它的協作變來的團隊、那個團隊刪掉後也一樣；舊任務照舊做完，它們的工具在還有未結束的舊任務時保留。只有 fake 建置的測試能以 `testing::allow_old_collaboration` 打開舊方式，測試共用的執行流程。

