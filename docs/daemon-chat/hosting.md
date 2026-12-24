# 對話交給背景服務保管（第 1 階段）

目標：結束 App、重新載入頁面時，對話分頁的 `claude` 與橋接照常執行，再開 App 時接回原狀。對話邏輯與狀態仍在 App。第 2 階段把狀態與畫面判讀移進 daemon、讓多個觀看者同看（聊天合約見同目錄 `protocol.md`），第 3 階段讓手機經中繼伺服器接上。這裡定第 1 階段的方法，實作時寫進 `docs/protocol.md`。

路徑縮寫：`cc/`＝`apps/desktop/src/features/claudeChat/`，`term/`＝`apps/desktop/src/features/terminal/`，`shell/`＝`apps/desktop/src-tauri/src/`，`daemon/`＝`crates/cm-daemon/src/`，`proto/`＝`crates/cm-proto/src/`，`guest/`＝`apps/desktop/guest/claude-gui/`。

## 現況

| 情況 | 對話分頁的 `claude` 與橋接 | 依據 |
|---|---|---|
| 開分頁 | 前端先以沒有 tty 的 `terminal.attach` 跑 `python3 -I -c <loader>` 開橋接，送出程式與 `init`（token、外掛檔、`claim`）；等橋接的 `ready` 再以 `--plugin-dir`、`--settings`（`CM_RENDEZVOUS`）開 `claude` 的 PTY。兩條都是 App 自己的串流 | `cc/bridgeSession.ts:105-125,258-290,384-433`、`term/terminalRegistry.ts:317-386` |
| 關分頁 | `forgetChat` 關橋接（移除 worktree 中時留到回答）、關 PTY 串流，daemon 隨即結束程式 | `term/tabActions.ts:38-42`、`term/terminalRegistry.ts:415-426`、`cc/bridgeSession.ts:774-803`、`daemon/streams/attach/relay.rs:95-101` |
| `claude` 自己結束 | 前端關橋接 | `term/terminalRegistry.ts:298-306` |
| 關視窗 | 只是隱藏，照常執行 | `docs/desktop.md:211` |
| 頁面重新載入 | 殼結束這個視窗的所有串流，全部結束 | `shell/shell.rs:136-141`、`shell/streams/mod.rs:119-137` |
| 結束 App（繼續執行） | daemon 與 VM 留著（macOS 關掉 sudden termination），但 App 的連線斷了，daemon 依規則結束每個程式 | `shell/lifecycle.rs:91-101,120-130`、`docs/protocol.md:1121` |
| 全部停止並結束 | `system.shutdown {force}`，所有帳號停止 | `shell/lifecycle.rs:94-97`、`docs/desktop.md:218` |
| App 更新 | 換檔前一定先停止所有帳號與 daemon（macOS：在執行中的 daemon 底下換 App 會失去鑰匙圈；Windows：安裝程式 `daemon stop --force`）；新 App 換上新 daemon，帳號不自動再開 | `docs/release.md:136,148-150,160`、`docs/desktop.md:36-38` |
| daemon 重啟或當掉 | VM 一起停、不重新接管；helper 的控制通道一斷就停 QEMU | `docs/architecture.md:27,30-33` |
| 帳號停止（手動、閒置、Linux 自己關機） | 工作階段收到 `instance_stopping` 後結束，分頁標成 `endedByStop` | `daemon/instance/actor/mod.rs:329-338`、`daemon/streams/attach/relay.rs:87-93`、`term/terminalRegistry.ts:296-297` |
| 閒置停止 | 有工作階段就不倒數；最後一個結束後 `idleStopMinutes`（預設 30） | `daemon/instance/actor/mod.rs:406-420`、`docs/data-model.md:179,454` |
| Mac 睡眠／喚醒 | 不暫停 VM，計時用單調時鐘、睡眠不算；喚醒後重設 DNS、推時鐘、量代理。工作階段應不受影響（推論，沒有對話分頁的實測） | `docs/instance.md:462-470`、`docs/data-model.md:456-458` |
| 登出、關機 | App 被系統結束＝繼續執行；daemon 也隨之結束，等同 daemon 重啟（推論） | `docs/desktop.md:221` |

- `BackgroundSessions` 只是在畫面外替背景開的分頁量好尺寸再啟動（`term/BackgroundSessions.tsx:10-16,25-33`），`CliSessionsButton` 只列出 Mac 終端機開的工作階段（`term/CliSessionsButton.tsx:17-18`），都不讓任何東西撐過 App 結束。daemon 自己持有的只有團隊任務（stream-json，`proto/team_live.rs:63-65`），對話不能走那條路。
- 都沒存：分頁、對話狀態、草稿、等待中的訊息、子對話待送的回報只在記憶體（`term/terminalStore.ts:135-138,372-376`、`cc/chatStore.ts:110`、`cc/draft/draftStore.ts:1-3`、`cc/queue/waitingQueue.ts:1-4`、`cc/subSession/courier.ts:28-31`）；存下的只有最近資料夾、資料夾偏好與子對話連結（`cc/subSession/subSessionStore.ts:42-46`）。
- 兩個有利的既有性質：外掛等權限回答沒有期限（`guest/plugin/hooks/approvals.ts:29-44`），沒人看時卡片一直等到接回；橋接寫 stdout 會阻塞（`guest/bridge.py:190-196`），沒人讀時外掛的呼叫跟著卡住，所以 daemon 必須一直讀。
- 結論：結束 App 與重新載入可以不中斷；**更新與 daemon 重啟做不到**（VM 一定停），只能事後以 `--resume <id>` 續接。

## 設計

### 擁有權與狀態

- daemon 新增 `chat_host` 模組。每個 Claude 對話分頁一個 `ChatHost`：`id`（daemon 產生；分頁 id 存在 `record`，接回時沿用，以分頁 id 為鍵的 `subSessionStore` 等不必改）、帳號、`cwd`、App 的不透明資料 `record` 與 `revision`、`appVersion`，以及兩個角色各一個保管中的工作階段：`terminal`（`claude` 的 PTY）與 `bridge`（橋接的管線）。`ChatHost` 是程序的容器，不是對話：裡面的 CLI session id 會因 `/clear`、續接而換，第 2 階段的 `ChatRef` 以 session id 為鍵（`protocol.md` 待決定 3），掛在 host 上。
- 啟動方式不變：App 照舊算參數、送橋接程式與 `init`，只在 `terminal.attach` 帶 `host: {id, role}`。daemon 把開好的工作階段交給 host 的保管工作，不再交給 `relay`。
- 和現在唯一的差別：**用戶端斷線＝離開，程式繼續**；結束要送 `close` 或呼叫 `chatHost.end`。`ActivityGuard`、子對話名額（`daemon/streams/attach/mod.rs:46-48`）、帳號停止的 `ending` 都跟著工作階段，不跟著連線。
- 角色狀態 `starting → running → exited | failed`；host 有角色在執行時是 `live`，否則 `ended`（`endedBy`：`exited`、`instance_stopping`、`idle`、`daemon_restarted`、`claude_desktop`）。結束的原因寫進 host 的 `record.json`（`endedBy`），daemon 重新啟動後照說原本的；沒有寫的，就是 daemon 停下時還在執行。`terminal` 結束、又沒有觀看者時，daemon 30 秒後關掉同一 host 的 `bridge`；有觀看者時照舊由 App 決定（worktree 移除要用它）。

### daemon API

一般方法，每一個都要加進 `shell/link/forward.rs` 與 `apps/desktop/src/ipc/methods.ts` 的 `PROTOCOL_METHODS`（`forward.rs` 的測試會比對，`docs/desktop.md:60-63`）：

| 方法 | 參數 → 結果 | 說明 |
|---|---|---|
| `chatHost.list` | `{instance?, after?}` → `ChatHost[]` | App 啟動與重連後先叫：每個角色的狀態、`first`／`next`、尺寸、有沒有觀看者。一次回覆約 8 MiB 為限：執行中的全部在第一次，放不下的已結束對話以回覆裡某個 host 的 `next` 當 `after` 再問（2026-12-23） |
| `chatHost.create` | `{instance, cwd, record}` → `ChatHost` | 開分頁時；檢查資料夾共用與數量上限 |
| `chatHost.update` | `{host, record, revision}` → `ChatHost` | revision 不符回 `conflict`，留給多個觀看者 |
| `chatHost.end` | `{host}` → `()` | 關分頁：結束兩個程式，刪掉紀錄、`record` 與圖片 |
| `chatHost.putImage`／`image`／`dropImage` | 仿 `team.addImage` | 草稿與等待中訊息的相片，跟著 host 保存 |

- 串流方法 `chatHost.attach {host, role, after?}`（串流不經 `forward.rs`，`shell/streams/terminal.rs` 要加一種 `Target`）：先送 `{"replay":{"from","next","snapshot"}}`，接著重播，`{"live":{"next"}}` 之後是即時輸出；其他事件同 `terminal.attach`，但不再送工作階段的 `ready`（前端收到它會重送橋接程式，`cc/bridgeSession.ts:416-420`）。新增 `{"detached":{"reason":"taken_over"|"lagged"}}`（之後關閉）與用戶端的 `{"detach":{}}`。
- 事件：`chatHost.changed`（建立、`record`、角色狀態、觀看者變動）、`chatHost.removed`。名稱避開第 2 階段的 `chat.*`。

### 緩衝與重播

- **終端機**（記憶體）：依序記下「輸出位元組」與「尺寸變更」，位置用累計位元組數。上限 2 MiB；超過時把最舊的項目餵給 `vt100` 的底稿（捲動區 1000 列，含 spike 的 UTF-8 補丁）。重播＝底稿快照（捲動區、畫面、游標、輸入模式：替代畫面、bracketed paste、滑鼠回報）＋紀錄。沒截過時不經 vt100：App 的 xterm 依同樣的位元組與尺寸順序重建，和原本一致；截過時快照有 spike 列的差異（不重排、寬度表）。vt100 沒有整份捲動區的輸出，要逐頁讀出，待實作確認。送出前把資料塊切齊 UTF-8 字元邊界，順便避開 xterm 的切字掉字。
- **橋接**（磁碟，`run/chats/<host>/`，daemon 每次啟動清空，`docs/architecture.md:88`）：以換行切成整行，從 1 起編號；仿團隊即時紀錄分段（`daemon/team/live/store.rs:1-16`、`proto/team_live.rs:22-56`），`bridge.jsonl` 超過 16 MiB 換成 `.old`，約保留 32 MiB。超過 1 MiB 的行換成橋接自己的 `dropped`（`guest/bridge.py:192-193`）；stderr 不進紀錄。`after` 比 `first` 舊時從 `first` 送，並在 `replay.from` 標明。
- **流量控制**：保管工作一直讀兩個程式的輸出，不需要確認（ack）。視窗與殼之間的 `terminal_ack` 照舊，每次接上重新起算（`shell/streams/flow.rs`、`shell/streams/terminal.rs:134`）。有觀看者時終端機輸出排進它的佇列（1 MiB），滿了就暫停讀 PTY，保留「Ctrl+C 後很快看到提示字元」（`docs/desktop.md:170-177`），但最多 5 秒，之後該觀看者收到 `lagged`、以 `after` 重接。橋接從不暫停，觀看者落後超過 4 MiB 同樣 `lagged`。
- **App 的資料**（每個 host 一個 `<資料>/chats/<host>/record.json`，原子替換，每次變動就寫，跨 daemon 重啟保留）：`record` 是 JSON 物件，最多 256 KiB，daemon 不解讀，只驗證大小與深度；帶 `v: 1`，第 2 階段由 daemon 接手其中的 `waiting` 與 `seenSeq`。圖片在 `<資料>/chats/<host>/images/`。

### 尺寸

- 沒有視窗時 PTY 保持最後的尺寸，daemon 記在 host 上。背景開的分頁照舊由 `BackgroundSessions` 量好尺寸再開；App 沒開時不會有新的程式啟動。
- 接上的視窗尺寸不同：先依紀錄裡的尺寸變更重播（前一段寫完才換尺寸），播完依容器 fit 並送 `resize`；CLI 收到 SIGWINCH 自己重畫。

### 多個觀看者

- 第 1 階段每個角色同時只有一位觀看者：新的 `chatHost.attach` 接手，舊的收到 `taken_over`（例如重新載入時舊連線還沒斷）。只接受 `gui` 用戶端；這只是避免意外，`ClientKind` 由用戶端自己宣告（`proto/handshake.rs:23-35`），不是安全邊界。
- 給第 2 階段：觀看者帶 id；多位本機觀看者時輸入依到達順序進同一個佇列，尺寸跟最後打字或調整的那一位，OSC 52 拷貝只給 10 秒內打過字的那一位（現行規則，`docs/protocol.md:1124-1128`）。

### 中斷後怎麼回來

- 能延續：結束 App、重新載入、關視窗、Mac 睡眠（推論）。不能延續：更新、daemon 重啟或當掉、帳號停止、登出與關機。
- 不能延續時只用 CLI 公開的旗標：分頁以 `record` 裡的 CLI session id 走既有的 `reopenChat`（`--resume <id>`；fork 還沒有自己的檔時照舊加 `--fork-session`，`cc/reopenChat.ts:5-27`、`cc/bridgeSession.ts:161-168`）。歷史由橋接讀 CLI 的工作階段檔（現行 `read_session`）；進行中的那一輪中斷、未答的詢問消失，分頁說明原因。
- daemon 啟動時讀 `chats/*/record.json`，每個 host 標成 `ended`（停下時還在執行的是 `daemon_restarted`，先前就結束的照原本的原因）、不開機；App 依此把分頁放回原位（之後怎麼續接見待決定 1）。
- 開啟 host 的 App 版本和現在不同時不接回，改走續接：橋接與外掛協定可能不合（`cc/bridgeSession.ts:295-299`）。更新本來就會讓程式結束，這只是保險。
- 更新前（已決定 1，`apps/desktop/src/features/updates/`）：確認對話框列出進行中的對話並提供「這一輪結束後再更新」，文字與畫面見 `docs/ux/screens.md`「App 更新」。
  - 來源：App 的對話狀態（`cc/tabActivity.ts`，由 host 的橋接紀錄重建），分得出「Claude 工作中」與「在等你回答」。daemon 的 `daemon/chat_host/turns.rs` 只為閒置規則算一個「忙不忙」（含背景任務），沒有放進協定；所以協定與模擬背景服務都沒有改。
  - 只等按下時在工作的那幾輪；一輪中途的提問繼續等，等著送出的訊息送出後的下一輪也算。全部結束 2 秒後沒有新工作才安裝；期間別的對話開始工作就不安裝、改成再問一次。一般最多等 30 分鐘，到了再問；必須更新最多 10 分鐘，到了照樣安裝（提問沒人能答，不擋它）。
  - 安裝前先把草稿與等著送出的訊息寫給 host（`saveHeldChats`，最多等 2 秒），［現在更新］也一樣，更新後才放得回輸入框。
  - 等待只在 App 的記憶體：結束 App、重新載入就取消，不存檔，再開時只顯示「已下載」。App 沒開時沒有東西替它等，也不讓背景服務自己決定更新。

### 上限與清理

- 同時最多 32 個 `live` 的 host（64 個工作階段，同殼的 `MAX_SESSIONS`，`shell/streams/terminal.rs:27`）；已結束的 host 沒有程式、不佔工作階段，不算。圖片每張 8 MiB（`cc/composerFiles.ts:1-2`）、每個 host 32 張且 64 MiB、全部 256 MiB。
- `chatHost.end` 刪掉紀錄與圖片；帳號刪除時刪掉它的 host；`system.reset` 與移除所有資料時刪掉 `chats/`；`ended` 的 host 14 天沒被接上就刪除。帳號停止時工作階段結束、host 留著；閒置見待決定 2。

### 安全

- 誰能接上：和今天能開工作階段的對象相同，`cm.sock` 0600 並檢查 peer uid（`docs/security.md:37`）。接上能看畫面、能打字；同一位使用者的程式本來就能經 `cm.sock` 開新工作階段，沒有新權限。
- 終端機與橋接紀錄含畫面內容（可能有密碼或金鑰）：只在記憶體與 `run/`，不進 log、回報與備份，host 結束即刪。`record` 與圖片是使用者內容，資料夾 0700（Windows 只給使用者的 ACL），不進回報與備份。
- id 一律由 daemon 產生，路徑不取自用戶端；`record` 與圖片有上限並檢查格式（圖片看檔頭，只收 png、jpeg、gif、webp）。不認得、已結束或帳號已刪的 host 一律拒絕；`chatHost.attach` 從不開機。
- 第 3 階段的遠端觀看者：不得使用 `terminal`／`bridge` 這兩個原始角色，只能用第 2 階段的對話層指令；不能貼主機剪貼簿的圖片、不送訊號、收不到 OSC 52。要讓遠端直接打終端機或回答權限詢問，使用者得對每台裝置另外開啟。中繼的單則訊息上限留給第 3 階段實測（`protocol.md` 暫定至少 64 KiB）。

### 給第 2、3 階段

- 兩份紀錄都以位置（offset、`seq`）定址並支援 `after`，第 2 階段 daemon 的 reducer 直接吃橋接紀錄；vt100 底稿就是之後讀畫面的那一個。`record` 的鍵有版本，佇列與 `seenSeq` 之後改由 daemon 管。
- 第 1 階段仍留在 App：參數計算、外掛檔與橋接程式（`cc/guestFiles.ts`）、等待中訊息的送出、子對話的轉送。第 2 階段要先把外掛檔與橋接程式移進 daemon，它才能自己開橋接。

## 前端改動

- **啟動**：連上 daemon 後叫 `chatHost.list`，依 `record` 以原本的分頁 id、順序、父子關係與選取放回分頁（`terminalStore` 仍不存，改由 daemon 重建，`term/terminalStore.ts:135-138` 的說明要改）。`live` 的接回：選取中的先接，其餘在背景依序接（同時最多 4 個），重建期間蓋上「正在接回…」；`ended` 的顯示已結束與［繼續］；其中一句話都沒說過的新對話（`ChatHost.isBlank`）不放回，host 跟著結束。
- **終端機**（`term/terminalRegistry.ts`）：新增接上保管中工作階段的路徑：`terminal.reset()`、重播（遇到尺寸變更先等前面寫完再 `resize`）、`live` 後 fit。關分頁改叫 `chatHost.end`；`reconnectTerminal` 先 `close` 舊的再開新的，仍在同一個 host。
- **對話重建**（`cc/bridgeSession.ts` 加 `cc/rehydrate.ts`）：接上 `bridge` 角色，以 `record.seenSeq` 把重播分兩段：
  - `≤ seenSeq`：只更新狀態（`store.receive` 與純追蹤），不送指令、不交給等待中的請求、不開 `claude`、不開子對話，也不重送橋接程式與 `init`。
  - `> seenSeq`（App 不在時發生的）照即時處理，所以一輪結束後的子對話回報、標題、通知會補上；但 `ready` 遇到 `terminal` 已在執行時只接上，不再啟動。App 當掉時這段可能重做一次（至少一次）。
  - `live` 後重送 `usage`、`list_commands`、`list_models`、`read_modes`、`list_sessions`、標題與 `view`（窗格取自 `record`）。請求 id 加上每次啟動的字首，重播裡的舊回答不會被當成新請求的回答（`cc/bridgeSession.ts:488-519`）。
  - 紀錄被截過（`from > 1`）：照續接的方式先 `read_session` 載入歷史，再只套用最後一個 `turn_end` 之後保留的行，並提示「較早的過程沒有保留」。
- **橋接回報回答**：`guest/bridge.py` 接受回答時送出 `answered {id, decision, label?}`，App 依它把卡片標成已回答（現在只在本機標，`cc/bridgeSession.ts:651-660`），重播才不會讓答過的卡片又變成等待中。未答的子對話請求在重播後放回等待中的卡片，不重跑同意與頻率檢查。
- **寫進 `record`**（`chatHost.update`；停止輸入 1 秒後寫，送出、排隊與結束 App 前立刻寫）：分頁資料（`resume`、`fork`、`newSession`、`mode`、`worktree`、`parent`、標題）、啟動時選的模型與強度、窗格、`seenSeq`、草稿文字、等待中的訊息（文字與圖片 id）、卡片上的選擇（計畫的「核准後」、權限選項的文字）、`pendingRewind`、子對話待送的回報。可以重算的不存：`awaitingTurn` 與交接計時（重建後視為沒在等）、`hasUnseenEnd`（由 `seenSeq` 推算）。送出過的相片預覽（`sentImages`）經橋接既有的 `read_image` 取回。
- **殼**：頁面重新載入與 App 結束時，對保管中的串流只斷線、不送 `close`（現在 `shell/streams/terminal.rs:209` 一律送；`shell/shell.rs:136-141`）。結束對話框的「繼續執行」改說明對話也會繼續（文字寫進 `docs/ux/`）。

## Windows 差異

- daemon 以 `DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP` 啟動，本來就活得比 App 久（`crates/cm-platform/src/windows/spawn.rs:10-17,46`），不需要 macOS 的 sudden termination 處理（`shell/lifecycle.rs:132-133`）。App 自己若在會連帶結束子程序的 job object 裡（某些啟動器），daemon 也會被結束：未驗證。
- 更新由安裝程式停止 daemon，最多等 App 結束 180 秒，之後 helper 重新開啟 App（`docs/release.md:150-152`）；重新開啟的 App 照上面的方式放回分頁。
- 從外部停止 daemon 只有 `TerminateProcess`（`docs/security.md:201`），沒機會在結束時寫檔，所以 `record.json` 每次變動就寫。
- 帶 `fake` 的模擬執行環境只在 Unix（`daemon/runtime/mod.rs:81,230`）：保管的整合測試只在 Mac 跑，Windows 只跑紀錄、快照與 registry 的單元測試和實機清單。
- 資料在 `%LOCALAPPDATA%\dev.zoe.claude-manager\chats\`，以 `own_new_files` 確保擁有者是使用者（`docs/windows/BUILD.md:91-93`）。Windows 睡眠、休眠與 Modern Standby 下工作階段能否延續，文件沒有紀錄，要實機確認。

## 測試

- daemon（`cargo test -p cm-daemon --features fake --test chat_host`；程式直接在 Mac 上跑，同 `crates/cm-daemon/tests/sessions.rs:1-3`；計時用 `tokio::time::pause()`）：
  1. 用戶端斷線後程式繼續（一直寫計數的 `sh` 迴圈）；重接的重播與即時輸出位元組相接、不漏不重。
  2. 尺寸變更依序重播；沒人看時尺寸不變。
  3. 超過 2 MiB 改用快照：重播餵給 vt100 的畫面，和完整輸出餵給 vt100 的畫面相同。
  4. 橋接行紀錄：跨資料塊切開的行完整、編號連續、`after`／`first`、換段、超長行。
  5. 接手與落後：舊觀看者收到 `taken_over`；停住的觀看者收到 `lagged`，寫個不停的程式被擋不超過上限。
  6. 帳號停止：工作階段結束、host 留著、`endedBy` 正確；`ActivityGuard` 與子對話名額在程式結束才放掉。
  7. daemon 重啟（同一個 `CM_HOME`）：`record.json` 讀回、`run/chats` 清空，停下時還在執行的 `daemon_restarted`。
  8. `chatHost.end` 與刪帳號的清理；數量、`record`、圖片上限；revision 衝突；閒置規則。
- 單元：終端機紀錄、vt100 包裝（移植 spike 的切塊與 UTF-8 測試）、行切分、`record.json` 原子寫入。前端（Vitest）：依 `chatHost.list` 還原分頁、`seenSeq` 兩段重播、`ready` 重播只接上、請求 id 字首、截過的紀錄、`record` 寫入時機。橋接：`guest/test_bridge_permission.py` 加 `answered`。
- 模擬 App（`docs/checklists/chat-redesign.md` A）：模擬 daemon 實作 `chatHost.*`，開發用頁面加「模擬重新開啟 App」（丟掉前端狀態、留著模擬 daemon）。重跑 A1 關閉與保留（33–37）、A2 等待中的訊息（52–61）、權限卡與計畫（71–76）、倒回（80–83）、草稿（87–89）、A3 背景任務（119–121）、快速模式與輸出風格（125–129）、分頁上的狀態（133–134），每項中途「重新開啟」一次。
- 真實帳號（同清單 B）：重跑 B1 關閉 worktree 分頁（165–166）、B2（177–179）、B3（183–185）、B4（190–192）、B6（201）、B10（221）、B12（232）、B14；另加：回合中結束 App 再開、權限詢問等著時結束再開、更新後恢復、App 沒開時帳號停止、Mac 睡眠一小時，Windows 全部再做一次。

## 工作分包

| 包 | 負責的檔案 | 內容 | 依賴 |
|---|---|---|---|
| A 協定與殼 | `proto/chat_host.rs`（新）與 `proto/{method.rs, event.rs, stream.rs, lib.rs}`；`crates/cm-client/`；`shell/{link/forward.rs, streams/, commands/streams.rs}`；`apps/desktop/src/ipc/{methods.ts, types.ts, client.ts, tauri/}` | 型別與方法、`chatHost.attach` 用戶端、殼的串流（斷線不送 `close`、`detach`） | 最先：第 1 天交出型別與 `DaemonClient` 介面 |
| B 紀錄與快照 | `daemon/chat_host/{terminal_log.rs, line_log.rs, screen.rs}`（新） | 終端機紀錄、vt100 底稿與快照、UTF-8 切齊、橋接行紀錄與分段；純函式 | 無；`vt100` 由主代理加進 workspace（`docs/conventions.md:86-91`） |
| C 保管與 API | `daemon/chat_host/{mod.rs, host.rs, registry.rs, images.rs, handlers.rs}`（新）；`daemon/{streams/mod.rs, streams/attach/, dispatch.rs, daemon.rs, startup.rs}` 的接線；`crates/cm-daemon/tests/chat_host.rs` | 保管工作、觀看者、上限與清理、registry、方法 | A 的型別；B 的函式簽名先約定 |
| D 前端分頁與終端機 | `term/`、`apps/desktop/src/ipc/mock/` | 依 `chatHost.list` 還原分頁、接上與重播、關分頁、模擬 daemon 與「模擬重新開啟」 | A；先對模擬 daemon 開發 |
| E 前端對話重建 | `cc/`、`guest/bridge.py` 與它的測試 | `rehydrate.ts`、兩段重播、`record` 讀寫、`answered`、請求 id 字首 | D 的 `onReplay`／`onLive` 回呼先約定 |

順序：A 的型別 → B、C、D、E 同時 → 整合 → 清單。`docs/architecture.md` 的資料位置表（`chats/`、`run/chats/`）由主代理更新。

## 已決定（2026-11-21）

下面五項由產品負責人定案；原本的選項留在後面供對照。

1. 更新後：**A**。分頁放回原位，顯示「已中斷」與［繼續］，按了才開機續接；更新對話框列出進行中的對話，並提供「這一輪結束後再更新」。
2. 閒置：`claude` 正在工作，或有未回答的權限詢問、提問、計畫核准時，一律不算閒置，帳號留著。一輪結束後沒有觀看者超過 `idleStopMinutes`，才結束 `claude`（之後可續接），帳號照常閒置停止。例外：插件開著、還歸插件的對話不算閒置（`docs/plugins.md`〈插件開的對話〉）。
3. App 沒開時等待中的訊息：**A**，等 App 再開才送；結束對話框提示「有 N 則訊息等著送出」。
4. 結束 App 的選項：**A**，「繼續執行」＝帳號與對話都留著。
5. 範圍：**A**，只保管 Claude 對話分頁。

## 待決定（原始選項）

1. **更新後對話怎麼回來**（更新一定會停掉 Linux）
   - A. 分頁自動放回，顯示「已中斷」與［繼續］，按了才開機續接。優點：不會一次開好幾台 VM，和「更新後帳號不自動再開」一致。缺點：要多按一次。
   - B. 自動開機並續接所有對話。優點：最接近不中斷。缺點：同時開所有帳號，耗記憶體與 CPU。
   - C. 讓 VM 撐過 daemon 重啟。優點：真正不中斷。缺點：推翻 helper 一斷就停與「不重新接管」的設計，工程大、風險高。
   - **推薦 A**，另在更新對話框列出進行中的對話，提供「這一輪結束後再更新」。
2. **沒人看的對話要不要讓帳號一直開著**
   - A. 照現在算使用中，帳號不會閒置停止，直到關分頁。優點：單純。缺點：忘了的分頁讓 VM 一直跑。
   - B. 沒有觀看者、兩個角色都超過 `idleStopMinutes` 沒有輸出，就結束 `claude`（之後可續接），帳號照常閒置停止。優點：保留閒置停止的用意。缺點：等著回答的詢問會跟著消失。
   - C. 另設「背景對話保留多久」。優點：使用者自己選。缺點：多一個設定要解釋。
   - **推薦 B。**
3. **App 沒開時，等待中的訊息與子對話的回報要不要送出**
   - A. 等 App 再開才送。優點：邏輯全留在 App。缺點：結束 App 前排的訊息要等。
   - B. 第 1 階段就讓 daemon 在一輪結束時送出等待中的文字。優點：符合直覺。缺點：等於提前做一部分第 2 階段。
   - **推薦 A**，結束對話框提示「有 N 則訊息等著送出」。
4. **結束 App 的選項**
   - A. 「繼續執行」改為帳號與對話都留著，選項不變。優點：簡單。缺點：想結束對話要先關分頁或選「全部停止」。
   - B. 加第三個選項「結束對話、保留帳號」。優點：可以只停對話。缺點：對話框變複雜。
   - **推薦 A。**
5. **範圍：只有對話分頁，還是所有分頁**
   - A. 只保管 Claude 對話分頁。優點：範圍小，和第 2、3 階段一致。缺點：Shell 與純終端機分頁結束 App 仍會斷。
   - B. Shell 與純終端機的 Claude 分頁也保管（只有 `terminal` 角色）。優點：行為一致。缺點：要還原的更多；SSH 伺服器分頁走另一條路，仍不包含。
   - **推薦 A**，B 等第 2 階段之後再看。
