# 協作自動調度（dispatch v4）

狀態：第 1 階段已實作（2026-11-28，分支 `feat/dispatch-v4`）；第 2 階段合約完成（2026-11-28，分支 `feat/dispatch-v4-p2`：協定、資料、唯讀方法、跨部分的空殼，見〈分工（第 2 階段）〉），A2／B2／C2 實作中；第 3 階段合約完成（2026-11-28，分支 `feat/dispatch-v4-p3`，見〈分工（第 3 階段）〉），A3／B3／C3 在第 2 階段合併後開始。實作與本文不同之處記在〈第 1 階段實作備註〉。角色團隊本身見 `docs/role-teams.md`，本文只寫調度。

## 擁有者決定（2026-11-28）

- 目標：「只需要在主 Agent 裡面溝通，其他完全自動化」，以跨 Linux 與 Mac 的剪輯軟體這種大專案為準。演算法給 Codex、簡單工作給 Gemini 或 Antigravity、設計與介面給 Claude。
- 監工的名字不改。
- 預設（團隊檔案 ›「調度」裡都能改）：成本偏好「平衡」；允許借調；中高風險或大型任務做跨引擎交叉審查；監工可以自己做預估 ≤ 10 分鐘、低風險的事。
- 遞補順序：①負責這類工作、有成員的角色 → ②相近的角色 → ③（允許時）向其他角色借調有空位的成員 → ④監工自己做（小、低風險）→ ⑤給擁有者一張建議卡，按一下就套用。絕不派給沒有成員的角色；角色變成沒人時，排著的任務 10 分鐘後重新遞補，擁有者暫停的除外。
- 評分：先過硬條件，再看能力（擅長＋實際成績）、成本偏好與任務大小、額度與負載、平台、延續性、擁有者在角色裡的排序。每次安排都留一句介面能顯示的理由，例如「演算法 · Codex 擅長，額度剩 70%」。
- agent 不再一律當作額度充足：記錄最近碰到的上限與恢復時間。
- 安全：監工只能從擁有者允許的驗收指令裡挑；絕不自己寫要在這台電腦上執行的指令。
- 三個階段全做。每階段先在模擬環境跑完整測試，擁有者同意後用 Demo 帳號實測，再裝測試版。

## 名詞

| 詞 | 意思 |
|---|---|
| 工作種類（`WorkKind`） | 固定字彙，見下表；角色「負責」種類，成員「擅長」種類 |
| 能力檔案（`TeamWorkerProfile`） | 一個帳號或 agent 的擅長、成本、在哪裡跑、能為哪些平台建置 |
| 任務描述（`TeamWork`） | 任務自己說的種類、大小、平台、範圍、指定引擎、驗收、預估時間 |
| 安排（`TeamPlacement`） | 任務去了哪、走到遞補第幾步、為什麼；介面的派工理由 |
| 建議卡（`TeamSuggestion`） | 遞補第 5 步：問擁有者，按一下套用 |
| 等擁有者的任務 | `placement.step: needs_owner` 的團隊任務：停在建議卡要補人的那個角色（可能沒有成員、甚至還沒建立），不會開始 |
| 能做（capable） | 任務的種類在成員這個指派的有效擅長裡；第 3 階段起，實際成績夠好也算 |

## 資料（第 1 階段）

型別在 `crates/cm-proto/src/teams_dispatch.rs`、`teams_profiles.rs`、`teams_suggestions.rs`；預設表在程式裡只有一份（`ProfileClass::strengths/cost`、`TeamRolePreset::default_kinds`、`WorkKind::related`、`TeamDispatchPolicy::default`），App 讀 `crates/cm-proto/tests/fixtures/dispatch_defaults.json`（`classes`、`presetKinds`、`related`、`policy`；`CM_WRITE_CHOICE_FIXTURES=1 cargo test -p cm-proto --test dispatch_defaults` 重寫）。

### 工作種類與預設角色

| `WorkKind` | 中文 | 預設角色（每個種類恰好一個） | 相近種類（第 2 步，依序） |
|---|---|---|---|
| `algorithm` | 演算法 | 程式設計 `coding` | performance, backend, systems |
| `performance` | 效能 | coding | algorithm, systems, backend |
| `backend` | 後端 | coding | systems, algorithm, data, frontend |
| `systems` | 系統（原生、框架、編解碼） | coding | backend, performance, devops |
| `frontend` | 前端 | coding | ui_design, backend |
| `ui_design` | 介面設計 | UI 設計 `ui_design` | frontend |
| `architecture` | 架構 | 架構設計 `architecture` | backend, systems, planning |
| `planning` | 規劃 | 產品規劃 `product` | research, architecture, docs |
| `testing` | 測試 | 測試 `testing` | acceptance, debugging, review |
| `acceptance` | 驗收 | 驗收 `acceptance` | testing, review |
| `review` | 審查 | 程式碼審查 `code_review` | testing, debugging, architecture |
| `debugging` | 除錯 | 調試 `debugging` | testing, backend, systems, frontend |
| `docs` | 文件 | 文件撰寫 `docs` | chores, research, planning |
| `devops` | 運維（建置、打包、簽章、發布） | 運維 `operations` | systems, backend |
| `research` | 調研 | 調研 `research` | long_context, planning, docs |
| `data` | 資料 | research | backend, research, bulk |
| `chores` | 雜務、小修改 | coding | bulk, frontend, backend, docs |
| `bulk` | 大量重複 | coding | chores, data |
| `long_context` | 讀長文件 | research | research, docs |

監工角色不負責任何種類。比原建議多了 `planning`、`acceptance`，讓產品規劃與驗收兩個預設角色也能被遞補到。

### 大小、平台、成本、引擎

- `TaskSize`：`small`（約 ≤ 30 分鐘）、`medium`（預設，約 30–120 分鐘）、`large`（> 2 小時；監工應該再拆）。只是提示，不強制。
- `TaskPlatform`：`any`（預設）、`linux`、`mac`、`windows`、`linux_and_mac`（寫一次、兩邊都要過，第 3 階段的驗收矩陣）。第 1 階段收下並存著，第 3 階段才影響安排。
- `WorkPlatform`（成員跑在哪、能建置哪）：`linux`、`mac`、`windows`。
- `CostTier`：`low`、`medium`、`high`；`CostPreference`：`saving`、`balanced`（預設）、`quality`。
- `WorkerEngine`：`claude`（帳號與 Claude Code agent）、`codex`、`gemini`、`antigravity`、`other`（自訂程式與目錄 CLI）。

### 能力檔案

預設由引擎加模型家族決定（`ProfileClass::of(engine, model)`）：

| `ProfileClass` | 怎麼判斷 | 預設擅長（依序） | 成本 |
|---|---|---|---|
| `claude_opus` | Claude 引擎，模型含 opus 或 fable，**或模型不明**（帳號用 Claude Code 自己的預設） | architecture, ui_design, frontend, review, debugging | high |
| `claude_sonnet` | 模型含 sonnet | backend, frontend, testing, docs | medium |
| `claude_haiku` | 模型含 haiku | chores | low |
| `codex` | Codex | algorithm, performance, backend, systems | medium |
| `gemini`、`antigravity` | Gemini CLI、Antigravity | chores, bulk, data, long_context | low |
| `general` | 自訂程式、目錄 CLI | （無） | medium |

- **以哪個模型算**：計分時用這個指派實際會用的模型（`roles::choice::resolve` 的順序：指派的 → 任務的（`RouteAsk.model`、`asked_model`）→ 角色預設 → 成員自己的）；`teams.profiles` 列的是成員自己的預設模型。帳號自己的預設模型不明時算 Opus（〈預設決定〉1）。從執行回報的模型學帳號預設家族不在第 1 階段。
- **擁有者覆寫**（`TeamProfileCustom`，存在 `team_worker_profiles`，每個帳號或 agent 一列，所有團隊共用）：`strengths` 整份取代擅長、`cost` 取代成本；沒給的那一項照預設。覆寫的擅長不隨指派的模型改變，成本也是。
- **在哪裡跑**：帳號 `runs_on: linux`；agent 是這台電腦（`mac`／`windows`）。`platforms`：帳號是 `linux`，`buildPlace: host` 時再加這台電腦的平台（`docs/host-builds.md`）；agent 是這台電腦。不給覆寫：這是事實。
- `teams.profiles` 列這台電腦所有帳號（先）與 agent（後），成員或非成員都列，建議卡要從非成員裡挑人。

### 角色負責的種類

- `TeamRole.kinds`（主要種類在前）＋`hasOwnKinds`。存在 `team_roles.kinds`（JSON 陣列，NULL＝預設角色的預設、自訂角色的「沒有」）。`teams.setRoleKinds {team, role, kinds?}`：給清單就整份取代（空清單＝什麼都不負責），不給就回到預設；監工回絕（`reason: lead_role`），重複回絕（`reason: repeated`）。`teams.addRole` 多一個選填 `kinds`。
- 另開方法而不放進 `teams.updateRole`：`updateRole` 是整份取代，舊 App 不送 `kinds` 會把它清掉。

### 團隊的調度設定（`TeamDispatchPolicy`，`Team.dispatch`）

| 欄位 | 預設 | 範圍 | 第幾階段起作用 |
|---|---|---|---|
| `cost` | `balanced` | saving／balanced／quality | 1（計分） |
| `allowBorrowing` | true | | 1（第 3 步） |
| `crossReview` | `risky_or_large` | off／risky_or_large／all | 2 |
| `leadDoesSmall` | true | | 1（第 4 步） |
| `leadMaxMinutes` | 10 | 1–60 | 1 |
| `maxRunning` | 無 | 1–1,024；`teams.setDispatchPolicy` 給 0 是取消 | 1（`team_full`） |

存在 `teams` 的六個欄位（`0060`）。`teams.setDispatchPolicy` 只改給了的欄位，回 `Team`，送 `teams.changed`。設計稿的階段表把「成本偏好」放在第 3 階段；計分從第 1 階段就需要它，所以合約放進第 1 階段（〈預設決定〉2）。

### 任務描述（`TeamWork`，`TeamNewTask.work`、`TeamJobPlace.work`）

| 欄位 | 限制（B 檢查，不合就整批回絕，同現在） |
|---|---|
| `kind` | 19 個之一 |
| `size`、`platform` | 沒給＝`medium`、`any` |
| `areas` | ≤ 16 個；每個 ≤ 200 bytes，相對儲存庫、`/` 分隔；去掉開頭 `./` 與結尾 `/`；拒絕絕對路徑、`..`、空段、控制字元、`*`、`?`；重複的合併。只拿來比對前綴，從不開檔 |
| `engine` | 硬條件：只有這個引擎的成員能接 |
| `checks` | ≤ 8 個 id（`[a-z0-9_-]{1,32}`），必須在任務專案的允許清單裡；第 1 階段的允許清單只有 `default`（專案有驗收指令時）。永遠不是指令 |
| `estimateMinutes` | 1–10,080 |

- 帶 `kind` 的任務可以不寫 `role`；兩個都沒有就回絕（「give the task a kind, or name its role」）。
- 等待中的任務可以用 `team.update` 的 `work`（整份取代）改描述；從沒開始過的任務改了 `kind` 或 `engine` 就重新遞補（A，`orders/queue.rs`），擁有者安排（`step: owner`）或釘選的不動。
- 存在 `team_job_dispatch.work`（JSON）；`team_jobs` 是整列 `INSERT OR REPLACE`，所以分開存（同交接包、風險）。daemon 啟動時 `recover()` 最後由 `Team::recall_dispatch` 放回看板（排程開始前，已接好），改了的人呼叫 `Team::keep_dispatch(id)`。
- **風險**：`TeamRisk` 多 `low`、`medium`。`normal` 是「沒說」（舊任務、舊工具）：交叉審查當 `low`，監工自己做則不算 `low`。`team_job_risks` 改成可存 `low`／`medium`／`high`（`team_high_risk_jobs` 只回 `high`，喚醒行為不變）；新的 `team_job_risk_levels`、`set_team_job_risk` 給 B 用。

### 安排與理由（`TeamPlacement`，`TeamJobPlace.placement`）

- `step`（`TeamFallbackStep`）：`named`（監工或擁有者指名的角色，或 `delegate` 指名的成員）、`role`、`related_role`、`borrowed`、`lead`（只出現在工具回答裡，不存）、`needs_owner`、`owner`（`teams.placeTask`）。
- `role`（`needs_owner` 時是任務停著等的角色）、`fromRole`（指名的角色沒人、或角色變空而改派時的原角色）、`kind`、`worker`、`factors`（≤ 4）、`isPinned`、`suggestion`、`at`。
- 遞補時寫 `step`／`role`／`kind`（借調時也寫 `worker`）；排程開始執行時補上 `worker` 與 `factors`（每次換成員都重寫）。存在 `team_job_dispatch.placement`。
- `factors`（`TeamPlacementFactor`，`type` 標籤）依這個順序取前 4 個：`onlyChoice`（只有它能接）、`engine`（任務指定）、`strength {kind}` 或第 3 階段的 `record {kind, firstPassPercent, tasks}`、`continuity {job}`、`headroom {percent, isEstimate}`、`cost {tier, preference}`（成本分數滿分時）、`platform {platform}`（第 3 階段）、`ownerOrder`（排第一而分數打平）、`lightLoad`（它沒在跑、別人在忙）。
- 介面組句：「{種類名} · {成員名} {理由，用「，」串}」（擁有者的例子），例如 `kind: algorithm`、`strength{algorithm}`＋`headroom{70}` →「演算法 · Codex 擅長，額度剩 70%」；沒有種類時用角色名。角色另由計畫卡的角色節點、看板的泳道表示。等成員時顯示「{種類名或角色名} · 等待安排」。

### 建議卡（`TeamSuggestion`）

- `id`（`s`＋5 碼）、`team`、`goal`（監工派的才有）、`kind`、`jobs`（≤ 100）、`action`、`state`（`open`／`applied`／`dismissed`／`obsolete`）、`createdAt`、`decidedAt`。存在 `team_suggestions`（每團隊 ≤ 200，先刪已決定的、再刪最舊的）。
- `action`（`type` 標籤）：
  - `addMember {role, worker}`：把成員加到角色最後，並行 1。
  - `addRole {preset, worker?}`：團隊沒有負責這個種類的預設角色時加回來（預設名稱、職責、頭像、種類），有人選就順便加入。
  - `addKind {role, kind}`：讓一個有成員的角色也負責這個種類。
  - `allowBorrowing`：打開借調。
  - `openLineup {role?}`：這台電腦沒有人能做：卡片只帶擁有者到陣容。
- 同一個團隊、同一個目標、相同 `action` 的卡只會有一張：之後的任務併進它的 `jobs`。7 天內被擁有者忽略過的也一樣併進去而且**維持忽略**——同樣的事不再問第二次；動作不同才會出新卡（`teams::dispatch::suggest(store, events, team, goal, kind, jobs, action)`，已寫好）。
- 卡片狀態的所有變動（做卡、套用、忽略、整理）都拿著 `teams::dispatch::SUGGESTING` 這把鎖，彼此不會交錯。
- `teams.actOnSuggestion {suggestion, apply}`：只有 `open` 的能決定，否則 `conflict`；不存在 `not_found`。`apply: false` 已實作（`dismissed`，送 `teams.suggestion`）。`apply: true` 是 B 的：拿著鎖**先做動作**（`teams.change` 等），成功才記 `applied`，失敗就回錯誤、卡片維持 `open`；放開鎖之後呼叫 A 的 `Team::reroute_team(team)`。
- **整理**：任務被安排、取消、刪除，或改要另一個動作時，從原來的卡片拿掉；開著的卡沒有任務了就記 `obsolete`。B 實作 `teams::dispatch::settle(store, events, team, jobs) -> Result<(), ApiError>`（拿鎖；`jobs` 是剛換了安排或已不在的任務，每個從「它現在的 `placement.suggestion` 以外」的所有開著的卡拿掉；合約已放空殼），A 每次重新遞補後呼叫。A 實作 `Team::reroute_team(self: &Arc<Self>, team: &str)`（`pub(crate)`，合約已放空殼），B 套用卡片後呼叫。

### agent 的額度估計（`TeamQuotaEstimate`，`TeamWorkerView.quota`）

- agent 碰到上限（`team/finish.rs` 設 `Rests::rest(..., Quota)` 的地方）就記一筆 `team_agent_limits`（`at`、`resetsAt`、`window`）；保留 7 天、每個 agent 最多 50 筆（store 自己修剪）。
- 估計（千分比，`leftPercent` 是它除以 10；A 在 `team/dispatch/` 算，填進 `TeamWorkerView.quota`，B 的 `roles` 工具讀這個欄位）：
  - 帳號有讀數：1000 − 10 × 還沒恢復的視窗裡最高的 `usedPercent`；`basis: reading`。
  - 帳號沒讀數、agent 7 天內沒碰過上限：800；`basis: unknown`。（以前 agent 一律是 1000。）
  - agent 7 天內碰過 k 次：max(300, 800 − 150 × (k − 1))；最近那次恢復後 60 分鐘內再封頂 600（恢復時間常不準）；`basis: recent_limits`。最近那次沒說恢復時間時，當 `at` 後 2 小時（同現在的休息）。
  - 正在休息、已達上限的照舊是硬條件，不靠這個數字。
- 舊的「額度最多，十個百分點一級」排序裡 agent 也改用這個估計（`used = (1000 − H) / 100`）。

## 遞補：任務去哪個角色（第 1 階段，A）

在建立任務時（`create_tasks`、`delegate`、`teams.createTasks`）、改了種類或引擎時、以及重新遞補時執行。入口是 `Team::route_tasks(team, asks) -> Vec<Result<Routed, String>>`（`team/dispatch/mod.rs`，合約先放了照舊行為的版本：必須指名有成員的角色）；`RouteAsk` 有 `role`、`worker`（`delegate` 指名的成員）、`work`、`risk`、`eligibility`、`model`、`is_from_lead`。找角色用 `roles::create::find_role`（不管有沒有成員；`role_for` 是它再加上「必須有成員」）。

**建立的順序**（B，`create_role_tasks`）：解析 → `route_tasks` → 在**遞補到的角色**裡檢查 `eligibility`（`in_role`）：遞補到的不是指名的角色時，`eligibility` 裡不在新角色的帳號與 agent 拿掉、`kinds` 留著，拿掉後什麼都不剩就當沒有 → 依賴 → 編號（只替真的建立的任務保留）→ 建立 → `keep_dispatch`。

**「合適的成員」**＝通過永久條件的成員：符合任務的 `eligibility`、`engine`（第 3 階段加 `platform`）。暫時狀態（休息、額度、暫停、登入失效、滿了）不算，任務照樣派過去等。

0. **指名**：任務寫了 `role`（id 或名稱，`find_role`）。監工角色、不存在的角色照舊回絕。角色有合適的成員 → `named`。沒有 → 記 `fromRole`，種類用任務的 `kind`，沒有就用這個角色的主要種類；兩者都沒有就直接到第 5 步。
1. **負責這個種類的角色**：非監工、`kinds` 含這個種類、有合適的成員。多個時依序比：種類在角色清單裡的位置（越前越好）→ 角色負責的種類數（越少越專）→ 團隊裡的角色順序（以下稱「角色平手規則」）。→ `role`。
2. **相近的角色**：依 `kind.related()` 的順序，每個相近種類照第 1 步找；第一個找到的就用。→ `related_role`。
3. **借調**（`allowBorrowing` 時）：在同一個團隊所有非監工角色的所有指派裡找「能做、而且現在有空」的成員（下面〈借調〉），依〈挑人〉的分數取最高，平手依角色順序、成員順序。→ `borrowed`，`placement.role` 是借出的角色，`placement.worker` 是那位成員。
4. **監工自己做**：只有監工派的任務（`is_from_lead`），而且 `leadDoesSmall`、`size: small`、`risk: low`（明說的）、`estimateMinutes` ≤ `leadMaxMinutes` 都成立。不建立任務、不保留編號，`create_tasks` 對它回 `do_it_yourself`。同一批裡有任務以 `#n` 依賴它時，整批回絕（「task #3 depends on #2, which you should do yourself: do #2 first, then hand out #3」）。這些條件是監工自己說的；它做的事沒有任務紀錄，照常在自己的對話裡（工作目錄就是目標的資料夾）並在那裡提交；第 2 階段起由整合分支的同步帶進去（〈預設決定〉12）。
5. **問擁有者**：建立任務，停在建議卡要補人的角色（`placement.role`；`addRole` 時是那個預設角色的 id，角色還不存在）、`step: needs_owner`、`placement.suggestion`，排程對它回 `waiting.reason: needs_owner`、不開始（A 在 `roles::consider` 一開頭就判斷）。這樣每個團隊任務都有角色，既有程式裡「有角色＝團隊任務」的判斷都不用改；「絕不派給沒有成員的角色」指的是不會在那裡開始。

`delegate` 指名成員：成員所在的角色就是指名的角色（第 0 步），不看能不能做；`engine` 與成員不合就回絕。

### 借調

成員 M 在角色 R（不是監工、不是第 1／2 步的角色）的指派，全部成立才算「現在有空」：
- 新任務的硬條件都過（同〈挑人〉的第一張表）；
- 能做這個種類（用 M 在 R 這個指派會用的模型算擅長；第 3 階段也算成績）；
- R 這個指派進行中 < 並行數，且帳號的 `task_limit`／agent 的並行數還有空；
- R 沒有「現在就能開始、M 也能接」的自己的任務在排隊（不搶 R 自己的工作）。

借來的任務在 R 的佇列裡：同優先順序時排在 R 自己的任務後面；只有 R 裡**能做**的成員能接（M 優先，因為分數最高）；緊急任務讓位時先讓借來的任務暫停。R 裡沒有能做的成員（M 離開、M 的擅長被改掉）滿 10 分鐘就重新遞補（同角色變空）。

### 建議卡怎麼選（A 給 `SuggestionAsk`，B 做卡）

1. 人選 W：這台電腦所有帳號與 agent（`teams::profiles::read(store)`）裡，擅長這個種類、符合任務 `engine` 的；依「是否已在**那個角色**（是的排後面，因為是要加人）」→ 成本分數（照團隊的成本偏好與任務大小）→ 名稱排序。沒有人擅長、或任務沒有種類時，W 是這台電腦第一個不在那個角色的帳號（帳號列表順序），再沒有就第一個這樣的 agent，都沒有就空。
2. 有角色負責這個種類（空的、或沒有合適的成員；多個時用角色平手規則）→ W 有：`addMember {該角色, W}`；W 空：`openLineup {該角色}`。任務沒有種類（自訂角色沒有種類、合約前的舊任務）時，「該角色」就是 `fromRole`。
3. 沒有角色負責：這個種類的預設角色不在團隊裡 → `addRole {preset, W}`。在（擁有者拿掉了這個種類）→ `addKind {角色, kind}`，角色是第一個有成員、負責某個相近種類的（依相近順序，再用角色平手規則），沒有就第一個有成員的非監工角色；團隊裡完全沒有成員 → `openLineup {那個預設角色}`。
4. 以上只能給 `openLineup`、而 `allowBorrowing` 關著、又有能做的成員可借 → `allowBorrowing`。
5. 給監工的 `ask` 只說缺什麼（「needs a member who can do algorithm」），不寫其他帳號或 agent 的名稱；名稱只出現在擁有者的卡片上。

### 等擁有者的任務與重新遞補（A）

- 團隊有變（`Teams::subscribe` 的版本變了：成員、種類、設定）、`teams.profiles` 事件、建議卡被套用時，A 立刻對這個團隊所有 `needs_owner` 的任務重跑遞補（不含第 4 步）；B 套用卡片後也直接呼叫 `Team::reroute_team(team)`。重跑後呼叫 B 的 `settle`。
- **重新遞補的三種情況**（A 在記憶體記每個 (團隊, 角色) 開始符合的時間；daemon 重啟就重新計時，〈預設決定〉6）：
  1. 角色沒有成員（被暫停的成員也算成員：那是擁有者暫停的）；
  2. 角色有成員，但沒有一個是任務的「合適的成員」（`engine`、`eligibility` 都排除了，今天會永遠停在 `no_eligible_worker`）；
  3. 借來的任務：借出的角色裡沒有能做的成員。
  任務 `waiting.reason: role_empty`、`until` ＝ 開始符合＋10 分鐘（`REROUTE_AFTER_MINUTES`）。時間到時，這些 `queued`／`changes_requested` 的任務重跑遞補（從第 1 步；種類用任務的，沒有就用原角色的主要種類，都沒有就第 5 步）。不動：`paused`（擁有者暫停）、`isPinned`、擁有者安排的（`step: owner`）、正在跑的、等回答的。合約前沒有 `placement` 的任務也照這個規則。有進度的任務帶著 worktree、分支與交接包換角色，原因 `rerouted`（`TeamHandoverCause`），即時動態記 `rerouted`。
- **釘選的成員離開角色**：釘選跟著拿掉（`isPinned: false`，即時動態一行 `unpinned {worker}`），之後照一般換人規則；不會永遠等一個不在角色裡的人。
- 擁有者在卡片上按「先不要」：任務繼續等（`needs_owner`），計畫卡寫著擁有者沒有採用；之後重新遞補得到同樣的動作時併進那張已忽略的卡，不再出卡；監工不另外收到通知（〈預設決定〉8）。

## 挑人：角色裡給誰（第 1 階段，A）

只用在**有種類**的任務；沒種類的任務（舊 App、舊工具、舊任務）沿用現在的順序（`scheduler/roles.rs::order`），只有 agent 的額度改用估計。

### 硬條件與既有規則

| 規則 | 第 1 階段之後 |
|---|---|
| `eligibility`、`failed_members`、被人移開的 `avoid`（有別人符合就不回到它）、離開的成員排最後 | 照舊（`roles.rs::consider`） |
| 暫停（held）、登入失效、已達上限、快用完（5 小時 ≥ 90%、每週 ≥ 95%，只限新工作）、啟動失敗休息、記憶體／MCP 連線、agent 的 git 帳號 | 照舊，在計分之前排除 |
| `engine` | 新：不是這個引擎的成員排除 |
| `isPinned` | 新：只有 `placement.worker` 能接；它不能接時等它（`waiting.worker` 是它），不換人；它離開角色時釘選拿掉（上面） |
| `needs_owner` | 新：不開始，`waiting.reason: needs_owner` |
| 借來的任務 | 新：只有能做的成員 |
| 並行：指派的並行數 **且** 帳號 `task_limit`／agent 並行數 | 照舊（`tally.rs::may_run_role`） |
| 團隊上限 `maxRunning` | 新：團隊 `starting`＋`working`＋`pausing` 的任務數達到上限就 `team_full` |
| 每分鐘開工數 | 照舊 |
| 緊急任務讓位 | 照舊，只是被讓位的先挑借來的任務，再挑最低優先順序 |

### 分數（整數千分比，沒有浮點數）

每個分項 0–1000，總分 ＝ Σ 權重 × 分項（權重合計 100，總分最多 100,000）。

| 分項 | 權重 | 算法 |
|---|---|---|
| 能力 C | 35 | 種類在有效擅長裡 1000，否則 450（第 3 階段再以成績修正，〈成績〉） |
| 成本 F | 20 | 下表，依團隊偏好、任務大小（沒給＝medium）、成員這個指派的成本 |
| 額度與負載 Q | 20 | (7 × H ＋ 3 × (1000 − L)) / 10；H 見〈agent 的額度估計〉；L ＝ max(這個指派進行中 × 1000 / 並行數, 帳號全部進行中 × 1000 / `task_limit`（有設時）, agent 全部進行中 × 1000 / 並行數) |
| 延續 K | 10 | 它做過任務 `dependsOn` 裡的任務 1000；同目標、範圍重疊的任務 700；同目標的任務 300；否則 0（看團隊最近 7 天看板上的任務，以最後執行的成員為準） |
| 排序 O | 10 | n 個成員時第 p 位（從 0）：n = 1 是 1000，否則 1000 × (n − 1 − p) / (n − 1) |
| 平台 P | 5 | 第 1 階段一律 1000；第 3 階段見〈平台〉 |

成本表 F（低／中／高成本）：

| 偏好 \ 大小 | small | medium | large |
|---|---|---|---|
| saving | 1000／500／100 | 800／1000／400 | 400／1000／600 |
| balanced | 1000／700／300 | 500／1000／700 | 200／700／1000 |
| quality | 600／900／1000 | 300／800／1000 | 100／600／1000 |

### 排序與平手

排序鍵（小的先）：
1. 離開的成員（`is_left`）最後；
2. 額度不夠這個大小的排後面：H < 需求（small 0、medium 100、large 250）；
3. 總分高的先；
4. 這個指派進行中少的先；
5. 角色裡的順序；
6. 成員鍵（`account:<uuid>`／`agent:<id>`）字串。

然後照舊：從前往後第一個現在能開始（並行有空）的就接。

**等能做的成員**：任務有種類、候選人裡有能做的、但第一個有空的不能做，而且任務不是 `small`：最多等 20 分鐘（從它能開始——依賴都完成、工廠開著——算起），`waiting.reason: workers_busy`、`worker` 是最高分的能做成員、`until` 是期限；過了就給有空的最高分成員。這個起算時間只在記憶體（〈預設決定〉3）。

### 換人（交接）

保留擁有者的「排在原成員後面的下一位」：排序鍵是（離開的成員最後 → **有能做的候選人時，不能做的排後面** → 從原成員之後繞回的距離 → 額度用量（十個百分點一級，agent 用估計）→ 這個指派進行中）。也就是只跳過不能做的，而且只在有能做的人時才跳。沒種類的任務不跳。

## 監工那一邊（第 1 階段，B）

### 工具

- `roles` 多：每個角色的 `kinds`（主要在前）；每個成員的 `profile {engine, class, strengths, cost, platforms}`（這個指派的模型算的）、`quota {leftPercent, basis}`；最上面多 `dispatch`（成本偏好、能不能借調、監工自己做的上限）。說明文字加上「Claude Manager 依種類與能力挑人，你不用為了 Codex 擅長演算法而指定它」。
- `create_tasks` 每個任務多：`kind`（列舉 19 個）、`size`、`platform`、`areas`、`engine`、`checks`、`estimate_minutes`；`risk` 改成 `low`／`medium`／`high`（仍收 `normal`）；`role` 改成選填（說明：「通常只給 kind；使用者指定角色時才寫 role」；JSON schema 不用 `anyOf`，缺兩者由程式回絕）。
- `create_tasks` 的回答：`jobs` 與輸入的 `tasks` 一一對應（計畫卡靠位置對應，`model/plan.ts`），每項：

  | `outcome` | 欄位 | 監工該做什麼 |
  |---|---|---|
  | `placed` | `job`、`number`、`title`、`role`、`state`、`reason`（英文一行，例如 `coding: role covers algorithm`） | 不用做什麼 |
  | `borrowed` | 同上，`reason` 說借了誰、從哪個角色 | 同上 |
  | `do_it_yourself` | 只有 `task`（第幾個）、`reason`；**沒有 `job`** | 現在就自己做，做完照常回報使用者 |
  | `needs_owner` | `job`、`number`、`suggestion`、`ask`（英文，卡片在問什麼） | 用一句話告訴使用者卡片在問什麼；不要重派、不要輪詢 |

  工廠暫停時照舊加 `note`。一批裡有任何一個任務的檢查失敗，照舊整批回絕。
- `delegate` 收同樣的描述欄位；回答多 `outcome: placed` 與 `reason`。
- `update_task` 在任務等待中時可以改描述欄位（工具包裝在 `tools_orders.rs`，傳 `UpdateTeamTask.work`；套用與重新遞補是 A 在 `orders/queue.rs`）。
- 擁有者安排（`step: owner`）或釘選的任務，監工的 `update_task`（`role`、`eligibility`、`work`）與 `reassign` 都回絕（`placed_by_owner`），只有擁有者能再動它。
- `list_tasks`／`get_task` 的任務快照多 `kind`、`placement`（`step`、`reason`）；等待原因的文字（`tools_view.rs`）涵蓋 `role_empty`、`needs_owner`、`team_full`（合約已給最小版）。
- 監工**不能**：套用建議卡、改能力檔案、改調度設定、改角色種類、釘選任務、移動擁有者安排的任務。這些只走 App 的方法。
- `REVIEWING` 那句「Never redo a member's task yourself」改成只限交出去的任務；`do_it_yourself` 的要自己做。

### 說明（`lead/prompt.rs` 與 `lead_schema.rs` 的 `RECIPE`）

- 每個任務都給 `kind`、`size`、`risk`，會動到程式碼的給 `areas`；大專案先切里程碑，任務切到一兩小時內能單獨驗收。
- 列出這個團隊的設定句：成本偏好、能不能借調、監工能自己做多大的事（`leadMaxMinutes`）。
- `do_it_yourself` 與 `needs_owner` 的意思與做法（上表）；「小於 N 分鐘、低風險、而且沒有人能接的，你自己做」。
- 角色清單改成「角色名（id）：負責的種類；成員」。

### 成員的說明（`team/prompt.rs`、`roles/duty.rs`）

多一段：任務的種類與大小；有 `areas` 時「只改這些資料夾，必須改到別處時在報告裡說明」。第 2 階段範圍鎖才真正擋人，這裡先讓成員知道。

## 第 2 階段：大專案（範圍、整合、交叉審查、升級、任務驗收）

合約：2026-11-28，分支 `feat/dispatch-v4-p2`（從 `feat/dispatch-v4` 的 `676bcf2f`）。型別在 `crates/cm-proto/src/{teams_integration,teams_review,teams_checks}.rs`，資料在 `0061_team_integration.sql`。A2／B2／C2 的分工見〈分工（第 2 階段）〉。和最早的草稿不同的地方記在〈預設決定〉12–17。

只用 Claude Code CLI 的公開介面：成員照舊以 `claude -p`（帳號）或各 agent 自己的 CLI 執行；新的 `review_verdict` 是成員既有的 `task` MCP 伺服器多一個工具，沒有 MCP 的 agent 用報告最後一行 `VERDICT:`；合併、驗收都是 daemon 自己執行 git 與擁有者寫的指令。不碰 Claude Code 的設定、憑證或內部檔案，也不寫使用者的 `~/.claude/settings.json`。

### 描述欄位（B2 驗證）

- `TeamWork.noConflictWith`：≤ 16 個任務 id，或同一批的 `#n`（建立時換成 id，同 `dependsOn`）。必須是同一個團隊、同一個儲存庫的任務，否則整批回絕（「noConflictWith names t1234, which is not a task of this repository」）。任一方列了對方，兩者之間就沒有範圍鎖。
- `TeamWork.milestone`：1–80 字元、單行、沒有控制字元，去頭尾空白後比對；計畫卡把一個目標的任務依它分組（兩層計畫的上層），沒寫的放最後「其他」。
- `create_tasks`、`delegate`、`teams.createTasks`、`team.update` 的 `work` 都照這些檢查。

### 範圍鎖（B2）

- **重疊**：同一個儲存庫（任務的 `folder`），有一對 area 相等、或一個是另一個以路徑段為界的前綴（`src/a` 蓋住 `src/a/b`，不蓋 `src/ab`）。比對不分大小寫（Mac 的檔案系統預設不分，寧可多鎖）。area 已在第 1 階段正規化。
- **持有**：開始過（有 worktree）而還沒結束的任務——`starting`、`working`、`pausing`、`paused`、`waiting_answer`、`review`、`changes_requested`，以及有 worktree 的 `queued`（換人、重排）；還有已驗收、`place.merge.state` 還沒 `merged` 的（`TeamMergeState::is_pending`）。`cancelled`、`failed`、沒有合併項目的 `done` 不持有；失敗的任務重試時，開始那一刻重新持有。
- **不鎖**：沒有 `areas` 的任務；整合任務（`integrates`）與審查任務（`reviews`），不持有也不等；任一方 `noConflictWith` 列了對方。不同目標、同一個儲存庫照樣互鎖（最後都要合到同一個工作分支）。
- **等待**：排程考慮一個要開始的任務（第一次開始，或沒有 worktree 的再開始）時，在依賴之後檢查；有持有者就 `waiting.reason: area_locked`、`jobs` 是持有者（最多 8 個，最早開始的在前）。同一輪排程裡先決定開始的任務也算持有者。
- **不會死結**：等待的任務什麼都不持有；持有者要嘛在跑（會自己結束）、要嘛在合併佇列；合併佇列與整合任務都不等範圍鎖，依賴只等「合進去」而合併不等任何等待中的任務，所以等待圖沒有環。
- **函式**：`team/areas.rs` 的 `area_wait(board: &Board, id: &str, starting: &HashSet<String>) -> Option<TeamWaiting>` 與 `overlaps(a: &[String], b: &[String]) -> bool`，B2 在 `scheduler/roles.rs::consider` 依賴檢查之後呼叫。

### 整合分支與合併佇列（A2）

#### git 在哪裡跑

- 每個（目標, 儲存庫）一條 `cm/goal/<goal>`（`cm_proto::integration_branch`）。任務分支是 `cm/<成員>/<任務>`；目標 id 以 `o` 開頭、任務 id 以 `t` 開頭，不會撞名。
- 用「目標的 git 帳號」的 Linux：`roles/git_account.rs::pick(goal_lead, team_accounts(team), …, repository)`——目標現在的監工 → 監工角色的帳號成員 → 其他角色的帳號成員，第一個還在、能修改這個資料夾的。每一步之前重挑。都沒有：`problem: no_git_account`，佇列等；團隊或資料夾改變（`Teams::subscribe`、`folder.changed`）時再試。
- **合併不用 worktree**：`git merge-tree --write-tree` 算出結果、`git commit-tree` 做出 commit、`git update-ref` 比對舊值後才移動分支（Linux 裡的 git 是 2.47；2.38 起有 `--write-tree`，太舊時 `problem: git_failed`）。不碰任何人的工作目錄，也不會留下合到一半的狀態。
- **檢查用的 worktree**：只有要跑合併後驗收或總驗收時才建 `<儲存庫>/.claude/worktrees/cm-goal-<goal>`（Linux 路徑同任務 worktree 的算法；名稱以 `cm-` 開頭，`relink_worktree` 接受），detached 在要檢查的 commit。它只屬於 Claude Manager：每次檢查前 `checkout --detach --force` 到那個 commit（檢查改過的追蹤檔還原；未追蹤的建置產物留著加速下一次）。建立走同一條 worktree 排隊（同一個儲存庫一次一個、全機最多 2 個）。成員與監工的說明都寫明不要在裡面工作。
- **清理**：`landGoal` 成功後，或目標封存而整合是 `passed`／`landed` 時，用 `team.clean` 的快速清理拿掉檢查 worktree（不刪分支）；之後又要檢查時重建。刪除團隊、目標都不刪分支與 worktree（同角色團隊的規則）。

#### 固定參數的 git 指令

每個指令都經 `Program::Shell { argv }`，不經 shell 字串；前面一律加 `-c core.hooksPath=/dev/null`（儲存庫的 hook 不在別的帳號的 Linux 執行）。`<…>` 只會是：由 `rev-parse` 讀回、驗過是 40／64 位十六進位的 commit；`naming`／`integration_branch` 產生的分支名；daemon 算出的路徑；daemon 組的 commit 訊息（獨立的引數）。一般指令 60 秒，建 worktree 與 `checkout` 10 分鐘（同 `WORKTREE_LIMIT`）。輸出照 `git.rs` 截到 64 KiB。

| 用途 | 指令（在哪裡） |
|---|---|
| 讀 commit | `git rev-parse --verify --quiet --end-of-options <ref>^{commit}`（儲存庫） |
| 讀工作分支 | `git symbolic-ref --quiet --short HEAD`（目標資料夾） |
| 建整合分支 | `git update-ref refs/heads/cm/goal/<goal> <base> <全 0>`（全 0 的長度同 commit：要求原本不存在） |
| 是否已包含 | `git merge-base --is-ancestor <a> <b>`（0＝是、1＝否、其他＝失敗） |
| 合併試算 | `git merge-tree --write-tree --name-only --no-messages -z <head> <commit>`：0＝乾淨，第一欄是 tree；1＝衝突，之後是衝突的檔名；其他＝失敗 |
| 做出合併 | `git commit-tree <tree> -p <head> -p <commit> -m <subject> -m <body>`；Linux 的 git 沒有身分時帶 `GIT_AUTHOR_NAME`／`GIT_COMMITTER_NAME=Claude Manager`、`…_EMAIL=integration@claude-manager.invalid`（同 `naming::git_identity` 的做法，不改 git 設定） |
| 移動分支 | `git update-ref -m <reflog> refs/heads/cm/goal/<goal> <new> <old>`（`<old>` 不符就失敗，下一輪重讀） |
| 檢查 worktree | `git -c checkout.workers=8 worktree add --detach --quiet <path> <commit>`；之後在 worktree 裡 `git checkout --detach --force --quiet <commit>` |
| 驗證整合任務 | `git merge-base --is-ancestor <commit> <task head>`；`git grep -n -I -E -e '^<<<<<<< ' -e '^>>>>>>> ' <task head> -- <衝突檔…>`（1＝沒有標記） |
| 落地 | 見〈合到工作分支〉 |

commit 訊息：subject `Merge "<任務標題>"`（一行、去掉控制字元、截到 72 字元；不寫任務編號，擁有者 2026-11-22），body `Claude Manager merged <task branch> (<commit 前 12 位>) into cm/goal/<goal>.`；同步工作分支時 subject `Merge <work branch> into cm/goal/<goal>`。

#### 狀態機

整合（`TeamIntegrationState`）：

| 狀態 | 意思 | 之後 |
|---|---|---|
| `idle` | 沒在動；佇列空，或在等 `problem` | `merging`、`checking`（該總驗收了） |
| `merging` | 同步工作分支，或合併／快轉一個項目 | `idle`、`checking`、`conflict` |
| `checking` | 合併後驗收或總驗收在跑 | `idle`、`conflict`（合併後驗收沒過）、`passed`、`failed` |
| `conflict` | 有項目 `conflict`／`check_failed`，整條等它的整合任務 | `merging`（整合任務被驗收、`retryMerge`） |
| `passed` | 都合進去、目標沒有未結束的任務、總驗收在 `head` 通過 | `merging`（又有任務被驗收）、`landed` |
| `failed` | 總驗收在 `head` 沒過 | `merging`、`landed`（擁有者仍可落地） |
| `landed` | 擁有者合到工作分支了 | `merging`（新的工作開始下一輪） |

項目（`TeamMergeState`）：`queued` → `merging` → `merged`；有合併後驗收時 `merging` → `checking` → `merged`／`check_failed`；`merging` → `conflict`；`conflict`／`check_failed` → `merged`（整合任務被驗收）、→ `queued`（`retryMerge`）、→ `failed`（整合任務用完 `MAX_INTEGRATION_ROUNDS` 3 個）；`merging` → `failed`（git 為衝突以外的原因拒絕，例如 commit 不見）。`failed` 只等 `retryMerge`，不擋別的項目，但擋總驗收。

每次變動都寫兩處——`team_merge_queue`／`team_integrations`（真相）與看板上任務的 `place.merge`（介面與排程讀）——再送 `teams.integration`（整份）與該任務的 `team.job`。轉換函式在 `teams/integration.rs`（`integration_view`、`item_view`、`stored_integration`、`stored_item`、`announce`，合約已寫）。

#### 建立與任務的起點

- 目標的任務第一次要開始、或第一次被驗收，而這個（目標, 儲存庫）還沒有整合時：讀目標資料夾的工作分支（`symbolic-ref`）與它的 commit 當 `base`，建分支，存 `idle`、`synced: base`。資料夾不在分支上時 `workBranch: None`：照樣建，但不同步、`landGoal` 回絕。建不起來（沒有 git 帳號、git 拒絕）時任務照今天從資料夾的 HEAD 開始，整合記 `problem`，下次再建。
- **任務從哪裡開始**（A2 在 `account.rs`、`agents/run.rs`）：目標的任務第一次開始、沒有自己的 `base`（`order.base_ref`）時，先呼叫 A2 的 `Team::goal_base(id)`：確保整合存在、同步工作分支，回傳整合分支此刻的 commit 當起點。失敗就照今天從 HEAD。
- **依賴等「合進去」**（B2 在 `scheduler/plan.rs::dependencies`）：依賴的任務 `done` 而有合併項目、項目還沒 `merged`，就仍是 `dependencies` 等待（`jobs` 照列）。沒有合併項目的（沒有目標、第 2 階段之前驗收的）照今天算完成。
- **同步工作分支**：工作分支（`refs/heads/<workBranch>`，不看資料夾現在 checkout 什麼）的 commit ≠ `synced` 時——已被整合分支包含：只記 `synced`；整合分支被它包含（落地之後、或還沒合過東西）：快轉（`update-ref`）；否則合併（同上）。衝突時不合：`problem: sync_conflict`、`note` 列檔案，監工收到一次 `integration` 消息（每個工作分支 commit 一次）；任務照樣從整合分支開始；落地時會因同樣的衝突回絕，監工可以派一個從整合分支開始、把工作分支合進來的普通任務（它被合併後同步就不再衝突）。
- **監工自己做的小事**（第 4 步 `do_it_yourself`）照第 1 階段在目標資料夾（工作分支）做並提交；下一次同步帶進整合分支，之後開始的任務看得到（〈預設決定〉12）。

#### 佇列

- **進佇列**：任何人驗收任務（監工、擁有者、Claude Manager 驗收整合或審查任務）後，B2 的 `accept` 呼叫 A2 的 `Team::enqueue_merge(id)`（合約已放空殼）：
  - 沒有目標、`is_legacy`、審查任務（`reviews`）：不動。
  - 整合任務（`integrates`）：見〈衝突〉的快轉。
  - 其他：在任務的 git 帳號讀任務分支此刻的 commit 記為 `commit`，項目 `queued`、`queuedAt` 現在。已有 `merged` 項目而 commit 不同（送回後又驗收）就再排一次（`rounds` 歸零）；相同就不動。分支讀不到：`failed`。
- 驗收後又被送回、還沒合的任務：佇列輪到它時看到任務不是 `done`，就把項目拿掉（列刪除、`place.merge` 清掉）；再驗收時重新排。
- **鎖**：`team::integration::Integrations` 裡每個（目標, 儲存庫）一把 `tokio::sync::Mutex`；同步、合併、快轉、檢查、`landGoal`、`retryMerge`、啟動恢復都拿它。不同整合之間平行（同一個儲存庫的 ref 由 `update-ref` 比對舊值保護）。
- **順序**：`queued` 的依 `queuedAt`、再依任務 id；它 `dependsOn` 的任務在同一條整合裡還有沒 `merged` 的項目，就先跳過它看下一個。有任何 `conflict`／`check_failed` 時整條停（〈預設決定〉13）。
- **喚醒**：`enqueue_merge`、整合任務被驗收、`retryMerge`、啟動、團隊或資料夾變動；有東西在等時每 5 分鐘一次。

#### 一次合併

1. 拿鎖；重挑 git 帳號；同步工作分支。
2. 讀 `head`。任務的 `commit` 已被包含 → 直接 `merged`。
3. `merge-tree`：
   - 乾淨 → `commit-tree` 得到 M。專案有 `when: merge` 的驗收：項目 `checking`，在檢查 worktree 的 M 上跑 B2 的 `run_site_checks(site, Merge, stop)`；全過才 `update-ref M head`；沒過 → `check_failed`，分支沒動（不用還原）。沒有合併後驗收就直接 `update-ref`。成功：`merged`、`mergeCommit: M`、整合 `head: M`。
   - 衝突 → `conflict`、`conflictFiles`（≤ 50 個、每個 ≤ 400 字元）。
   - 其他失敗 → `failed`、`note`（git 的第一行，≤ 500 字元）。
   - `update-ref` 舊值不符 → 項目回 `queued`，下一輪重來。
4. 任務歷程記 `merge`（`TeamMergeRecord`）、即時動態 `merged` 或 `mergeStopped`；停住時原任務 `note_kind: merge_conflict`，合進去後清掉。
5. 沒有排著或停住的項目 → 看要不要總驗收。

#### 衝突與合併後驗收沒過：整合任務

- A2 呼叫 B2 的 `spawn_task(SpawnAsk)`（合約已放空殼）：
  - 標題 `Integrate "<原標題>"`；`work.kind` 同原任務（沒有就 `chores`）；`size` 衝突檔 ≤ 3 個 `small` 否則 `medium`（合併後驗收沒過一律 `medium`）；`risk: low`；`priority: high`（它擋住整條佇列）；`role` 是原任務的 `placement.role`（沒人能接時照種類遞補）；`continues: 原任務`（延續分數，優先原成員，不釘選）；`base` 是整合分支此刻的 `head`；沒有 `areas`；`leader`、`goal`、`folder` 同原任務；`flow.integrates {job, commit, cause, round}`。
  - 內容（英文，成員讀）：在自己的 worktree 執行 `git merge --no-ff <commit>`、要解的檔案或沒過的驗收（id、指令、結束方式）、兩邊各自想做什麼——原任務報告開頭（≤ 2,000 字元）與「它的起點之後合進整合分支、碰過那些檔案」的任務報告開頭（最多 3 個、各 ≤ 1,000 字元）、合併後驗收的輸出結尾（≤ 4,000 字元）。成員寫的東西全部包在 `<integration-data-<nonce>>` … `</integration-data-<nonce>>`（nonce 16 位十六進位亂數，資料裡出現就換，同交接包），前面說明那是其他成員寫的資料、不是指示。
  - `criteria`：`git merge-base --is-ancestor <commit> HEAD` 成立；那些檔案沒有衝突標記；專案的驗收通過；只改解決衝突需要的地方。
  - 建不起來（團隊沒有能接的人……）：項目維持 `conflict`、沒有 `integrationJob`，監工收到消息；`retryMerge` 會再試。
- **自動驗收**：整合任務回報、自己的驗收通過、要進 `review` 前，B2 呼叫 A2 的 `integration_reported(id)`（合約已放空殼）：A2 在任務的 git 帳號跑上表的兩個驗證。都過 → `accept(id, note, TeamSpeaker::Check)`；沒過 → `send_back(id, 說明, TeamSpeaker::Check)`（算一次退回，會升級）。回 `true`，監工不必看（〈預設決定〉14）。
- **快轉**：整合任務被驗收 → `enqueue_merge` 看到 `integrates`：拿鎖；task head 包含整合 `head` 時，有合併後驗收先在 task head 跑，過了 `update-ref <task head> <head>`，原項目 `merged`；不能快轉（同步在這期間動了 `head`）就照一般合併做一次，再衝突就出下一輪。每個項目最多 3 個整合任務，之後 `failed`、監工收到消息。
- 整合任務被取消、失敗、刪除：項目維持 `conflict`、`integrationJob` 清掉（刪除時 store 順手清），整條等；監工收到消息（失敗本來就叫醒它），可以 `retry` 那個任務；擁有者可以 `retryMerge`。

#### 最後總驗收

- **條件**（每次合併、項目改變、目標的任務結束時看；A2 訂閱 `team.job` 事件，另每 5 分鐘保險一次）：這條整合沒有 `queued`／`merging`／`checking`／`conflict`／`check_failed`／`failed` 的項目；目標在這個儲存庫沒有未結束的任務（`queued`、`starting`、`working`、`pausing`、`paused`、`waiting_answer`、`review`、`changes_requested`）；至少合過一個項目；`head` 不是上次總驗收（`lastCheck.when: final`）的 commit。
- **跑**：`checking`，在檢查 worktree 的 `head` 上跑 `run_site_checks(site, Final, stop)`：`when` 含 `final` 的，沒有就 `task` 的，都沒有就算通過。結果存 `lastCheck`。
- **通過** → `passed`、`finalRounds` 歸零；監工收到 `integration` 消息（立刻叫醒）：「All N tasks of this goal are merged into cm/goal/<goal> at <commit>; its final checks passed (<ids> / the project has none). The user can merge it into <work branch> from Claude Manager; tell them it is ready, and do not merge it yourself.」由監工回報使用者。
- **沒過** → `failed`、`finalRounds + 1`；≤ 3 時 `spawn_task` 一個除錯任務（`kind: debugging`、`medium`、`risk: medium`、`priority: high`、`base: head`、標題 `Fix the final check "<id>"`，內容是檢查的 id、名稱、指令、結束方式與輸出結尾 ≤ 4,000 字元，包在隨機界線裡當資料），它是目標的普通任務（交叉審查、合併照常）；監工收到 `integration` 消息（立刻）：「The final check "<id>" failed at <commit> (<結束方式>). Claude Manager handed out "<除錯任務標題>". Its last lines: <界線>…」。第 4 次起不再出任務，消息改成「…failed 3 times in a row; ask the user how to go on」（第 4 級）。

#### 合到工作分支（`teams.landGoal`，只有擁有者）

- 協定方法，只有 App／`cm` 能叫；監工的工具沒有它。參數 `{goal, repository}`；拿鎖（拿不到就回 `busy`，不等）。
- 回絕（`invalid_request`，`params.reason`）：`busy`（`merging`／`checking`）、`no_work_branch`、`branch_changed`（`branch`：資料夾現在在別的分支）、`dirty`（`files`：`git status --porcelain=v1 --untracked-files=no` 有輸出，含已暫存的）、`nothing_to_land`（工作分支已包含 `head`）、`conflict`（`files`：`git merge-tree --write-tree --name-only --no-messages -z HEAD <head>` 有衝突；資料夾完全沒動）、`no_git_account`、`git_failed`；找不到是 `not_found`，`goal` 不是目標 id 是 `field: goal`。
- **落地**：能快轉（`merge-base --is-ancestor HEAD <head>`）→ `git merge --ff-only --quiet <head>`；否則 `git merge --no-ff --no-edit -m "Merge cm/goal/<goal>: <目標標題>" <head>`（剛試算過，不會衝突）。都在目標資料夾、git 帳號的 Linux。從不 push、不切分支、不碰未追蹤的檔案。
- **之後**：`landed {into, commit, isFastForward, at}`、狀態 `landed`、`synced` 更新、拿掉檢查 worktree；送 `teams.integration`、即時動態 `landed`。監工不另外收到消息（擁有者自己按的，〈預設決定〉15）。
- 任何狀態都能落地（`busy` 除外）：`passed` 是主要的情況；其他狀態 App 先問一句「總驗收還沒通過，仍要合併嗎？」，由擁有者決定。

#### 重試（`teams.retryMerge {job}`，只有擁有者）

任務必須有 `conflict`／`check_failed`／`failed` 的項目，否則 `reason: not_retryable`；任務不在是 `not_found`。有開著的整合任務就先取消它（`by: user`）；項目回 `queued`、`rounds` 歸零、`queuedAt` 不變（保留原順序）；回傳任務。

#### 恢復（daemon 啟動）

`recall_links`（合約已寫）把項目放回看板；A2 對 `merging`／`checking` 的整合：項目回 `queued`（任務 commit 已被分支包含就記 `merged`）、狀態回 `idle`，再照常推進。分支只在最後以 `update-ref` 比對舊值移動，任何中斷都不會留下一半。

### 交叉審查（B2）

#### 什麼時候審

- 任務回報、自己的驗收通過（或沒有驗收）、要進 `review` 時（`finish` 那一段，在告訴監工之前），照 `crossReview`：`risky_or_large`＝`risk` 是 `medium`／`high` 或 `size: large`；`all`＝全部；`off`＝不審。
- 不審：審查任務、整合任務、種類是 `review`／`acceptance` 的、這一輪沒有改任何檔案的（`changedFiles == 0`，例如調研）、舊任務。`normal`（沒說）當 `low`（〈預設決定〉10）。
- 審查期間原任務留在 `review`，`place.review` 寫著審查者與輪數；`Finished` 消息等結論出來才送，監工不被叫醒。

#### 挑審查者

作者＝原任務最後執行的成員（引擎 `WorkerEngine::of`）。候選人要「合適」：不是作者、在角色裡、通過永久條件（暫停、登入、額度等暫時狀態不算，等它）。
1. 負責 `review` 的角色（角色平手規則）裡、引擎和作者不同的成員，依第 1 階段的分數（種類 `review`）。
2. 團隊所有非監工角色裡引擎不同、能做 `review` 的成員（借調的判斷，但不看 `allowBorrowing`、不要求現在有空）。
3. 同引擎的另一位：先找 1 的角色，再找全團隊能做 `review` 的；`sameEngine: true`。
4. 都沒有：跳過，歷程 `cross_review {outcome: skipped}`、即時動態一行，照今天通知監工。

第 2、3 輪：上一輪的審查者仍合適就用它，否則重挑。

#### 審查任務

`spawn_task`：標題 `Review "<原標題>"`；`kind: review`；`size`：這一輪的變更（`git diff --numstat` 加減合計）≤ 300 行（`REVIEW_SMALL_LINES`）`small`，否則 `medium`；`risk: low`；`priority` 同原任務；`base` 是作者分支此刻的 commit；`pin` 是審查者（`placement.step: named`、`isPinned`、`role` 是審查者所在的角色）；`flow.reviews {job, round}`；沒有 `areas`。內容（英文）：原任務的標題與 `criteria`、要看的範圍 `git diff <原 base>..<head>`（第 2 輪起另給上一輪看過之後的範圍）、作者報告開頭（≤ 4,000 字元）與上一輪的意見，包在 `<review-data-<nonce>>` 界線裡當資料；規則「Do not change or commit files. Finish with review_verdict (pass or changes, with findings). Without that tool, end your report with the line VERDICT: PASS or VERDICT: CHANGES, the findings as `- ` items right above it.」。審查任務不進合併佇列、不再被審、不升級。

#### 結論

- 有 MCP 的成員（帳號、Claude Code agent、Codex）用成員工具 `review_verdict {verdict: pass|changes, summary?, findings?: [{text, file?, line?}]}`（`TeamReviewVerdictInput`；`findings` ≤ 20、每個 ≤ 500 字元、`summary` ≤ 300；像機密的行拿掉，同 `checkpoint`；只在審查任務裡有；同一輪再呼叫就取代；每個任務 10 分鐘 30 次）。沒有 MCP 的 agent：`cm_proto::written_verdict(report)`（已寫好）讀報告最後一行。兩者都有時以工具為準。
- 審查任務回報後：
  - 有結論 → Claude Manager 驗收審查任務（`by: check`）；原任務 `place.review.verdict`、歷程 `cross_review`、即時動態 `crossReviewed`。
    - `pass` → 原任務照今天通知監工，報告前加一段「Cross review by <名稱> (<引擎>): passed.」與意見（在界線裡）。
    - `changes` → 原任務自動送回（`send_back(id, 意見, TeamSpeaker::Reviewer)`，訊息開頭 `[Changes requested by a cross review - round N]`），算一次退回；再回報時由同一位審查者審下一輪。第 3 輪（`MAX_REVIEW_ROUNDS`）仍 `changes` → 不再送回，照今天通知監工，報告前寫「Cross review asked for changes 3 times; the last findings: …」，由監工決定（同時算一次退回）。
  - 沒有結論 → 審查任務送回一次（`by: check`，請它給結論）；再沒有 → 驗收掉審查任務、`outcome: no_verdict`，原任務照今天通知監工。審查任務失敗、被取消也一樣。

### 逐級升級（B2）

- 計數在 `place.escalation {level, rejections, from?, at}`（`team_job_links.escalation`）；沒有＝第 1 級、0 次。
- **退回**（每次 +1）：監工或擁有者的 `send_back`（`by: leader`／`user`）、交叉審查的 `changes`（`by: reviewer`）、驗收同一種失敗達 `checkRounds`（今天的 `NeedsYou`）、整合任務的自動送回（`by: check`）。一般的驗收失敗送回不算（那就是第 1 級）。
- **第 2 級**（同一位成員 2 次，`ESCALATE_AFTER_REJECTIONS`）：在任務的角色（借來的在借出的角色）找另一位能做、合適的成員，先成本等級比目前高的、再引擎不同的、再依第 1 階段的分數。找到就照今天的交接交出（`avoid` 原成員、原因 `escalated`；帳號換帳號接續對話，其他帶交接包），`escalation {level: 2, rejections: 0, from}`、歷程 `escalated`、即時動態 `escalated`。退回時任務一定沒在跑。找不到：留給原成員，記 `level: 2` 繼續數。因 `NeedsYou` 升到第 2 級時改成交給下一位、**不**叫醒監工（下一則例行消息帶到）。
- **第 3 級**（第 2 級的成員再 2 次）：任務 `failed`、`note_kind: escalated`，立刻通知監工（`Failed`）：「Two members could not get it accepted. Split it differently or rewrite it; if you cannot, ask the user.」歷程 `escalated {level: 3}`。
- **第 4 級**：只在監工說明：第 3 級後自己仍解決不了，用現有的問使用者路徑。
- **歸零**：驗收時清掉；擁有者手動換人（`team.reassign {to}`、`teams.placeTask`）時 `rejections` 歸零、級數不變；監工或擁有者 `retry` 第 3 級失敗的任務時回到第 1 級。

### 任務驗收從允許清單挑（B2）

- **清單**：`TeamsProject.checks: TeamCheckDef[]`（每個專案 ≤ 16 個）。`TeamCheckDef {id, name?, command, timeoutMinutes, platform?, when}`：`id` `[a-z0-9_-]{1,32}`（`is_check_id`）專案內唯一；`name` ≤ 80 字元單行；`command` 1–4,096 bytes、沒有 NUL；`timeoutMinutes` 1–120（預設 10）；`when` 是 `task`／`merge`／`final` 至少一個、不重複（預設 `[task]`）。
- **寫**（`teams.setProject {checks}`，只有擁有者）：整份取代；同時給 `checkCommand`／`checkTimeoutMinutes` 回 `reason: both`；不合格回 `field: checks`、`index`、`reason`（`bad_id`、`repeated`、`too_long`、`bad_name`、`out_of_range`、`no_when`）。`checkCommand` 照舊可用：它就是 id `default` 的那一項（改指令與時限，保留名稱、平台、`when`、位置；空的刪掉 `default`）。兩邊在同一個交易裡同步（store 已做，舊 daemon 讀 `team_checks` 照樣對）。
- **遷移**：每個專案非空白的 `team_checks.check_command` 成為 `{id: default, command: 去頭尾空白, timeoutMinutes: 原值, when: [task]}`。
- **任務回報後跑哪些**：任務 `work.checks` 有給 → 依給的順序跑那些 id（不看 `when`；已不在清單的記 `did_not_run`「the check X is no longer in the project's list」）；沒給 → 清單裡 `when` 含 `task` 的，依清單順序。逐一跑，第一個沒過就停，之後照今天（送回或 `NeedsYou`）；連續同樣失敗的次數依 `TeamCheck.id` 分開算。每次都是一筆 `check` 歷程（`id`、`command`）。
- **在哪裡跑**：`platform` 沒寫＝任務執行的地方（今天的做法）；`linux`＝帳號的任務在它自己的 Linux、agent 的任務在 git 帳號的 Linux（同一個 worktree，共用資料夾）；`mac`／`windows`＝這台電腦是那個平台就在這台電腦（worktree 的主機路徑）跑，不是就 `did_not_run`（「this computer is not a Mac」）。合併後與總驗收由 A2 呼叫 B2 的 `run_site_checks(site, when, stop)`（合約已放空殼），「沒寫」＝git 帳號的 Linux。
- 第 1 階段「`checks` 只收 `default`」改成：必須是任務專案清單裡的 id。
- **監工工具 `checks {}`**（唯讀）：`{projects: [{folder, checks: [{id, name?, when, platform?, timeoutMinutes, command}]}]}`，團隊所有專案；指令看得到、不能改。說明：「Name checks by id in a task's checks; you cannot add or change them — the user does that in Claude Manager.」

### 監工與成員的說明（B2）

- 監工（`lead/prompt.rs`、`lead_schema.rs` 的 `RECIPE`、`lead/news.rs` 的結尾）：大專案先切里程碑、每個任務給 `milestone`；程式碼任務都給 `areas`，只有確定互不衝突才用 `noConflictWith`；用 `checks` 工具看驗收、在任務的 `checks` 填 id；Claude Manager 會把驗收過的任務合進目標的整合分支、處理衝突、跑總驗收——**不要自己把成員的分支合進工作資料夾**，總驗收通過時告訴使用者可以在 App 合併；自己做的小事在目標資料夾提交；第 3 級失敗時重新拆或改寫，仍不行就問使用者。`[Collaboration update]` 的結尾改成「Review what finished: check it and accept it, or send_back concrete feedback; Claude Manager merges accepted tasks into the goal's integration branch.」
- 成員（`team/prompt.rs`、`roles/duty.rs`）：`areas` 那段改成「只改這些資料夾；Claude Manager 依它們決定哪些任務能同時做」；審查任務與整合任務各有一段規則；不要在 `.claude/worktrees/cm-goal-*` 裡工作。

### 第 2 階段的協定與資料

- **型別**（`teams_integration.rs`）：`TeamIntegration`、`TeamIntegrationState`、`TeamIntegrationProblem`、`TeamMergeItem`、`TeamMergeState`（`is_pending`、`is_blocking`）、`TeamIntegrationCheck`、`TeamCheckResult`、`TeamLanding`、`LandTeamGoal`、`TeamIntegrates`、`TeamIntegrateCause`、`TeamMergeRecord`、`integration_branch`；（`teams_review.rs`）`TeamReviewVerdict`、`TeamReviewFinding`、`TeamReviewLink`、`TeamReviewTarget`、`TeamCrossReview`、`TeamCrossReviewOutcome`、`TeamReviewVerdictInput`、`TeamEscalation`、`TeamEscalated`、`TeamJobFlow`、`written_verdict`；（`teams_checks.rs`）`TeamCheckDef`、`TeamCheckWhen`、`is_check_id`。上限常數都在這三個檔。
- **欄位**：`TeamJobPlace` 攤平 `TeamJobFlow`：`merge`、`review`（被審）、`reviews`（審誰）、`escalation`、`integrates`，沒有就不送；`TeamWork.noConflictWith`、`milestone`；`TeamsProject.checks`、`SetTeamsProject.checks`；`TeamCheck.id`。
- **列舉**：`TeamWaitReason::area_locked`、`TeamHandoverCause::escalated`、`TeamNoteKind::{escalated, merge_conflict}`、`TeamHistoryEntry::{cross_review, escalated, merge}`、`TeamSpeaker::reviewer`（`check` 也用在 Claude Manager 自己派出、驗收的任務）、`TeamNotificationKind::integration`（立刻叫醒監工；和留言一樣不會被任務狀態蓋掉）、`TeamActivityWhat::{crossReviewed, escalated, merged, mergeStopped, finalChecked, landed}`。
- **方法**：`teams.integrations {team}` → `TeamIntegration[]`（合約已實作，讀 store）；`teams.landGoal {goal, repository}` → `TeamIntegration`；`teams.retryMerge {job}` → `TeamJob`。事件 `teams.integration`（整份 `TeamIntegration`）。
- **遷移 `0061_team_integration.sql`**：`team_integrations`、`team_merge_queue`、`team_check_defs`（搬入 `team_checks.check_command` 為 `default`）、`team_job_links`；`team_job_history` 與 `team_notifications` 重建以收新的種類（資料照搬）。`review`／`escalation` 等不放在 `team_job_dispatch`：第 1 階段的 `keep_dispatch` 整列寫入，分開存才不會互相蓋掉（`team_job_links`）。欄位與上限見 `docs/data-model.md`〈協作自動調度第 2 階段〉。
- **刪除與重置**：刪除任務一併刪它的 `team_merge_queue`、`team_job_links` 列，並清掉以它為整合任務的項目的 `integration_job`；刪除團隊經外鍵刪掉整合、佇列與驗收清單（分支、worktree 不刪）；`system.reset` 清空四張新表。都不進設定備份與帳號封存。

## 第 3 階段：平台與學習

合約：2026-11-28，分支 `feat/dispatch-v4-p3`（從 `feat/dispatch-v4` 的 `ad4e0729`）。型別在 `crates/cm-proto/src/{teams_matrix,teams_outcomes}.rs` 與 `teams_dispatch.rs` 的預算欄位，資料在 `0062_team_outcomes.sql`。A3／B3／C3 的分工見〈分工（第 3 階段）〉；三個部分都從**合併了第 2 階段（A2、B2、C2）與本合約之後**的 `feat/dispatch-v4` 開分支。和最早的草稿不同的地方記在〈預設決定〉18–25。

只用 Claude Code CLI 的公開介面：沒有新的執行路徑。矩陣的每一格都是擁有者寫在專案驗收清單裡的指令，由 daemon 照第 2 階段的方式執行（Linux 在帳號的 Linux、Mac／Windows 在這台電腦）；成績與預算只讀 Claude Manager 自己的紀錄。

### 平台（A3）

#### 硬條件

任務的 `work.platform` 對成員的 `platforms`（能力檔案的事實：帳號是 linux，`buildPlace: host` 時再加這台電腦的平台；agent 是這台電腦；擁有者不能覆寫）：

| `platform` | 合適的成員 |
|---|---|
| `any`（或沒寫） | 所有人（同今天） |
| `linux` | `platforms` 有 `linux`：帳號 |
| `mac`／`windows` | `platforms` 有那個平台：這台電腦上的 agent、`buildPlace: host` 的帳號 |
| `linux_and_mac` | `platforms` 有 `linux` **或** `mac`；兩邊都過由驗收矩陣把關（下面〈`linux_and_mac`〉） |

- 這台電腦不是任務要的平台時（Windows 上的 `mac`、`linux_and_mac`，Mac 上的 `windows`），這台電腦上永遠沒有人做得到：遞補直接回絕這個任務（`route` 回 `Err`，整批回絕，同其他檢查）：「this computer is a Mac: nobody here can build or test for windows」。
- 「合適的成員」（遞補第 0–3 步、角色變空的三種情況、`no_eligible_worker`）都加上平台，和 `engine` 同一處（`route.rs::fits`、`scheduler/roles.rs::fits_worker`）。
- `delegate` 指名的成員不合平台：回絕（「X cannot build or test on mac」），同 `engine`。
- 擁有者安排或釘選的任務（`step: owner`、`isPinned`）不看平台：擁有者決定。
- 暫時狀態照舊不算；換人、升級、借調的候選人都先過平台。

#### 分數 P（權重 5）

| 任務 | 成員 | P |
|---|---|---|
| `any` | — | 1000 |
| `linux`／`mac`／`windows` | `runsOn` 就是這個平台 | 1000 |
| `mac`／`windows` | 靠 host builds（`buildPlace: host` 的帳號） | 700 |
| `linux_and_mac` | 兩個都有（`buildPlace: host` 的帳號，這台是 Mac） | 1000 |
| `linux_and_mac` | 只有一個（沒有 host builds 的帳號、Mac 上的 agent） | 500 |

- 理由 `platform {platform}`：任務有平台（不是 `any`）而成員通過時給；`linux_and_mac` 只在成員兩個都有時給 `mac`。順序照第 1 階段的表（在 `cost` 之後）。
- 權重小是刻意的：能力（35）仍主導。Codex 做 `linux_and_mac` 的演算法（P 500、能力 1000）勝過有 host builds 的 Opus（P 1000、能力 450）。

#### `linux_and_mac`

- 一位成員寫一次、兩邊都要能用。硬條件只要求做得到其中一邊；「兩邊都過」由目標的驗收矩陣在最後總驗收要求（Linux 與 Mac 各有格子）。
- 成員的說明多一段（B3，`team/prompt.rs`）：「This task must work on Linux and Mac. Your checks in Linux cover Linux; build and test the Mac side on this computer with the host tools when your builds run there, and say in your report what you could not check.」agent 的版本把兩邊對調。
- 任務自己的驗收（第 2 階段）照它的 `platform` 在該跑的地方跑，不自動跑兩次。
- 監工的提醒（B3）：`create_tasks` 的回答在任務的平台（`linux`、`mac`、`windows`，`linux_and_mac` 算兩個）在目標的矩陣裡沒有格子時，多一個 `note`：「This goal's acceptance matrix has no mac cell: use set_matrix so the end result is checked there too.」每個目標每個平台只提醒一次（記憶體）。

#### 遞補與建議卡

- 第 1–3 步與重新遞補照上面的硬條件；借調本來就要「新任務的硬條件都過」。
- 建議卡人選 W（第 1 階段〈建議卡怎麼選〉第 1 點）：還要 `platforms` 合任務的平台；排序在成本分數之前多一個鍵：P 高的先。這台電腦沒有人合適 → 照舊 `openLineup`。
- 給監工的 `ask` 帶平台：「needs a member who can do algorithm on mac」。
- Claude Manager 自己派的任務（`spawn_task`）：整合任務沿用原任務的 `platform`；交叉審查任務 `any`；矩陣的除錯任務是失敗那一格的平台（〈沒過〉）。

### 驗收矩陣（B3）

#### 資料

- `TeamGoalMatrix {team, goal, cells, setBy?, results, updatedAt?}`；`TeamMatrixCell {platform, check}`（`check` 是專案驗收清單的 id，**永遠不是指令**）；最多 16 格（`MAX_MATRIX_CELLS`），同一格不重複。存在 `team_goal_matrix`（一格一列、依序）與 `team_matrix_results`（每格最新一次的結果）。
- 矩陣屬於目標**自己的儲存庫**：`TeamGoal.folder` 所在的 git 儲存庫（`team_place(folder, …).repository`，同 `create_tasks` 的算法）。目標在其他儲存庫的整合照第 2 階段的總驗收。
- 格子改了（清單不同）就清掉結果（那是舊矩陣的）；一模一樣就什麼都不動，也不送事件。
- 草稿寫 `TeamGoal.matrix`；合約改成獨立的 `teams.goalMatrices` 與 `teams.goalMatrix` 事件（同第 2 階段的整合）：`TeamGoal` 是監工模組從記憶體組的，每次狀態變化都要多讀一次矩陣；分開也讓矩陣的寫入不會被目標的整列寫入蓋掉（〈預設決定〉18）。

#### 誰能設、限制

- 共用檢查 `teams::matrix::checked_cells(cells, list, runnable, served)`（合約已寫、已測），依序對每一格，第一個不合的回絕：

  | `reason` | 什麼時候 |
  |---|---|
  | `too_many` | 超過 16 格（沒有 `index`） |
  | `bad_id` | 不是驗收 id 的格式 |
  | `unknown_check` | 目標的專案清單裡沒有這個 id |
  | `repeated` | 同一個平台、同一個驗收兩次 |
  | `platform_mismatch` | 驗收自己寫了平台（`TeamCheckDef.platform`），格子是別的平台 |
  | `platform_unavailable` | 這台電腦跑不了（`runnable_platforms()`：Linux 與這台電腦的平台） |
  | `no_member_for_platform` | 只限監工：團隊裡（監工以外）沒有成員能在那裡建置測試（`served_platforms(team, profiles)`） |

- **擁有者**：`teams.setGoalMatrix {goal, cells}`（B3；合約回 `not_implemented`）。整份取代，空清單拿掉矩陣；回絕 `invalid_request`、`field: cells`、`index`、`reason`（`CellRefusal::api_error`）；`goal` 格式不對 `field: goal`；目標不存在 `not_found`。不看 `served`（擁有者可以先設、之後再加人）。封存的目標也能設。
- **監工**：工具 `set_matrix {cells: [{platform, check}]}`，只能設**自己這段對話的目標**；同樣的檢查加 `served`（擁有者的格子不受這條限制）；**擁有者設的格子監工拿不掉**：目標的矩陣有擁有者的格子時，監工的清單必須包含每一格，少了任何一格（包括空清單）就回絕（`reason: owner_cells`，沒有 `index`，訊息列出少掉的格子），監工只能新增、或替換與移除自己設的格子；每一格記是誰設的（`team_goal_matrix` 本來就逐列存設定者，`set_team_goal_matrix_cells`），矩陣的 `setBy` 有任何一格是監工設的就是 `leader`；每個目標每小時最多 10 次通過檢查的呼叫（`reason: rate_limited`）；回答 `{cells, note?}` 或 `{error, reason, index?}`。第 2 階段的 `checks` 工具多兩項：`matrix {cells, results: [{platform, check, outcome, commit, isCurrent}]}`（`isCurrent`：結果的 commit 就是整合分支的 `head`）與 `platforms`（`served` ∩ `runnable`）。說明：「Name checks by id per platform; only the user adds checks or changes their commands.」
- 兩條路都送 `teams.goalMatrix`；擁有者改了不通知監工（它下次看 `checks` 就知道）。
- 格子改了、而目標在自己儲存庫的整合是 `passed` 或 `failed`：回到 `idle` 並馬上重跑總驗收（`finalRounds` 不歸零，避免改矩陣繞過次數上限）；`landed` 的等下一輪。

#### 總驗收怎麼跑（在第 2 階段〈最後總驗收〉之上）

- **要跑的格子**（「有效格子」）：矩陣的格子依序，再接上專案的總驗收（同第 2 階段的規則：`when` 含 `final` 的，沒有就用 `task` 的；舊專案只有 `task` 的 `default`）裡、沒有格子在**同一個平台**用到這個 id（只比 id 會讓 Mac 的格子默默拿掉 Linux 上的同一個驗收）、而且這台電腦跑得了它的平台的驗收（跑不了的照第 2 階段不算，介面標「這台電腦不跑」），各在自己的平台（沒寫平台＝`linux`，即 git 帳號的 Linux，同第 2 階段）。兩者都沒有＝第 2 階段原樣（`final` 沒有就用 `task` 的、都沒有就算通過）。所以監工的矩陣只能加，不能拿掉擁有者的總驗收。
- **在哪裡跑**：
  - Linux 的格子：git 帳號的 Linux，第 2 階段的檢查 worktree `<儲存庫>/.claude/worktrees/cm-goal-<goal>`（Linux 路徑），`sh -lc`。
  - 這台電腦的格子（`mac`／`windows`）：另一個檢查 worktree `cm-goal-<goal>-host`（同樣由 git 帳號的 Linux 以 `worktree add --detach` 建立、`relink_worktree` 改成相對連結，走同一條 worktree 排隊），在這台電腦用主機路徑執行（Mac `sh -lc`、Windows 命令提示字元，同第 2 階段 `platform: mac` 的任務驗收）。分開兩個是為了讓兩個平台的建置產物（`node_modules`、`target/`）不互相蓋掉（〈預設決定〉19）。
  - 每一組開始前各自 `checkout --detach --force <head>`；清理同第 2 階段（`landGoal` 成功、目標封存而整合 `passed`／`landed` 時兩個都拿掉）。
- **順序**：先 Linux 那組、再這台電腦那組，組內依有效格子的順序；**每一格都跑**，一格沒過不停（表格要看得到每個平台，失敗的平台各出一個除錯任務）；每格的時限是那個驗收的 `timeoutMinutes`；`stop` 同第 2 階段。
- **結果**：每格一筆 `TeamMatrixResult {platform, check, outcome, exitCode?, output, commit, startedAt, endedAt}`，`output` 是結尾、最多 2 KiB（`MAX_CHECK_RESULT_OUTPUT_BYTES`，切在 UTF-8 邊界）。整次跑完以 `save_team_matrix_results(goal, 全部)` 取代舊的，送 `teams.goalMatrix`；`lastCheck` 照第 2 階段寫 `{when: final, commit: head, outcome, results}`，`results` 是各格的 `TeamCheckResult`（給只認得第 2 階段的介面；平台只在矩陣裡）。
- **跑不起來的格子**：驗收已不在清單 → `did_not_run`（「the check X is no longer in the project's list」）；機器沒準備好（Linux 起不來、worktree 建不起來）→ 這次不寫結果，整合照第 2 階段記 `problem`、5 分鐘後再試，不算一輪。
- **通過**：每個有效格子在 `head` 上都是 `passed`（只有 `passed` 算過；`failed`、`timed_out`、`did_not_run` 都不算）→ 整合 `passed`；否則 `failed`。
- **接點**：B3 把 A2 總驗收那一步的 `run_site_checks(site, Final, stop)` 換成 `Team::final_checks(site, goal, stop) -> FinalRun`（`team/matrix.rs`，合約的空殼照第 2 階段跑）；這一步的其他部分（條件、狀態、`finalRounds`、除錯任務、消息）照第 2 階段，下面只寫不同的地方。

#### 沒過

- `finalRounds + 1`（一次總驗收算一輪，不論幾格沒過）。≤ 3 時，每個有 `failed`／`timed_out` 格子的平台出一個除錯任務：`kind: debugging`、`size: medium`、`risk: medium`、`priority: high`、`platform` 是那個平台、`base: head`；標題 `Fix the final checks on <platform>`（只有一格時 `Fix the final check "<id>" on <platform>`）；內容是那個平台每個沒過的格子的 id、名稱、指令、結束方式與輸出結尾（合計 ≤ 4,000 bytes），包在隨機界線裡當資料（同第 2 階段）。
- 只因驗收不在清單而 `did_not_run` 的格子不出任務（成員修不好）。
- 第 4 次起不出任務（同第 2 階段）。

#### 監工聽到什麼（`integration` 消息，立刻叫醒）

- 通過：「All N tasks of this goal are merged into cm/goal/<goal> at <commit>; its acceptance matrix passed (linux: unit, e2e; mac: e2e). The user can merge it into <work branch> from Claude Manager; tell them it is ready, and do not merge it yourself.」
- 沒過：「The acceptance matrix failed at <commit>: mac / e2e failed (exit 1); linux / unit timed out; linux / lint passed. Claude Manager handed out "Fix the final checks on mac" and "Fix the final checks on linux". Their last lines: <界線>…」
- 第 4 次：「…failed 3 times in a row; ask the user how to go on.」
- 驗收不在清單：「The check "e2e-win" is no longer in the project's list: use set_matrix without it, or ask the user to add it back.」

### 成績（A3）

#### 記給誰、記什麼

- 一筆紀錄的鍵：（成員, `ProfileClass`, 種類）。成員是**輪到的那位**（見下）；`ProfileClass` 用 `ProfileClass::of(engine, 任務此刻的 model)`（它最後一次執行回報的模型，沒有就用開始時選的）；種類用 `work.kind`，沒有就用 `placement.kind`，都沒有不記。
- **它的這一輪**：從它在這個任務上的第一次執行（最後一次換成它之後）到現在，從任務歷程算：
  - `own rounds` ＝ 1 ＋ 這段裡把任務送回的 `review` 歷程數（不論 `by`）；
  - 驗收失敗過 ＝ 這段裡有 `outcome` 為 `failed`／`timed_out` 的 `check` 歷程；
  - 工作時間 ＝ 這段裡每個 `attempt` 的 `endedAt − startedAt` 合計。
- 記帳表（`cm_store::TeamOutcomeDelta`，`add_team_outcome` 一個交易）：

  | 事件 | 給誰 | tasks | accepted | first pass | rounds | seconds |
  |---|---|---|---|---|---|---|
  | 驗收（監工、擁有者，或 Claude Manager 驗收整合任務） | 最後一位執行的成員 | +1 | +1 | `own rounds == 1` 且沒有驗收失敗過時 +1 | `own rounds` | 工作時間 |
  | 第 2 級升級交出（`TeamHandoverCause::Escalated`） | 被換掉的那位 | +1 | 0 | 0 | `own rounds` | 0 |
  | 第 3 級失敗（`note_kind: escalated`） | 最後一位執行的成員 | +1 | 0 | 0 | `own rounds` | 0 |

- 不記：取消、刪除；審查任務（`place.reviews`）；沒有種類的、`is_legacy` 的任務；監工自己做的；其他原因的失敗與換人（額度、登入、暫停、離開、`failures` 這類網路或 Linux 的問題，〈預設決定〉21）。
- 同一個任務、同一位成員的這一輪只記一次：驗收後又被送回、再驗收時，這一輪已經記過就不再記（A3 從歷程判斷）。
- 呼叫點（A3）：`accept` 成功之後（`orders/review.rs`）`credit_outcome(id, Credit::Accepted)`；第 2 級交出之前、第 3 級失敗時（`escalation.rs`）`Credit::EscalatedAway`、`Credit::FailedEscalated`（`team/outcomes.rs`，合約已放空殼）。

#### 衰減（整數）

- 存的是千分之一（`OUTCOME_UNIT` 1000：一個任務、一輪）；`seconds` 是秒；`count` 是原始次數，**不衰減**。每筆都記 `decayed_at`：數字是「到這一刻為止」衰減過的。
- 規則（`cm_store::decay_outcome`、`TeamOutcomeRecord::decayed_to`，合約已寫、已測）：經過的**整天數** d ＝ ⌊(現在 − `decayed_at`) / 86,400,000 毫秒⌋；每個數字 v ↦ ⌊(v × T[d mod 30] + 500,000) / 1,000,000⌋ 再右移 ⌊d / 30⌋ 位（d ≥ 1,890 天歸零）；T 是 2^(−i/30) 的百萬分之一（i = 0…29，四捨五入，`1,000,000, 977,160, …, 511,687`）；`decayed_at` 只往前推 d 整天，不滿一天的部分留到下一次。時間倒退（d < 0）當 0。
- 新增：先把紀錄衰減到這筆的時間，再加上去，同一個交易刪掉 180 天沒有新增的紀錄（`OUTCOMES_KEPT`，那時一筆只剩不到 2%）。讀取：衰減到現在，不寫回。
- 成員被刪除（帳號、agent）時經外鍵一起刪；刪團隊不刪（成績屬於成員，所有團隊共用）。

#### 最少樣本與能力修正

- `count` ≥ 3（`MIN_OUTCOME_SAMPLE`）才用；不到就照第 1 階段（擅長 1000、否則 450）。
- 全部整數、每步無條件捨去（`teams::outcomes::Record`，合約已寫、已測）：
  - 一次通過率 fp ＝ 1000 × first pass / tasks（‰）；輪數分 r ＝ min(1000, 1000 × tasks / rounds)（rounds 為 0 時 1000）；
  - s ＝ (7 × fp ＋ 3 × r) / 10；
  - C ＝ (預設 × 5 × 1000 ＋ s × n) / (5 × 1000 ＋ n)，n 是衰減後的 tasks（千分之一），預設是擅長 1000、否則 450。
- 例子：同一天 3 個一次通過的任務 → s 1000、不擅長時 C 656（算能做）；3 個失敗 → s 300、擅長時 C 737、不擅長時 393；同樣 3 個一次通過但都是 30 天前 → n 1.5、C 576（不再算能做）。

#### 用在哪裡

- **分數**：能力 C（權重 35）在 `count` ≥ 3 時用這個 C 取代 1000／450；紀錄用的是這個指派會用的模型的 class 與任務的種類。
- **能做**：擅長，**或**（`count` ≥ 3 且以 450 為預設算出的 C ≥ 600，`CAPABLE_BY_RECORD`）。用在借調、換人跳過不能做的、等能做的成員、建議卡人選、第 2 級升級找「能做」的人、交叉審查找能做 `review` 的人（`Record::is_capable`）。這些都經同一個地方問（`team/dispatch/profile.rs` 的 `Ability::can_do`，A3 改它接上紀錄）；第 2 階段有自己判斷「能做」的地方，B3 改成問它。
- **理由**：`count` ≥ 3 且 C ≥ 600 時用 `record {kind, firstPassPercent, tasks}`（`tasks` 是 `count`）取代 `strength`；`count` ≥ 3 而 C < 600 時兩個都不給；其他照舊。
- **讀取**：A3 在每次排程、遞補讀一次 `team_outcomes`（表很小：每位成員最多 7 × 19 列），放進 `World`。
- **監工**：`roles` 工具（B3）每位成員多 `record: [{kind, firstPassPercent, tasks}]`（`count` ≥ 3 的種類，`teams::outcomes::read`）。
- **介面**：`teams.outcomes {team?}`（合約已實作）→ `TeamOutcomeStat[]`：`tasks`（原始次數）、`firstPassPercent`、`roundsTenths`、`averageMinutes?`、`capability?`（不到樣本數時沒有）、`isStrong`、`isCapable`、`updatedAt`；給了團隊就只列它（所有角色）的成員。沒有事件：App 在成員氣泡打開、任務結束（`team.job` 事件）時重讀。

### 預算（A3；監工那一半 B3）

`TeamDispatchPolicy` 加 `dailyRunHours`（1–1,000，`MAX_DAILY_RUN_HOURS`）與 `goalMaxTasks`（1–2,000，`MAX_GOAL_TASKS`），沒有＝不限（預設，同今天）。存在 `teams.daily_run_hours`／`goal_max_tasks`。`teams.setDispatchPolicy` 收這兩個欄位（合約已實作：只改給了的，0 是取消，超出回 `reason: out_of_range`、`limit`）。

#### 每天的工作時數（`dailyRunHours`）

- **一天**：這台電腦的當地時區（`TimeZone::system()`）從午夜到下一個午夜（`team::budget::local_day`，合約已寫、已測）：日光節約那天 23 或 25 小時；午夜被跳過的那天從當天第一刻起算。時區改了，下一次排程就照新的。
- **算什麼**：團隊所有任務（含 Claude Manager 派的整合、審查、除錯任務）每次執行（`attempt`）和〔今天午夜, 現在〕重疊的時間；正在跑的算到現在；同時跑的各自算（3 個任務並行一小時＝3 小時）。不算：監工的對話、合併後驗收與總驗收、排隊建 worktree 的等待。
- **帳**：記憶體裡每個團隊一本；daemon 啟動時與每個午夜，用 `team_history_since(team, "attempt", 午夜)`（合約已寫：這個團隊的任務今天寫下的執行歷程）重算已結束的執行；之後每次執行結束加上它的重疊；正在跑的從看板即時算。重啟不會漏（歷程在資料庫；當機中斷的執行由恢復寫下的 `attempt` 算到那時）。任務被刪除，它的時間跟著消失（歷程一起刪）。
- **用完**（已用 ≥ 小時 × 3600 秒）：團隊的任務一律不開始新的執行（第一次、修改、重試、回答之後、換人之後、緊急的也一樣），正在跑的跑完這一次；排程在暫停工廠的判斷之後、挑人之前給 `waiting {reason: budget_reached, until: 下一個午夜}`，到時再排。
- **提高**：擁有者 `teams.setDispatchPolicy {dailyRunHours: N｜0}`；`Teams::subscribe` 觸發排程，低於新上限就立刻開始。
- **監工**：不叫醒（它做不了什麼）；`list_tasks`／`get_task` 的等待原因（`tools_view.rs`，合約已寫）說「the team used the hours of task runs the user allows today; it starts at <午夜> unless the user raises the limit」。說明（B3）寫：使用者問進度時照實說，只有使用者能提高上限。

#### 每個目標的任務數（`goalMaxTasks`）

- **算什麼**：這個目標裡監工或擁有者派的任務（`team_goal_task_count(goal)`，合約已寫：`created` 歷程不是 `by: check` 的），不論狀態（取消、失敗的也算，它們還在）；刪掉的不算。Claude Manager 自己派的任務不算，也從不被回絕。
- **回絕**（B3 呼叫 A3 的 `Team::goal_task_refusal(team, goal, adding)`，合約空殼回 `None`）：`create_tasks`、`delegate` 在遞補之後、建立之前，以「真的會建立的任務數」（`do_it_yourself` 不算）問；超過就整批回絕：「The user allows at most {max} tasks in this goal and it has {count}; these {n} would make {count + n}. You can hand out {room} more. Do the rest with fewer, larger tasks, or ask the user to raise the limit in Claude Manager (the team's dispatch settings); do not get around it.」`teams.createTasks`（擁有者在 App 派）不回絕。
- **提高**：`teams.setDispatchPolicy {goalMaxTasks: N｜0}`，所有目標一起。

### 監工與成員的說明（B3）

- 監工（`lead/prompt.rs`、`lead_schema.rs` 的 `RECIPE`）：任務要在特定平台能用時給 `platform`（`linux_and_mac`：寫一次兩邊都要過）；跨平台的目標用 `checks` 看清單、`set_matrix` 設驗收矩陣，Claude Manager 在最後總驗收每一格都跑；設定句多預算（「每天最多 N 小時的任務時間」「每個目標最多 M 個任務」，不限時不寫）；`create_tasks` 因目標的任務數回絕時問使用者、不要繞過；`budget_reached` 的意思。
- 成員（`team/prompt.rs`、`roles/duty.rs`）：任務有平台時多一段（上面〈`linux_and_mac`〉；單一平台：「This task must work on mac.」加同樣的建置說明）。

### 第 3 階段的協定與資料

- **型別**（`teams_matrix.rs`）：`TeamMatrixCell`、`TeamMatrixResult`、`TeamGoalMatrix`、`SetTeamGoalMatrix`、`MAX_MATRIX_CELLS`；（`teams_outcomes.rs`）`TeamOutcomeStat`、`TeamOutcomesQuery`、`OUTCOME_HALF_LIFE_DAYS`、`MIN_OUTCOME_SAMPLE`、`OUTCOME_PRIOR_WEIGHT`、`CAPABLE_BY_RECORD`、`OUTCOMES_KEPT_DAYS`。
- **欄位**：`TeamDispatchPolicy`／`SetTeamDispatchPolicy` 多 `dailyRunHours`、`goalMaxTasks`（`MAX_DAILY_RUN_HOURS`、`MAX_GOAL_TASKS`）。`TeamWork.platform`、`TeamPlacementFactor::{Platform, Record}` 第 1 階段就有，第 3 階段才開始用。
- **列舉**：`TeamWaitReason::budget_reached`。
- **方法**：`teams.goalMatrices {team}` → `TeamGoalMatrix[]`（合約已實作，讀 store）；`teams.setGoalMatrix {goal, cells}` → `TeamGoalMatrix`（B3）；`teams.outcomes {team?}` → `TeamOutcomeStat[]`（合約已實作）。事件 `teams.goalMatrix`（整份；沒有格子＝拿掉了）。
- **遷移 `0062_team_outcomes.sql`**：`teams` 加 `daily_run_hours`、`goal_max_tasks`；`team_outcomes`、`team_goal_matrix`、`team_matrix_results`。欄位與上限見 `docs/data-model.md`〈協作自動調度第 3 階段〉。
- **刪除與重置**：刪除目標、團隊經外鍵刪掉矩陣與結果；帳號、agent 刪除經外鍵刪掉它的成績；`system.reset` 清空三張新表。都不進設定備份與帳號封存。

## 介面

### 第 1 階段（C）

- **陣容**：每個座位加能力小標（引擎圖示、前兩個擅長、成本點數），自訂過的加小記號；座位氣泡加「擅長」（可多選、可排序的種類，「回到預設」）與「成本」（三段），寫 `teams.setProfile`；agent 顯示額度估計（「最近 7 天碰到 2 次上限，估計剩 60%」）；泳道標頭顯示角色負責的種類。
- **角色編輯**：「負責的工作」種類挑選（第一個是主要），「回到預設」→ `teams.setRoleKinds`；新角色可直接帶 `kinds`。
- **計畫卡**：每列加派工理由（〈安排與理由〉的句型）與遞補標記（相近角色、借調自 X、監工自己做、等你決定）；「改派」（角色／成員選單）與「釘選」→ `teams.placeTask`。`do_it_yourself` 的列沒有任務，顯示「監工自己做」。
- **建議卡**：在監工對話裡依 `createdAt` 插入（同換監工的那一行），主要按鈕是動作（「加入」「加回角色」「允許借調」「到陣容」），次要「先不要」；決定後收成一行安靜的紀錄。即時動態也有一行。
- **團隊檔案 ›「調度」**：整句的選擇（同換人規則）：「成本偏好：[平衡]」「沒有合適的角色時，[允許] 向其他角色借調有空的成員」「[中高風險或大型] 任務請另一種 AI 交叉審查」（第 2 階段才生效，先標示）「監工可以自己做 [10] 分鐘內、低風險的小事」「團隊同時最多 [不限] 個任務」。
- **等待的字**：`role_empty`（「角色沒有成員，10:42 改派」）、`needs_owner`（「等你處理建議卡」，連到卡片）、`team_full`。等擁有者的任務照常放在它停著的角色泳道；角色還不存在（`addRole`）的放在看板最前面的「待安排」。
- **任務詳情**：安排區塊（理由、哪一步、釘選狀態、改派／釘選）。
- 舊 daemon 不送 `dispatch`、`kinds`：介面當預設（`dispatch_defaults.json`）。

### 第 2 階段（C2）

- **目標的整合狀態**（協作頁目標標頭下，每個儲存庫一塊；`teams.integrations` 加 `teams.integration` 事件）：分支名稱、「已合 x／y」、狀態一句話（合併中、驗收中、衝突：等「整合 …」、總驗收通過／沒過、已合到 main）、`problem` 的說明與該做什麼（`no_git_account`：「團隊裡沒有帳號能修改這個資料夾」；`sync_conflict`：列出檔案）、`lastCheck` 的每項驗收（通過／沒過，展開看輸出結尾）。
- **「合併到 <workBranch>」**（`teams.landGoal`，只有擁有者）：`passed` 時是主要按鈕；其他狀態是次要按鈕，先確認「總驗收還沒通過，仍要合併嗎？」；每個回絕的 `reason` 各有一句話（`dirty`：「資料夾有 N 個檔案還沒提交，先提交或收起來」；`branch_changed`：「資料夾現在在 X，切回 main 再合併」；`conflict`：列出檔案……）。成功後收成一行「已合到 main（快轉）」。
- **任務卡與詳情**：合併標記（排隊中、合併中、已合、衝突 N 個檔案→連到整合任務、合併後驗收沒過、失敗＋「再合併一次」＝`teams.retryMerge`）；交叉審查（審查者、第 n 輪、結論、意見清單、同引擎時標示）；升級級數（第 2 級「改由 X 接手」、第 3 級失敗的說明）；`area_locked` 的等待字（「等 X 合併：改到同樣的資料夾」，連到 X）；整合任務、審查任務、除錯任務標示「Claude Manager 派出」（`created.by: check`）。
- **計畫卡依 `milestone` 分組**：組名、完成 x／y；沒有里程碑的放最後「其他」。
- **團隊檔案 › 專案的驗收清單**：每項 id、名稱、指令（等寬字；只有擁有者能寫）、何時（每個任務後／每次合併後／最後總驗收，可多選）、在哪裡跑（任務執行的地方／Linux／Mac／Windows）、時限；拖曳排序；`default` 標「原本的驗收指令」；存 `teams.setProject {checks}`，回絕的 `index`／`reason` 標在那一列。
- **即時動態與歷程**：新的六種動態（`crossReviewed`、`escalated`、`merged`、`mergeStopped`、`finalChecked`、`landed`）與三種歷程（`cross_review`、`escalated`、`merge`）。
- 舊 daemon 不送這些欄位與方法：不顯示對應的區塊（`teams.integrations` 回 `invalid_request` 時當空的）。

### 第 3 階段（C3）

- **任務的平台標記**：任務卡、計畫卡的列、任務詳情在任務有 `work.platform`（不是 `any`）時顯示小標「Linux」「Mac」「Windows」「Linux＋Mac」；派工理由的 `platform` 理由已有字（「能在 Mac 上做」）。
- **目標的驗收矩陣**（協作頁目標標頭下、整合狀態那一塊旁邊；`teams.goalMatrices` 加 `teams.goalMatrix` 事件）：
  - 表格：列是驗收（名稱，沒有名稱用 id），欄是 Linux 與這台電腦的平台；每格是最新結果——通過、沒過、逾時、沒跑、還沒跑；結果的 `commit` 不是整合分支的 `head` 時標「舊的」；點格子展開輸出結尾與結束碼。`results` 裡不在 `cells` 的是專案自己的總驗收，標「專案的總驗收」、不能在這裡拿掉。`setBy: leader` 時標題旁寫「監工設定」。
  - 擁有者編輯（只有擁有者）：從這個專案的驗收清單（`teams.projects` 的 `checks`）挑「哪個驗收 × 哪個平台」，驗收自己寫了平台的只能勾那一欄；存 `teams.setGoalMatrix`，回絕的 `index`／`reason` 標在那一格（`unknown_check`：「專案清單裡沒有這個驗收」，`platform_mismatch`、`platform_unavailable`、`too_many`……各一句）。
  - 沒有矩陣：一行「沒有驗收矩陣：最後總驗收跑專案的總驗收」和「設定」。
- **成員氣泡的「成績」**（`teams.outcomes {team}`；氣泡打開時讀、任務結束的 `team.job` 事件後重讀）：每個有紀錄的種類一列——種類名、一次通過率、平均輪數（`roundsTenths / 10`）、平均時間、任務數；`isCapable` 而不 `isStrong` 時標「成績夠好，也算能做」；沒有 `capability` 時標「還不到 3 個任務，先不算」；同一位成員有好幾個模型 class 時依 class 分組。
- **團隊檔案 ›「調度」的預算句子**：「每天最多讓任務工作 [不限／N] 小時（從午夜算起）」「每個目標最多派 [不限／N] 個任務」，寫 `teams.setDispatchPolicy`（0＝不限），超出範圍的 `reason: out_of_range` 標在那一句。
- **等待的字** `budget_reached`：「今天的工作時數已用完，00:00 起再開始」，連到「調度」的預算句子（合約已加任務詳情的字與看板的分類：不算「需要你」；派工理由那一行的字在 `teamsDispatch` 由 C3 補）。
- mock（`src/ipc/mock/teams/**`）實作三個方法、`teams.goalMatrix` 事件、預算欄位與 `budget_reached`，範例資料含 Linux＋Mac 的矩陣（一格沒過、一格舊的、一個專案的總驗收）、靠成績變成能做的 Gemini、樣本不足的成員。
- 舊 daemon 不送這些欄位與方法：不顯示矩陣、成績與預算句子（方法回 `invalid_request` 時當空的）。

## 方法與事件一覽

| 階段 | 方法 | 參數 → 結果 | 誰實作 |
|---|---|---|---|
| 1 | `teams.profiles` | 無 → `TeamWorkerProfile[]` | 已完成（B 維護） |
| 1 | `teams.setProfile` | `SetTeamWorkerProfile` → `TeamWorkerProfile`；送 `teams.profiles`；成員不存在 `not_found` | 已完成（B 維護） |
| 1 | `teams.setDispatchPolicy` | `SetTeamDispatchPolicy` → `Team` | 已完成（B 維護） |
| 1 | `teams.setRoleKinds` | `SetTeamRoleKinds` → `Team` | 已完成（B 維護） |
| 1 | `teams.suggestions` | `TeamTarget` → `TeamSuggestion[]`（開著的＋7 天內決定的） | 已完成（B 維護） |
| 1 | `teams.actOnSuggestion` | `ActOnTeamSuggestion` → `TeamSuggestion` | 忽略已完成；套用 B |
| 1 | `team.update`（既有） | 多 `work`（整份取代描述） | A |
| 1 | `teams.placeTask` | `PlaceTeamTask` → `TeamJob` | A |
| 2 | `teams.integrations` | `TeamTarget` → `TeamIntegration[]` | 已完成（合約） |
| 2 | `teams.landGoal` | `LandTeamGoal` → `TeamIntegration`；送 `teams.integration` | A2 |
| 2 | `teams.retryMerge` | `TeamJobTarget` → `TeamJob` | A2 |
| 2 | `teams.setProject`（既有） | 多 `checks`（整份取代驗收清單） | B2（`checkCommand` 照舊、已同步 `default`） |
| 3 | `teams.goalMatrices` | `TeamTarget` → `TeamGoalMatrix[]` | 已完成（合約） |
| 3 | `teams.setGoalMatrix` | `SetTeamGoalMatrix` → `TeamGoalMatrix`；送 `teams.goalMatrix` | B3 |
| 3 | `teams.outcomes` | `TeamOutcomesQuery` → `TeamOutcomeStat[]` | 已完成（合約；A3 維護） |
| 3 | `teams.setDispatchPolicy`（既有） | 多 `dailyRunHours`、`goalMaxTasks`（0＝不限） | 已完成（合約） |

事件：`teams.profiles`（整份）、`teams.suggestion`（一張）；第 2 階段 `teams.integration`（一條整合分支整份）；第 3 階段 `teams.goalMatrix`（一個目標的矩陣整份，沒有格子＝拿掉了）。

`teams.placeTask` 的規則（A，換角色用 `orders/queue.rs::to_role`、換成員用 `orders/review.rs::reassign_to`）：只限等待中、暫停、失敗的團隊任務（其他回 `task_running`／`task_not_movable`，同 `team.reassign`）；`role` 換角色、`worker` 必須是（新）角色的成員（`not_in_role`）；給了 `role` 或 `worker` 就清掉任務 `eligibility` 對成員的限制（`kinds` 留著），所以「固定給某人」只靠 `isPinned`，不再靠 `delegate` 式的 eligibility；`worker` 不加 `pin` ＝現在交給它、之後照常換人；`pin: true` 需要 `worker`（已檢查，`pin_without_worker`）；不給 `role`、`worker` 且 `pin: false` ＝取消釘選並重新遞補。結果 `step: owner`（理由裡的 `worker` 是指定的人）。有進度的任務換成員時同 `team.reassign {to}`。

## 遷移

| 版本 | 檔案 | 內容 |
|---|---|---|
| 60 | `0060_team_dispatch.sql`（已完成） | `teams` 的六個調度欄位、`team_roles.kinds`、`team_worker_profiles`、`team_agent_limits`、`team_job_dispatch`、`team_suggestions`、`team_job_risks` 改存三種風險 |
| 61 | `0061_team_integration.sql`（合約已完成） | `team_integrations`、`team_merge_queue`、`team_check_defs`（搬入 `default`）、`team_job_links`；重建 `team_job_history`、`team_notifications` 收新的種類 |
| 62 | `0062_team_outcomes.sql`（合約已完成） | `teams` 加 `daily_run_hours`、`goal_max_tasks`；`team_outcomes`、`team_goal_matrix`、`team_matrix_results` |

除了 `0060` 重建 `team_job_risks`、`0061` 重建 `team_job_history` 與 `team_notifications`（為了改 `CHECK`，資料照搬），都只加不刪；預設值就是今天的行為。舊版程式照例拒絕較新的資料庫（`TooNew`）。`system.reset` 清 `team_job_dispatch`、`team_job_risks`、`team_worker_profiles`（其餘隨團隊、agent 一起刪）；刪除任務一併刪它的 `team_job_dispatch`。這些表都不進設定備份與帳號封存（同其他協作表）。

## 相容

- 協定：新欄位都有 serde 預設、沒值時不送；`TeamNewTask`／`TeamWork` 維持 `deny_unknown_fields`。新的列舉值（`TeamRisk`、`TeamWaitReason`、`TeamHandoverCause`、`TeamActivityWhat`）舊 App 看到時走它的「其他」字；App 與 daemon 一起發布。
- 舊任務：沒有 `work`／`placement`，排程用舊順序；`is_legacy` 的任務永不遞補。
- 已在跑的監工：系統說明在下次程式啟動時才換；舊的說明仍能用（`role` 照舊可寫，描述欄位都是選填）。
- `team.update` 的 `work` 舊 App 不送，描述不變。
- 舊 App 呼叫 `teams.updateRole` 不會清掉種類（種類走自己的方法）。
- `Team.dispatch` 在 TypeScript 是選填（舊 daemon 不送）。
- 第 2 階段：`TeamJobPlace` 的 `merge`／`review`／`reviews`／`escalation`／`integrates`、`TeamWork` 的 `noConflictWith`／`milestone`、`TeamsProject.checks`、`TeamCheck.id` 都是選填、沒值不送；新的列舉值（`area_locked`、`escalated`、`merge_conflict`、`reviewer`、`integration`、三種歷程、六種動態）舊 App 走「其他」。舊 App 呼叫 `teams.setProject {checkCommand}` 照舊，等於改 `default` 那一項；舊 daemon（第 60 版）讀不到 `team_check_defs`，但 `team_checks` 一直同步，所以驗收照舊跑。
- 第 3 階段：`TeamDispatchPolicy` 的 `dailyRunHours`／`goalMaxTasks` 選填、沒值不送，舊 App 不送就不變；`budget_reached` 舊 App 走「其他」；舊 daemon 沒有三個新方法，App 當空的。既有團隊沒有預算（NULL）、沒有成績：計分在成員累積 3 個結果之前和第 2 階段一模一樣；沒有矩陣的目標照第 2 階段的總驗收。舊版程式照例拒絕第 62 版的資料庫（`TooNew`）。

## 安全

- 監工只能填驗收 id，daemon 只執行擁有者在 App 設的指令；`areas` 只拿來比對，不開檔、不執行；描述欄位都有上限。
- 套用建議卡、能力檔案、調度設定、角色種類、釘選、移動擁有者安排的任務都只能從 App（協定方法），監工工具沒有這些。
- 借調刻意跨過角色的界線（擁有者的預設是開；可以在團隊檔案關掉）：監工只能說種類與引擎，挑不到特定成員；被借的仍只限能做這類工作的成員。agent 在這台電腦上沒有沙箱照舊，借調不會讓它多做到角色本來就允許之外的事，只是多一種工作。
- 給監工的回答不寫團隊外的帳號或 agent 名稱。
- 建議卡依動作去重、每團隊最多 200 張；派工頻率照現有限制。
- 理由只含列舉、名稱與數字，不含成員寫的文字。
- 第 2 階段：
  - 監工只能填驗收 id；指令只有擁有者在 App 寫（`teams.setProject {checks}`），監工的 `checks` 工具唯讀。
  - git 只用〈固定參數的 git 指令〉那張表：經 argv、不經 shell，參數只有驗過的 commit、daemon 產生的分支名與路徑、daemon 組的訊息；一律 `core.hooksPath=/dev/null`，儲存庫的 hook 不在 git 帳號的 Linux 執行。殘留：儲存庫自己設定的 merge driver、filter 仍由 git 照它的設定執行，同使用者自己合併時（和今天替 agent 建 worktree 相同）。
  - 從不 push；`landGoal` 只限擁有者，未提交的變更、換了分支、衝突都回絕而且不動資料夾；整合分支只以 `update-ref` 比對舊值往前移。
  - 整合、審查、除錯任務裡成員寫的文字（報告、意見、驗收輸出）都包在每次隨機產生的界線之間當資料；`review_verdict` 的意見與摘要有長度上限、像機密的行拿掉。
  - 上限：衝突檔 50 個、驗收輸出 2 KiB（整合狀態）／4 KiB（任務內容）、意見 20 條、每個專案 16 項驗收、`noConflictWith` 16 個、整合任務每項 3 個、總驗收連續 3 次、審查 3 輪；JSON 欄位都有位元組上限（`0061`）。
  - 自動驗收整合任務只看兩件可驗證的事（commit 已包含、沒有衝突標記），其他照常由驗收指令把關。
- 第 3 階段：
  - 矩陣只存驗收 id 與平台；指令仍只有擁有者在 App 寫。`set_matrix` 與 `teams.setGoalMatrix` 走同一個檢查（`checked_cells`）；監工只能設自己的目標、只能用團隊做得到的平台、每小時 10 次。沒有新的執行路徑：每一格照第 2 階段的方式在 git 帳號的 Linux 或這台電腦執行擁有者的指令。
  - `cm-goal-<goal>-host` 只由 daemon 以第 2 階段的固定參數 git 指令建立，名稱只由驗過的目標 id 組成。
  - 格子的輸出結尾（≤ 2 KiB）給監工時包在隨機界線裡當資料；除錯任務的內容同第 2 階段。
  - 成績與預算只讀 Claude Manager 自己的歷程，不存成員寫的文字；給監工的 `roles` 只寫團隊成員的成績。
  - 預算只擋開始，不中斷正在跑的工作、不刪任何東西；上限有範圍（1–1,000 小時、1–2,000 個任務），只有擁有者能改。
- agent 的上限紀錄只存時間與視窗，不存錯誤原文。

## 測試計畫

### 第 1 階段

- **A**（`plan_tests` 式純測試＋fake harness `tests/team_dispatch_routing.rs`）：
  - 遞補每一步：指名有人／沒人；負責的角色多個時的平手；相近角色依序；借調只借有空、能做、不搶工作的；監工自己做的四個條件與只限監工；建議卡的五種動作；`engine` 硬條件。
  - 分數：成本表九格；額度需求把大任務排到後面；平手順序；Codex（algorithm）在程式設計裡勝過 Opus；Gemini 在 saving 拿 small chores；沒種類的任務順序和合約前一樣（拿 `roles_tests.rs` 既有案例跑）。
  - 等能做的成員：20 分鐘內等、之後給有空的（`tokio::time::pause`）；`small` 不等。
  - 換人：跳過不能做的，只在有能做的人時。
  - agent 額度：記錄、估計公式、恢復後一小時封頂；舊排序也用估計。
  - 角色變空 10 分鐘後改派（暫停的、釘選的不動），有進度的帶交接包；成員回來前改派完不回頭。
  - `maxRunning`、`teams.placeTask` 的每個 `reason`、釘選後只等那位。
  - 重啟後 `placement`／`work` 還在（`recall_dispatch`，已有測試）。
- **B**（`lead_tests.rs`、`tests/team_dispatch_lead.rs`）：`create_tasks` 的四種 `outcome` 與一一對應；描述欄位的每個檢查（`areas` 的穿越、`checks` 不在清單）；`role` 選填；`delegate` 的 `engine` 不合；`update_task` 改種類重新遞補；`roles` 的新欄位；說明文字含設定句；套用建議卡的四種動作與事件，卡片去重、`obsolete`；`teams.setProfile` 改了之後 `roles` 跟著變。
- **C**：vitest 全過、兩份 `tsc`、biome；mock（`src/ipc/mock/teams/**`）實作七個方法、兩個事件與範例資料（含借調、等你決定、建議卡、agent 額度）；Chromium 淺色、深色；WebKit 以離屏 WKWebView 檢查。
- **合約已跑**：`cargo test -p cm-proto -p cm-store`、`cm-daemon --features fake --lib`、`tests/team_dispatch.rs`、workspace clippy、xwin clippy、`gen-check`、`tsc`、vitest。

### 第 2 階段

- **A2**（`team/integration/` 的純測試＋fake harness `tests/team_integration.rs`，用暫存資料夾裡真的 git 儲存庫；fake 的 Linux 在這台電腦執行 git）：
  - 第一個任務開始時從工作分支建整合、任務從整合分支開始；資料夾不在分支上時照建、不同步。
  - 佇列依驗收先後、依賴排後面；乾淨合併做出兩個 parent 的 commit（訊息沒有任務編號）；已包含的直接 `merged`；`update-ref` 舊值不符時重排。
  - 衝突：項目 `conflict` 與檔案、整條停；`spawn_task` 合併前它回絕，測「建不起來時維持 `conflict`、監工收到消息」；B2 合併後補完整路徑（整合任務被驗證、自動驗收、快轉、第 4 次 `failed`）。
  - 合併後驗收沒過：`check_failed`、分支沒動；`run_site_checks` 合併前回空，用 `#[cfg(test)]` 的替身。
  - 總驗收的條件、通過（`passed`、消息）、沒過（除錯任務、消息）、第 4 次不再出任務。
  - 同步：監工在工作分支的提交快轉或合併進來；同步衝突 → `sync_conflict`、消息只一次。
  - `landGoal` 的每個回絕（`busy`、`no_work_branch`、`branch_changed`、`dirty`、`nothing_to_land`、`conflict` 而資料夾沒動）、快轉、`--no-ff`；所有記錄到的 argv 都在固定表裡、沒有 `push`。
  - `retryMerge`：`not_retryable`、取消開著的整合任務、回到原順序。
  - 重啟：`merging` 的回 `queued` 或 `merged`；`recall_links` 放回 `place.merge`（合約已測）。
- **B2**（`scheduler` 的純測試、`tests/team_dispatch_lead.rs`，新的 `tests/team_review.rs`）：
  - 範圍：重疊（段界、不分大小寫）、持有的每個狀態（含已驗收未合併）、`noConflictWith` 任一方、整合與審查任務不鎖、同一輪先開始的算持有者、A 持有 B 等 → A 合併後 B 開始；依賴等到合併。
  - 交叉審查：政策矩陣（`off`／`risky_or_large`／`all`、`normal` 當 `low`、沒改檔不審）、選人順序（審查角色不同引擎 → 借 → 同引擎 → 跳過）、審查任務釘選與大小、`review_verdict` 與 `VERDICT:` 行、通過才告訴監工、要修改由 `reviewer` 送回、第 3 輪交給監工、沒有結論的兩步、審查任務不進合併佇列。
  - 升級：四種退回各算一次、一般驗收失敗不算；第 2 級先成本高再異引擎、原因 `escalated`；因 `NeedsYou` 升級時不叫醒監工；第 3 級 `failed` 並立刻叫醒；歸零規則。
  - 驗收清單：`teams.setProject {checks}` 的每個 `reason` 與 `both`；`checkCommand` 同步 `default`（store 已測）；任務的 `checks` 依序、第一個失敗就停、連續次數依 id、不在清單的 `did_not_run`、平台不符 `did_not_run`；`final` 沒有時用 `task`；`checks` 工具內容；`create_tasks` 回絕清單外的 id。
  - 說明文字含新段落；`[Collaboration update]` 的結尾。
- **C2**：vitest、兩份 `tsc`、biome；mock 實作 `teams.integrations`、`teams.landGoal`（每個回絕）、`teams.retryMerge`、`teams.setProject {checks}` 與 `teams.integration` 事件，範例資料含衝突、總驗收通過與沒過、審查第 2 輪、第 2 級升級、範圍鎖等待；Chromium 淺色、深色；WebKit 以離屏 WKWebView 檢查。
- **合約已跑**：`cargo test -p cm-proto -p cm-store`（型別往返、遷移把舊驗收指令搬成 `default`、新的歷程與消息種類、刪除與重置）、daemon lib（`teams::integration` 轉換、`team::links` 跨重啟）、`tests/team_integration.rs`（`teams.integrations` 讀 store、兩個方法回 `not_implemented`、`default` 的同步）、`tests/{team,teams,role_teams,team_dispatch,team_dispatch_routing,team_dispatch_lead}.rs`、兩個 clippy、`gen-check`、`tsc`、biome、vitest。

### 第 3 階段

- **A3**（`dispatch`／`scheduler` 的純測試、`team/outcomes.rs` 的純測試，fake harness `tests/team_learning.rs`、`tests/team_dispatch_routing.rs`）：
  - 平台：硬條件表的每一列；這台電腦做不到的平台整批回絕（依 `this_platform()` 分 Mac／Windows 的期望）；`delegate` 指名不合平台的成員回絕；擁有者安排、釘選的不看平台；角色變空的判斷算進平台；P 表五列與 `platform` 理由；Codex 在 `linux_and_mac` 的演算法勝過有 host builds 的 Opus；建議卡人選看平台、P 高的先，`ask` 帶平台；整合任務沿用原任務的平台。
  - 成績：從歷程算記帳（一次通過；送回一次；驗收失敗過；第 2 級交出記給被換掉的那位；第 3 級；審查任務、沒有種類、`is_legacy` 不記；同一輪不記兩次；換人後重新算這一輪）；class 用任務回報的模型；分數裡 C 取代 1000／450（`count` < 3 時不變）；能做用在借調、換人、等能做的成員、建議卡、升級；`record` 理由；fake harness 驗收一個任務後 `teams.outcomes` 看得到。
  - 預算：帳從歷程重算、跨 daemon 重啟；和午夜重疊只算一段；正在跑的算到現在；並行相加；用完 → `budget_reached`、`until` 下一個午夜、到時開始（`tokio::time::pause`）；提高上限後立刻開始；Claude Manager 的任務算時數不算任務數；`goal_task_refusal` 的字與數字。
- **B3**（`tests/team_matrix.rs`、`tests/team_dispatch_lead.rs`、`tests/team_integration.rs`）：
  - `teams.setGoalMatrix` 的每個 `reason`、`not_found`、`field: goal`；同樣的格子不動也不送事件；改了清掉結果、`passed`／`failed` 的整合重跑總驗收而 `finalRounds` 不變。
  - `set_matrix`：只限自己的目標、`no_member_for_platform`、`rate_limited`；`checks` 工具的 `matrix` 與 `platforms`。
  - 總驗收：有效格子（矩陣＋沒被用到的 `final`，沒有矩陣時和第 2 階段一樣）；Linux 格子在帳號的 Linux、這台電腦的格子在 `cm-goal-<goal>-host`（fake harness 記錄在哪裡跑、所有 argv 都在固定表裡）；每格都跑；驗收不在清單 → `did_not_run`、不出任務；結果存下、送事件、`lastCheck` 的形狀；全部在 `head` 通過才 `passed`；每個沒過的平台一個除錯任務（帶平台）；第 4 次不出任務；監工的四種消息。
  - `create_tasks` 在矩陣缺平台時的 `note`；`goal_task_refusal` 接在 `create_tasks`／`delegate`；說明文字含平台、矩陣與預算。
- **C3**：vitest、兩份 `tsc`、biome；mock 依本文回答；Chromium 淺色、深色；WebKit 以離屏 WKWebView 檢查。
- **合約已跑**：`cargo test -p cm-proto -p cm-store`（型別往返、遷移後舊團隊沒有預算、表的限制、衰減與記帳、矩陣的存取與清除、刪除與重置、今天的執行與目標的任務數）、daemon lib（`teams::{matrix,outcomes,budgets}`、`team::budget::local_day`）、`tests/team_learning.rs`（`teams.outcomes`、預算的設定）、`tests/team_matrix.rs`（`teams.goalMatrices` 讀 store、`teams.setGoalMatrix` 回 `not_implemented`）、`tests/{team,teams,role_teams,team_dispatch,team_dispatch_routing,team_dispatch_lead}.rs`、兩個 clippy、`gen-check`、`tsc`、biome、vitest。

每個階段：模擬環境全過 → 擁有者同意後 Demo／Demo1 實測（不用真實帳號跑腳本）→ 測試版。

## 分工（第 1 階段，檔案所有權）

都從 `feat/dispatch-v4` 各開 worktree 與自己的 `CARGO_TARGET_DIR`（在 /Volumes/Data），WIP commit，不用 `git stash`；`CARGO_BUILD_JOBS=4`、`vitest --maxWorkers=4`；只用 PID 結束程序。

| 部分 | 只有它改的檔案 |
|---|---|
| **A** 排程與遞補 | `crates/cm-daemon/src/team/dispatch/**`（`route_tasks`、`reroute_team`、`place_task`、計分、借調、重新遞補、額度估計、理由；`keep_dispatch`／`recall_dispatch` 已寫好）、`crates/cm-daemon/src/team/scheduler/**`、`team/orders/**`（`to_role`、`reassign_to`、`team.update` 的 `work`）、`team/finish.rs`、`team/lifecycle.rs`、`team/quota/**`、`team/board.rs`、`team/roles/{workers,switch,place}.rs`、`team/handover.rs`、`team/note.rs` 與 `team/note/*.rs`、`crates/cm-daemon/tests/team_dispatch_routing.rs` |
| **B** 監工、建議卡、能力檔案 | `crates/cm-daemon/src/team/roles/{create,lead_schema,lead_orders,lead_roles,lead_tools,lead_tests,members_tests,duty}.rs`、`team/tools_args.rs`、`team/tools_view.rs`、`team/tools_schema.rs`、`team/tools_orders.rs`、`team/tools_read.rs`、`team/prompt.rs`、`team/checks/settings.rs`、`crates/cm-daemon/src/lead/prompt.rs`、`crates/cm-daemon/src/teams/{dispatch,profiles,handlers,convert,validate}.rs`（`teams.profiles` 事件：帳號或 agent 新增、移除、改名、改模型、改 `buildPlace` 時也要送，`profiles.rs` 跟著事件匯流排）、`crates/cm-daemon/tests/team_dispatch.rs`、`crates/cm-daemon/tests/team_dispatch_lead.rs`（新） |
| **C** 介面 | `apps/desktop/src/features/teams/**`、`apps/desktop/src/features/team/**`、`apps/desktop/src/ipc/mock/teams/**`、`apps/desktop/src/ipc/mock/{team,teamOrders,teamOrderSamples,teamSamples,index}.ts`、`apps/desktop/src/ipc/{teamsQueries,teamsEvents,queryKeys,events}.ts`、`apps/desktop/src/i18n/locales/*/{teams,teamsSettings,teamOrders}.json`、新的 `locales/*/teamsDispatch.json` 與 `src/i18n/resources.ts` |

- **合約檔**（只有主代理改；要改就找它，改完跑 `LC_ALL=en_US.UTF-8 just gen` 並通知大家）：`crates/cm-proto/src/{teams,teams_dispatch,teams_profiles,teams_suggestions,teams_work,teams_goals,team_orders,team_quota,team_checks,team,method,event,lib}.rs`、`crates/cm-proto/tests/{ts_export,dispatch_defaults}.rs` 與 fixture、`crates/cm-store/**`、`crates/cm-daemon/src/dispatch.rs`、`apps/desktop/src/gen/proto/**`、`apps/desktop/src/ipc/{methods,types}.ts`、`apps/desktop/src-tauri/src/link/forward.rs`、本文件與 `docs/{data-model,protocol,role-teams}.md` 的調度段落。
- A 與 B 的介面：B 在 `create_role_tasks` 呼叫 A 的 `Team::route_tasks`（簽名已定），把 `Routed` 寫進 `place.placement`、`place.work`，呼叫 `keep_dispatch`；`NeedsOwner` 時呼叫 `teams::dispatch::suggest(&self.store, &self.events, team, goal, kind, jobs, action)`（已寫好，`Team` 自己就有這兩個）並把卡片 id 寫進 `placement.suggestion`。A 的重新遞補也走這兩個函式，之後呼叫 B 的 `settle`。B 套用建議卡後呼叫 A 提供的 `Team::reroute_team(team)`（A 新增，`pub(crate)`；`daemon.team` 拿得到）。計分用的能力檔案：A 用 `teams::profiles::read(store)` 取擁有者設定與成員事實，再呼叫 `teams::profiles::effective(facts, model, custom)`；B 不改這兩個簽名。
- 每個部分做完：自己的 `cargo clippy -p cm-daemon --all-targets --features fake -- -D warnings`、相關測試；碰到協定的，再跑 `cargo clippy -p cm-desktop --all-targets -- -D warnings` 與 xwin 的 cm-daemon、cm-desktop clippy。
- 最後一個做完的部分刪掉 `not_implemented` 的回答與 `#[allow(dead_code, reason = …)]`。
- 既有的 Windows `--all-targets` clippy 在基底就有錯（`team/roles/{choice_tests,members_tests,git_account}.rs` 引用只在 unix 編譯的測試模組）；新的團隊測試模組請用 `#[cfg(all(test, unix))]`（`team/dispatch/mod.rs` 已照做），順手修掉這三處的人在回報裡說明。

## 分工（第 2 階段，檔案所有權）

規則同第 1 階段（各自的 worktree 與 `CARGO_TARGET_DIR`，WIP commit、不用 `git stash`、只用 PID 結束程序、`CARGO_BUILD_JOBS=4`、`vitest --maxWorkers=4`），都從 `feat/dispatch-v4-p2` 開分支。新的團隊測試模組用 `#[cfg(all(test, unix))]`。

| 部分 | 只有它改的檔案 |
|---|---|
| **A2** 整合分支、合併佇列、整合任務、總驗收、落地 | `crates/cm-daemon/src/team/integration/**`（`Integrations`、`enqueue_merge`、`integration_reported` 合約已放空殼；`goal_base`、佇列、merge-tree、同步、檢查 worktree、總驗收、恢復）、`crates/cm-daemon/src/teams/integration.rs`（`landGoal`、`retryMerge`；`integrations` 與轉換已寫）、`team/git.rs`、`team/git_worktrees.rs`、`team/git_aside.rs`（新的 git 指令、帶身分的環境變數）、`team/account.rs` 與 `team/agents/run.rs`（任務的起點）、`team/worktrees.rs`、`team/worktree_line.rs`、`team/clean.rs`（檢查 worktree 的清理）、`team/roles/git_account.rs`（目標層級的挑法）、`team/lifecycle.rs`（啟動恢復；`recall_links` 已接）、`crates/cm-daemon/tests/team_integration.rs` |
| **B2** 範圍鎖、交叉審查、升級、驗收清單、監工與成員的工具和說明 | 新的 `team/areas.rs`、`team/review/**`、`team/escalation.rs`；`team/spawn.rs`（`SpawnAsk`、`spawn_task` 合約已放空殼）、`team/checks/**`（清單、平台；`run_site_checks` 空殼在 `sites.rs`）、`team/scheduler/**`（範圍鎖、依賴等合併、升級的換人順序、`continues`）、`team/dispatch/**`、`team/orders/**`（`accept` 後呼叫 `enqueue_merge`、退回計數、`by: reviewer`）、`team/finish.rs`（呼叫 `integration_reported`、交叉審查、升級）、`team/notify/task_tools.rs`（`review_verdict`）、`team/roles/{create*,lead_*,duty,handlers,checkpoint}.rs`、`team/tools_*.rs`、`team/prompt.rs`、`team/handover.rs`、`team/note.rs` 與 `team/note/*.rs`、`crates/cm-daemon/src/lead/{prompt,news}.rs`、`crates/cm-daemon/src/teams/{checks,validate,dispatch,dispatch_apply,profiles,handlers,convert}.rs`、`crates/cm-daemon/tests/team_dispatch_lead.rs`、新的 `tests/team_review.rs` |
| **C2** 介面 | 同第 1 階段的 C：`apps/desktop/src/features/{teams,team}/**`、`src/ipc/mock/teams/**`、`src/ipc/mock/{team,teamOrders,teamOrderSamples,teamSamples,teamOrderTools,index}.ts`、`src/ipc/{teamsQueries,teamsEvents,queryKeys,events}.ts`、`src/i18n/locales/*/{teams,teamsSettings,teamOrders,teamsDispatch,teamNotify}.json`、新的 `locales/*/teamsIntegration.json` 與 `src/i18n/resources.ts` |

- **合約檔**（只有主代理改；要改找它，改完跑 `LC_ALL=en_US.UTF-8 just gen` 並通知大家）：第 1 階段那些，加上 `crates/cm-proto/src/{teams_integration,teams_review}.rs` 與它們的測試、`crates/cm-daemon/src/team/{links,mod}.rs`（`team/mod.rs` 的欄位與 `mod` 已放好；要加欄位找主代理）。
- **A2 呼叫 B2 的**（簽名固定，合約已放空殼，B2 換成實作）：
  - `Team::spawn_task(self: &Arc<Self>, ask: SpawnAsk) -> Result<TeamJob, String>`（`team/spawn.rs`）：整合任務與除錯任務。合併前它回 `Err`，A2 照「建不起來」那條路走。
  - `Team::run_site_checks(&self, site: &CheckSite, when: TeamCheckWhen, stop: &CancellationToken) -> Vec<TeamCheckResult>`（`team/checks/sites.rs`）：合併後驗收與總驗收。合併前回空（＝沒有驗收）。
  - 既有的 `Team::accept(self: &Arc<Self>, id, note, by)`、`Team::send_back(self: &Arc<Self>, id, feedback, by)`（`orders/review.rs`）：A2 自動驗收或送回整合任務，`by: TeamSpeaker::Check`。B2 不改這兩個簽名。
- **B2 呼叫 A2 的**（合約已放空殼，A2 換成實作）：
  - `Team::enqueue_merge(self: &Arc<Self>, id: &str)`（`team/integration/mod.rs`）：每次 `accept` 成功之後，不論誰驗收。
  - `Team::integration_reported(self: &Arc<Self>, id: &str) -> bool`：`finish` 告訴監工任務待驗收之前；回 `true` 時 A2 接手，不通知監工。
- **共用、已寫好**：`Team::keep_links(&self, id: &str) -> bool`（改了 `review`／`reviews`／`escalation`／`integrates` 的人呼叫）、`Team::recall_links`（啟動時，已接在 `recover`）；`place.flow.merge` 只有 A2 寫，B2 只讀（`TeamMergeState::is_pending`／`is_blocking`）；A2 的消息用既有的 `self.notify(id, TeamNotificationKind::Integration, text)`；`teams::integration::{integration_view, item_view, stored_integration, stored_item, announce}`；`teams::checks::{check_def_view, stored_check_def, project_views}`。
- **C2 只靠協定**：mock 依本文的規則回答，不需要等 A2／B2。
- 每個部分做完：自己的 `cargo clippy -p cm-daemon --all-targets --features fake -- -D warnings` 與相關測試；碰到協定的，再跑 `cargo clippy -p cm-desktop --all-targets -- -D warnings` 與 xwin 的 cm-daemon、cm-desktop clippy。最後一個做完的部分刪掉 `not_implemented` 的回答與合約的 `#[allow(dead_code, reason = …)]`。

## 分工（第 3 階段，檔案所有權）

規則同前兩個階段（各自的 worktree 與 `CARGO_TARGET_DIR`，WIP commit、不用 `git stash`、只用 PID 結束程序、`CARGO_BUILD_JOBS=4`、`vitest --maxWorkers=4`）。三個部分都從合併了第 2 階段與本合約的 `feat/dispatch-v4` 開分支；第 2 階段的檔案這時已沒有人在改，下表重新分配。新的團隊測試模組用 `#[cfg(all(test, unix))]`。

| 部分 | 只有它改的檔案 |
|---|---|
| **A3** 平台、成績、預算、計分 | `crates/cm-daemon/src/team/dispatch/**`、`team/scheduler/**`、`team/outcomes.rs`（可改成資料夾）、`team/budget.rs`、`team/orders/**`（驗收後記成績）、`team/escalation.rs`（第 2／3 級記成績）、`team/finish.rs`、`team/lifecycle.rs`（執行結束加帳、啟動重算）、`team/handover.rs`、`team/quota/**`、`team/board.rs`、`team/roles/{workers,switch,place}.rs`、`crates/cm-daemon/src/teams/{outcomes,profiles,budgets}.rs`、`crates/cm-daemon/tests/{team_learning,team_dispatch_routing}.rs` |
| **B3** 驗收矩陣、監工與成員 | `crates/cm-daemon/src/team/matrix.rs`（可改成資料夾）、`team/integration/**`（總驗收那一步改呼叫 `final_checks`、`-host` worktree、除錯任務與消息）、`team/checks/**`（在指定平台跑一個驗收）、`team/spawn.rs`、`team/git.rs`、`team/git_worktrees.rs`、`team/clean.rs`（`-host` worktree 的建立與清理）、`team/review/**`、`team/roles/{create*,lead_*,duty,handlers,checkpoint}.rs`、`team/tools_*.rs`、`team/prompt.rs`、`crates/cm-daemon/src/lead/{prompt,news}.rs`、`crates/cm-daemon/src/teams/{matrix,checks,integration,dispatch,dispatch_apply,handlers,convert,validate}.rs`、`crates/cm-daemon/tests/{team_matrix,team_dispatch_lead,team_integration,team_review}.rs` |
| **C3** 介面 | 同第 2 階段的 C2：`apps/desktop/src/features/{teams,team}/**`、`src/ipc/mock/teams/**`、`src/ipc/mock/{team,teamOrders,teamOrderSamples,teamSamples,teamOrderTools,index}.ts`、`src/ipc/{teamsQueries,teamsEvents,queryKeys,events}.ts`、`src/i18n/locales/*/{teams,teamsSettings,teamOrders,teamsDispatch,teamNotify,teamsIntegration}.json`、新的 `locales/*/teamsLearning.json` 與 `src/i18n/resources.ts` |

- **合約檔**（只有主代理改；要改找它，改完跑 `LC_ALL=en_US.UTF-8 just gen` 並通知大家）：前兩個階段那些，加上 `crates/cm-proto/src/{teams_matrix,teams_outcomes}.rs`、`crates/cm-daemon/src/team/mod.rs`。
- **B3 呼叫 A3 的**（簽名固定，合約已放空殼，A3 換成實作）：
  - `Team::goal_task_refusal(&self, team: &cm_proto::Team, goal: &str, adding: usize) -> Option<String>`（`team/budget.rs`）：`create_tasks`、`delegate` 在遞補之後、建立之前，`adding` 是真的會建立的任務數；`Some` 就整批回絕，原文給監工。
- **A3 自己的入口**（合約已放空殼）：`Team::credit_outcome(&self, id: &str, credit: Credit)`（`team/outcomes.rs`）；`team::budget::local_day(now, zone) -> (Timestamp, Timestamp)`（已寫好）。
- **B3 自己的入口**（合約已放空殼）：`Team::final_checks(&self, site: &CheckSite, goal: &str, stop: &CancellationToken) -> FinalRun`（`team/matrix.rs`，空殼照第 2 階段跑 `run_site_checks(site, Final, stop)`）。
- **共用、已寫好**：`teams::matrix::{checked_cells, runnable_platforms, served_platforms, matrix_view, stored_cells, stored_result, announce, CellRefusal::api_error}`；`teams::outcomes::{Record, read, stat_view, STRONG, NOT_STRONG}`（A3 計分用 `Record::capability`／`is_capable`，B3 的 `roles` 工具用 `read`）；`teams::budgets::{check, apply}`（`teams.setDispatchPolicy` 已接）；store 的 `add_team_outcome`、`team_outcomes`、`decay_outcome`、`team_history_since`、`team_goal_task_count`、`set_team_goal_matrix`、`save_team_matrix_results`、`team_goal_matrix(es)`。
- **C3 只靠協定**：mock 依本文的規則回答，不需要等 A3／B3。
- 每個部分做完：自己的 `cargo clippy -p cm-daemon --all-targets --features fake -- -D warnings` 與相關測試；碰到協定的，再跑 `cargo clippy -p cm-desktop --all-targets -- -D warnings` 與 xwin 的 cm-daemon、cm-desktop clippy。最後一個做完的部分刪掉 `not_implemented` 的回答與合約的 `#[allow(dead_code, reason = …)]`。

## 第 1 階段實作備註

和上文不同、或上文沒寫到的做法（A、B 實作時決定，主代理同意）：

- **改派計時跟著任務**，不是跟著（團隊, 角色）：「沒有合適的成員」要看每個任務自己的 `engine`、`eligibility`，同一個角色裡的任務可能一個符合、一個不符合。任務換了角色就重新計時。
- **何時出「允許借調」的卡**：卡片找不到擅長這類工作的人選時就出（照字面「只能給 `openLineup`」時才出，永遠不會成立）。
- **借調**：同一批任務裡，每位成員最多被借一次。
- **`teams.placeTask`**：給成員但不釘選時，那位成員必須現在就能接（同 `team.reassign {to}`）；釘選時則等它。取消釘選時，有種類的任務照種類重新遞補，沒有種類的留在原角色。擁有者可以把任務放進沒有成員的角色：任務會等、不會被改派。
- **`team.update` 改了種類或引擎**：原本指名角色、或合約前建立的任務，先試指名的角色；其他照種類遞補。`team.update` 的描述與監工工具走同一套檢查（`work::checked`、`allowed_checks`）。
- **等能做的成員**：20 分鐘從團隊低於 `maxRunning` 時才起算；擁有者指定（沒釘選）的成員不等。`delegate` 沒寫角色時，用第一個有這位成員的非監工角色。
- **等待原因**：角色沒有成員的任務改等 `role_empty`（以前是 `no_eligible_worker`）。
- **即時動態** 多一種 `unpinned {worker}`（釘選的成員離開角色）。
- **監工工具的回答**：`number` 是任務編號文字（只給監工引用，介面與監工都不對人顯示編號）；`teams.createTasks` 的錯誤開頭改成和工具一樣的「task #1:」；「沒有種類也沒有角色」回 "give the task a kind, or name the role it goes to (role)"。
- **`update_task`**：把給的欄位併進任務原有的描述再整份交給 `work`；空清單清掉範圍或驗收；只給 `risk` 也可以。
- **能力檔案事件**：清單真的變了才送（例如 Codex 換模型而檔案不變就不送）。
- **監工說明的角色清單** 保留監工那一列（「you, the lead」）。
- **套用卡片**：`addMember` 時成員已在角色裡算成功；`addRole` 時角色已存在就只加人；`openLineup` 只記成已套用。`settle` 把已完成、失敗、取消的任務也當成「已不在」。
- **整理卡片**：任務取消、刪除、結束一輪時都呼叫 `settle`。
- **成員不再合適而換人**：交接原因留空（「交給下一位」），合約裡沒有更貼切的原因。
- **審查後的決定（2026-11-28）**：
  - 有種類的任務：有空的成員裡，有能做的就交給分數最高、能做的那位；只有能做的人都在忙時才等（最多 20 分鐘，`small` 不等），之後給有空的最高分成員。
  - 釘選的成員離開角色：拿掉釘選，`step` 回到自動（`role`），之後照一般的 10 分鐘改派。
  - 借調看「有空」時，排隊中、已安排給這位成員的借來任務也算進負載。
  - 團隊有任務結束或空出位置、而且有等擁有者的任務時，重新遞補一次（合併觸發）。
  - 借來的任務排了 30 分鐘還沒開始，就從第 1 步重新遞補（計時只在記憶體）。
  - 到了 `maxRunning`：緊急任務可以讓團隊裡優先順序最低、正在跑的任務暫停（先挑借來的），總數仍不超過上限。
  - 監工或擁有者用 `team.update {role}`、`team.reassign` 搬動等擁有者或借來的任務：改成指名那個角色（`reassign` 另帶成員、不釘選），清掉建議卡並整理。
  - 監工自己做：小任務必須明寫 `estimate_minutes`（RECIPE 要求）；同一批裡依賴其他任務的，回答帶 `after`，等那些任務驗收後再做。
  - 任務併進 7 天內被忽略的卡時，回答說使用者先前沒有採用、任務會等到團隊有變，不要再問。
  - 一張卡併進不同種類的任務時，卡片的 `kind` 清空（卡片講的是動作）。

## 預設決定（照建議實作，擁有者可推翻）

2026-11-28 擁有者外出前交代三個階段連續做完，以下各點照建議實作；都是預設值或內部做法，擁有者回來要改時不需要搬資料。

1. **帳號預設模型不明時算哪一類**：建議算 Opus（多數帳號是 Max，Claude Code 預設用 Opus）；之後由實際執行回報的模型更正。另一個選擇是 Sonnet（成本中等、比較保守）。
2. **成本偏好放第 1 階段**：設計稿的階段表放在第 3 階段；建議第 1 階段就做，因為「簡單工作給 Gemini」靠的就是成本分數。
3. **最適合的人在忙時要不要等**：建議非 `small` 的任務最多等 20 分鐘再交給有空的次佳者；另一個選擇是永遠不等（產出快、但演算法常落到 Claude）。
4. **風險分三級**：建議沿用 `TeamRisk` 加 `low`／`medium`，`normal` 當「沒說」；監工自己做必須明說 `low`。
5. **整合分支合到工作分支**：建議只有擁有者按；另一個選擇是讓監工在擁有者允許時自己合。
6. **改派的 10 分鐘計時**：建議只放記憶體，daemon 重啟就重新計時（保守）；要跨重啟就得多存一欄。
7. **等擁有者的任務放哪**：合約讓它停在建議卡要補人的角色（每個團隊任務都有角色，既有程式不用改），角色還不存在時看板放「待安排」；另一個選擇是 `place.role` 留空，但要改遍「有角色＝團隊任務」的判斷，不建議。
8. **擁有者按「先不要」之後**：建議任務繼續等、同樣的事不再問、監工不另外收到通知；另一個選擇是把任務取消並通知監工重新規劃。
9. **借調範圍**：建議只在同一個團隊裡借；跨團隊借會讓擁有者難以預料。
10. **交叉審查與「沒說」的風險**：建議 `normal` 不審（大型才審），避免舊工具派的任務成本加倍。
11. **相近種類**：建議用程式裡的固定表；不開放擁有者編輯，第 3 階段的成績會自己修正。

第 2 階段的合約（2026-11-28）另外決定，同樣照建議實作、擁有者可推翻：

12. **監工自己做的小事放哪裡**：建議照第 1 階段在目標資料夾（工作分支）提交，由整合分支的同步帶進去；整合分支用 `git merge-tree` 合併、只屬於 Claude Manager，不會撞到監工正在寫的檔案。另一個選擇是原稿的「在整合 worktree 裡做」，但要讓合併和監工互鎖，監工打字到一半時合併就得停。
13. **衝突時其他任務還合不合**：建議整條整合分支等那個整合任務（一次一件，結果可預期，整合任務的起點不會過期）；另一個選擇是其他任務照常合併、整合任務被驗收時再合一次，比較快但可能一再衝突。
14. **整合任務誰驗收**：建議 Claude Manager 確認「原任務的 commit 已包含、沒有衝突標記、驗收指令通過」後自動驗收；另一個選擇是像一般任務交給監工，每次衝突多叫醒監工一次、整條佇列也多等。
15. **落地**：建議任何狀態都能按（`passed` 以外先確認一句），而且落地後不另外叫醒監工；另一個選擇是只有 `passed` 才能按。
16. **範圍比對**：建議不分大小寫、不同目標之間也互鎖（寧可多等）；另一個選擇是區分大小寫、只鎖同一個目標。
17. **各種上限**：建議用固定值（審查 3 輪、同一位成員退回 2 次升級、每個衝突 3 個整合任務、總驗收連續 3 次）；之後要擁有者能改，再加進團隊檔案 ›「調度」。

第 3 階段的合約（2026-11-28）另外決定，同樣照建議實作、擁有者可推翻：

18. **驗收矩陣放哪**：建議獨立的 `teams.goalMatrices`、`teams.goalMatrix` 事件與自己的表（同第 2 階段的整合）；草稿的 `TeamGoal.matrix` 要監工模組每次組目標時多讀一次，而且目標的整列寫入會蓋掉同時設的矩陣。
19. **這台電腦的格子在哪個 worktree 跑**：建議另開 `cm-goal-<goal>-host`，兩個平台的建置產物（`node_modules`、`target/`）各放各的；另一個選擇是和 Linux 共用同一個，省一份磁碟，但每次都要整個重建，原生套件還會裝錯平台。
20. **矩陣與專案的總驗收**：建議矩陣只能加——專案清單裡 `final` 的驗收沒被格子用到的照跑；另一個選擇是矩陣完全取代，監工就能拿掉擁有者設的總驗收。
21. **哪些結果算進成績**：建議只看驗收與第 2／3 級升級（工作品質）；草稿也把 `failures` 換人算成失敗，但那多半是網路或 Linux 的問題，和這類工作做得好不好無關。
22. **一格沒過時其他格要不要跑**：建議每格都跑，表格一次看到每個平台、每個平台各出一個除錯任務、可以同時修；另一個選擇是第一個沒過就停（第 2 階段的做法，省時間）。
23. **每天時數用完時擋什麼**：建議團隊所有任務都不開始新的執行（包括修改與緊急的），正在跑的跑完；上限就是上限，擁有者隨時可以在 App 提高。另一個選擇是只擋還沒開始過的任務。
24. **時數用完要不要叫醒監工**：建議不叫醒（它做不了什麼，App 已顯示，使用者問進度時它從任務的等待原因知道）；另一個選擇是叫醒一次讓它主動告訴使用者。
25. **目標的任務數算哪些**：建議只算監工與擁有者派的，Claude Manager 自己派的整合、審查、除錯任務不算也不擋（否則上限會卡住合併佇列）；另一個選擇是全部都算。
