# 分享頁

帳號 Linux 裡的 Claude 可以把做好的靜態網頁（一個 HTML 檔，或有 `index.html` 和它的檔案的資料夾）發布成公開連結 `https://cmc.moe/<slug>`，給使用者打開或傳給別人：示範、報告、原型、圖表。發布用內建的 MCP 伺服器 `cm-pages`，不經使用者確認（擁有者的決定）；App 的設定 › 分享連結列出所有頁面，可以停用、改期限、刪除。伺服器端（上傳、檢查、在沙箱裡提供頁面、管理後台）見後台 repo 的 `docs/api.md` §1.8、§4.17 與 `docs/design.md` §13；這份文件說明 daemon（`crates/cm-daemon/src/share_pages/`）。MCP 的部分見 [mcp.md](mcp.md)〈內建的 `cm-pages`〉，安全取捨見 [security.md](security.md)〈2026-11-20 分享頁〉。

## 流程

1. Claude 呼叫 `publish_page`：daemon 檢查參數 → 這個帳號沒有關閉工具、有人登入 Claude Manager（記下是哪位使用者）。
2. 等輪次：每個帳號同時只有一個頁面在讀檔、打包與上傳，全部帳號合計 2 個（`share_pages/slots.rs`）。最多等 20 秒，等不到就回答 Claude「another page is being published; try again in a moment」，不會一直排隊。拿到輪次後再檢查一次：工具沒有被關閉、仍有人登入，而且是同一位使用者（比對使用者 id），否則拒絕。
3. 讀檔：在帳號的 Linux 裡執行讀檔程式（見下方〈從 Linux 讀什麼〉）；或直接用 Claude 給的 `html`。
4. 檢查與打包：每個檔案依伺服器的規則檢查（名稱、類型、大小、內容），不合就拒絕，**什麼都不上傳**；合格的打包成 zip（排序、文字以 deflate、已壓縮的媒體原樣存入），算出 SHA-256。打包在另一條執行緒上進行，輪次跟著它，所以 Claude 取消呼叫時打包仍算在上限內，做完才讓出。
5. 送出前再檢查一次開關、登入與同一位使用者，不合就拒絕、什麼都不送。
6. 上傳：以登入的人經帳號伺服器 client 宣告上傳 `POST /v1/pages/uploads {size, sha256}`，分段送出 `PUT …/content?offset=N`（每段 2 MiB，伺服器允許 4 MiB），再 `POST /v1/pages {uploadId, title, expiresAt, account: {id, name}}` 建立頁面。`account` 是發布的帳號（App 自己的 id 與名稱）；名稱先去掉伺服器不接受的字元（同 `title`）、去頭尾空白、截到 64 字，什麼都不剩就不帶 `account`，名稱不會讓發布失敗。
7. 成功後 daemon 發 `sharePage.changed`，回答 Claude 連結與一句要轉告使用者的話。開始上傳後，即使 Claude 取消這次呼叫也會做完並通知（輪次留到做完）。

`update_page` 換內容時一樣等輪次、再檢查、讀檔、檢查、上傳，再 `PATCH /v1/pages/{id}` 換掉全部檔案（連結不變）；只改標題或期限時不上傳、不用等輪次。`set_page_enabled`、`delete_page` 與 App 的 `sharePage.*` 直接呼叫伺服器。每次成功的變更（MCP 或 App）都發 `sharePage.changed`，App 收到後重新讀清單。

## 工具

工具說明要 Claude：使用者想要可分享的網頁、示範、報告或原型連結時使用；**有連結的任何人都能打開**，頁面裡絕不能放密碼、權杖、金鑰、私人對話或個資；頁面在沙箱裡執行，腳本只能載入頁面自己的檔案與 cdnjs.cloudflare.com、cdn.jsdelivr.net、unpkg.com（樣式與字型另可用 Google Fonts），不能把資料送到別的網站，所以頁面需要的資料要包進頁面的檔案、檔案之間用相對連結；資料夾裡每個檔案都會公開，所以只給頁面自己的資料夾（例如建置輸出），絕不給專案根目錄或家目錄；只有使用者要求時才設期限，預設永久；發布後把連結給使用者；`update_page` 只有使用者要求時才換內容或改期限；只有使用者要求時才刪除。

| 工具 | 參數 | 回答 |
|---|---|---|
| `publish_page` | `{title, path? \| html?, expires_in_hours? \| expires_at?}` | `{id, url, title, status, enabled, locked, expires_at, created_at, updated_at, files, bytes, account, message, skipped?}` |
| `update_page` | `{page, title?, path? \| html?, expires_in_hours? \| expires_at? \| never_expires?}`，至少改一項 | 同上，`message` 說明改了什麼 |
| `list_pages` | `{}` | `{pages: [同上], usage: {pages, max_pages, bytes, quota_bytes}, message}`：使用者所有帳號發布的頁面，最新變更在前 |
| `set_page_enabled` | `{page, enabled}` | 同 `publish_page`；停用後訪客看到「這個頁面已停用」，頁面保留 |
| `delete_page` | `{page}` | `{deleted, id, url, message}`，無法復原 |

| 欄位 | 規則 |
|---|---|
| `title` | 去頭尾空白後 1–120 字、一行，不能有控制字元、隱形字元或方向符號（U+200B–U+200F、U+2028–U+202E、U+2060–U+2069、U+FEFF，和伺服器完全相同） |
| `path` | Linux 路徑（絕對，或相對於工作階段的資料夾；不展開 `~`；`.`、`..` 依名稱解析），≤ 4096 位元組：`.html`／`.htm` 檔（發布成 `index.html`），或最上層有 `index.html` 的資料夾 |
| `html` | 整份 HTML 文件，≤ 512 KiB；和 `path` 二選一 |
| `expires_in_hours` | 大於 0、最多 87600（10 年），取到整秒，至少 1 分鐘 |
| `expires_at` | RFC 3339、帶時區（例如 `2026-12-01T18:00:00+08:00`），在未來、最多 10 年，取到整秒 |
| `never_expires` | 只有 `update_page`：`true` 改成永久 |
| `page` | 頁面的 id、連結（`https://cmc.moe/k3v9q2m7x1ab`，後面的路徑、查詢與片段不管）或 12 字的 slug；daemon 列出使用者的頁面找到它，找不到就請 Claude 用 `list_pages` |

回答都是一個 JSON 物件，`message` 是一句要告訴使用者的話（例如「Published "…" at https://cmc.moe/… (3 files, 12 KB). Anyone with the link can open it; it does not expire. Give the user the link.」）。拒絕時 `isError`，`error` 說明原因與怎麼辦（見〈錯誤〉）。

## 頁面可以放什麼

規則和伺服器相同（`share_pages/rules.rs`，一處定義；伺服器說了算），上傳前先在 daemon 檢查：

| 項目 | 上限 |
|---|---|
| 一個頁面 | 200 個檔案、解壓縮後合計 20 MiB |
| 一個檔案 | 10 MiB |
| 打包後的 zip | 21 MiB |
| 路徑 | 以 `/` 分隔、≤ 255 字、≤ 8 層；每段 `[A-Za-z0-9][A-Za-z0-9._-]*`、≤ 100 字（所以沒有 `..`、隱藏檔、空白或 ASCII 以外的字元） |
| 重複 | 只差大小寫的兩個路徑，或一個檔案同時是另一個的資料夾（不分大小寫） |
| 入口 | 最上層的 `index.html`（完全相同的小寫名稱） |
| 每位使用者（伺服器） | 100 個頁面、合計 50 MiB（管理員可調整）、每小時 30 次上傳內容 |

允許的副檔名（不分大小寫）：`html htm css js mjs json map txt md csv`（必須是 UTF-8）、`svg`、`png jpg jpeg gif webp avif ico`、`woff woff2 ttf otf`、`mp3 wav ogg mp4 webm`、`wasm`、`glb gltf`。點陣圖、`woff`／`woff2` 與 `wasm` 的開頭必須是它的簽章（WebP 是 `RIFF`……`WEBP`；AVIF 至少 16 位元組，`ftyp` 盒子的主要品牌、或盒子前 256 位元組內的相容品牌是 `avif`／`avis`，和伺服器的檢查完全相同）。

## 從 Linux 讀什麼

在帳號的 Linux 裡以 `/usr/bin/python3 -I -c` 執行一小段程式（daemon 自己的 exec 工作階段，`Launcher::spawn`，不算活動），60 秒上限：

- 給的路徑本身以 `O_NOFOLLOW|O_NONBLOCK` 開啟：是連結 → 拒絕；是一般檔案 → 必須以 `.html`／`.htm` 結尾，當成 `index.html`；是資料夾 → 逐層走。其他（管線、裝置）拒絕。路徑前面的部分由 Linux 自己解析，所以碰不到 Linux 本來看不到的東西（共用資料夾的連結也只在 Linux 裡解析）。
- 走資料夾時只透過資料夾的 fd：`scandir(fd)` 依名稱排序，每一項以 `openat(…, O_NOFOLLOW)` 開啟（資料夾另加 `O_DIRECTORY`，檔案另加 `O_NONBLOCK`），開啟後 `fstat` 確認類型，所以讀的途中被換成連結也不會跟過去。
- 給的資料夾裡（每一層）名稱以 `.` 開頭的項目（`.git`、`.env`、`.DS_Store`…）直接略過，回答裡列出前 10 個（`skipped`）並說明一共略過幾個。只看資料夾裡的項目：給的路徑本身可以是點開頭的資料夾，或位在其中（例如 `/home/me/.cache/site`），照樣讀取。
- 連結 → 拒絕（`… is a symbolic link`）；管線、socket、裝置 → 拒絕；超過 200 個檔案、單一檔案 10 MiB、合計 20 MiB、8 層、看過 4096 個項目（含略過的）→ 停下並拒絕。每個檔案以開啟時的大小為準：先檢查上限，之後最多讀那麼多（讀的途中變大的部分不讀）。
- 輸出是分框的紀錄（標籤、4 位元組長度、內容）。daemon 收的時候：每種紀錄有自己的長度上限（路徑與略過的名稱 4 KiB、檔案內容每段 64 KiB、`K` 4 位元組、`Z` 0），超過就在收內容之前整個拒絕；檔案紀錄先帶大小，daemon 依大小再檢查一次單檔、合計與檔案數的上限，一次配置那麼多記憶體，內容超過宣告的大小就拒絕；路徑超過 255 位元組或不是 UTF-8 直接以名稱不合拒絕；略過的項目只留前 10 個名稱並計數，超過 4096 個就拒絕；從 Linux 來的名稱先截到 512 位元組再轉成文字。結構不對也整個拒絕。

## App 的管理（`sharePage.*`）

| 方法 | 伺服器 | 錯誤 |
|---|---|---|
| `sharePage.list` | `GET /v1/pages` | 未登入 `auth_required`；連不上 `server_unreachable` |
| `sharePage.setEnabled {id, enabled}` | `PATCH {enabled}` | 員工停用的頁面要開啟 → `invalid_request` `reason=locked` |
| `sharePage.setExpiry {id, expiresAt}` | `PATCH {expiresAt}`（`null` = 永久） | 過去或超過 10 年 → `invalid_request` `field=expiresAt`（daemon 先檢查） |
| `sharePage.delete {id}` | `DELETE` | |

`id` 不是 UUID、別人的或不存在的頁面 → `not_found`；`rate_limited`（帶 `retryAfter` 秒）照原樣傳給 App（較舊的伺服器若回 `subscription_expired`，App 收到的是 `internal`）。成功的變更都發 `sharePage.changed`。

## 錯誤

Claude 讀到的拒絕寫明原因與下一步（`share_pages/messages.rs`）；daemon 自己的檢查和伺服器的拒絕寫法相同：

| 情況 | 告訴 Claude |
|---|---|
| 配額（`page_quota_exceeded`） | 使用者的頁面合計最多多少、現在用了多少、這一頁要多少；問使用者要不要刪掉不用的頁面（`list_pages`；`delete_page` 要使用者同意），或把頁面變小 |
| 頁面數（`page_limit_reached`） | 已有幾頁、是上限；問使用者要刪哪些，或用 `update_page` 換掉一頁 |
| 檔案不合規則（本機或 `page_file_rejected`） | 哪個路徑、原因（類型 → 列出允許的類型；名稱 → 命名規則；大小、編碼、內容、連結、重複、入口）與怎麼改 |
| 太大（`page_too_large`） | 依 `unit`：最多 200 個檔案，或合計 20 MiB |
| 每小時上傳次數（`rate_limited`） | 下一次可以上傳的時間（`retryAfter` 最多以一天計）；不要在那之前重試，告訴使用者 |
| 輪次（daemon） | 另一個頁面正在發布，稍後再試（等了 20 秒） |
| 換了人（daemon） | 這段時間有別人在這台電腦登入 Claude Manager，什麼都沒送；告訴使用者 |
| 員工停用（`page_locked`） | 這裡無法再開啟，告訴使用者 |
| 未登入 | 請使用者先登入 Claude Manager |
| 訂閱到期（`subscription_expired`，只有較舊的伺服器會回；保險用） | 發布需要有效的訂閱，告訴使用者 |
| 伺服器空間不足（`disk_space_low`） | 稍後再試，或告訴使用者 |
| 連不上伺服器 | 什麼都沒有改；稍後再試一次，或告訴使用者 |
| 工具被關閉 | 使用者在 Claude Manager 為這個帳號關閉了這個工具 |

上傳中斷時：分段連不上伺服器時重試 3 次（1、2、4 秒）；伺服器說 `offset` 不對時從它收到的位置接著傳；建立頁面時 `incomplete` 從收到的位置補傳、`checksum` 重新宣告一次上傳。被拒絕或放棄的上傳一律通知伺服器刪除（`DELETE /v1/pages/uploads/{id}`），不佔使用者的未完成上傳名額。

## 程式

| 檔案 | 責任 |
|---|---|
| `share_pages/mod.rs` | `SharePages`：開關、登入與同一位使用者的檢查、發布的帳號（名稱依伺服器的規則清理）、`sharePage.changed` |
| `share_pages/slots.rs` | 輪次：每個帳號同時 1 個、全部 2 個頁面在讀檔、打包與上傳（記憶體上限），最多等 20 秒 |
| `share_pages/rules.rs` | 上限、允許的類型、命名與內容檢查（唯一的一份） |
| `share_pages/collect.rs` | Linux 裡的讀檔程式與輸出的解析 |
| `share_pages/pack.rs` | 檢查全部檔案、打包 zip、SHA-256 |
| `share_pages/server.rs` | 伺服器 API（`Server` trait、`AuthServer` 經 `Auth::authed_detailed`）與回應檢查（id 是 UUID、slug、網址） |
| `share_pages/upload.rs` | 分段上傳、續傳、建立或替換內容 |
| `share_pages/request.rs` | 工具參數 |
| `share_pages/flows.rs` | 每個工具做的事與回答 |
| `share_pages/messages.rs` | 給 Claude 的拒絕訊息 |
| `share_pages/tool.rs` | MCP 伺服器 `cm-pages`：工具說明與 schema |
| `share_pages/service.rs` | `sharePage.*` 與錯誤對應 |
| `mcp/builtin_pages.rs` | 目錄裡的條目 |
| `auth/fake/pages.rs`、`page_uploads.rs`、`page_bundle.rs` | 假帳號伺服器的分享頁 API（獨立的 zip 檢查，daemon 的錯誤照樣抓得到） |

## 測試

| 指令 | 內容 |
|---|---|
| `cargo test -p cm-daemon --features fake --lib share_pages` | 命名、類型、大小、UTF-8、簽章（含 AVIF 的最短長度與品牌的位置）、隱形字元與伺服器相同、帳號名稱的清理；輪次（同帳號一次一頁、全部兩頁、等到上限後請 Claude 再試、等的途中讓出就接手、只改標題不用等、讀檔中取消會讓出）；拿到輪次後與送出前再檢查（登出、換人、關閉都不送出，換人時等輪次的呼叫不讀檔）；zip 一次配置、不超過 21 MiB、文字壓縮後還回用不到的空間；`retryAfter` 極大或時間到頭也不出錯；打包（排序、stored／deflate、權限、摘要）與拒絕（入口、類型、重複、檔案兼資料夾、數量、大小）；參數（`path` 與 `html`、`~`、期限的三種寫法與範圍、以 id／slug／連結指定頁面、更新至少一項）；**真的讀檔程式在這台電腦上跑**（`/usr/bin/python3`）：排序、略過點開頭的項目、單一 HTML 變成 `index.html`、非 HTML 檔、不存在、檔案與資料夾連結、給的路徑本身是連結或管線、管線、單檔與合計大小、檔案數、層數、項目數；給的路徑是點開頭的資料夾、略過很多項目時只列 10 個並計數；分框的解析（逐位元組送入、結構錯誤、每種紀錄的長度上限、宣告的大小與一次配置、超過宣告、單檔／合計／檔案數、過長或非 UTF-8 的名稱先截斷再解碼、略過的項目最多 4096 個）；伺服器回應的檢查；上傳（分段、遺失的回應從伺服器的位置續傳、`checksum` 重傳一次、被拒絕時刪除上傳）；錯誤訊息（配額、檔案、頁面數、次數、員工停用、訂閱、空間、單位）；工具說明的必要字句與 schema；`page_locked` 對應 `invalid_request` `reason=locked` |
| `cargo test -p cm-daemon --features fake --lib mcp::pages_tests` | 經 hub 的 `initialize`／`tools/list`／`tools/call`：連結、不允許的類型、不存在都在上傳前被拒絕；發布資料夾（略過 `.env`、帶著帳號）、以連結換成 `html` 並改成永久、以 slug 停用、列出、找不到的頁面、刪除、不存在的工具；登出後與關閉後同一條連線的呼叫被拒，新連線也被拒；預設開啟、列在 `mcp.list`、逐帳號關閉、不合格的資料夾、名稱保留；工作階段設定與 `--allowedTools` 的 `mcp__cm-pages` |
| `cargo test -p cm-daemon --features fake --test share_pages` | 對假伺服器的整個流程（經 `cm_daemon::testing` 呼叫工具，檔案由真的讀檔程式讀取）：發布資料夾（伺服器解開的檔案與內容逐一比對、`.git` 沒送出）與 inline HTML（24 小時期限）；以連結更新內容、標題與期限，再改成永久；列出；停用與開啟；App 的 `sharePage.list`（最新在前、帳號、用量）、`setEnabled`、`setExpiry`（過去的時間 `field=expiresAt`）、`delete`（找不到 `not_found`）；`sharePage.changed`；員工停用後 App 得到 `reason=locked`、Claude 得到說明；刪除；配額與頁面數的拒絕訊息，被拒絕的上傳不留在伺服器；登出後工具與 4 個方法都是 `auth_required` |
| `cargo test -p cm-daemon --features fake --test mcp` | `mcp.list` 列出 `builtin:pages`，`system.reset` 後仍為每個帳號開啟 |
| `TMPDIR=/private/tmp/cmsp/ cargo test -p cm-daemon --features fake --test share_pages_real -- --ignored --nocapture` | 對本機真正的後端（`cmb-server serve`：API 127.0.0.1:58080、頁面 http://localhost:58081、Mailpit 58025）：註冊新使用者、含腳本的資料夾在上傳前被拒、發布示範資料夾（308 到 `/<代碼>/`、沙箱 CSP 沒有 `allow-same-origin`／`allow-forms`、不送 Cookie、JS 的類型、點開頭的檔案不存在）、inline 頁面 24 小時期限、停用後訪客得到 410、App 重新開啟與改成永久、刪除後 404、改標題；示範頁留著給人看 |
| `CM_TEST_EMAIL=<已註冊的 email> … --test share_pages_real publishes_a_demo -- --ignored --nocapture` | 驗收用：以這位使用者登入另一個 daemon，讓 Claude 發布示範頁，再登出；在 App 的「分享連結」可看到 |

## 限制與尚未做的事

- 沒有以真的 Linux VM 與 Claude Code 驗證過；Linux 裡的讀檔程式只在這台 Mac 的 `/usr/bin/python3`（3.9）上跑過，Debian 的 python3 應該相同（只用標準函式庫的 `os.scandir(fd)`、`dir_fd`、`O_NOFOLLOW`）。
- 沒有對真的伺服器（`feat/share-pages`）跑過，只對假伺服器；兩邊依合約與伺服器的 `docs/api.md` §4.17 對齊。
- daemon 不另外限制 Claude 發布的次數，靠伺服器的每小時 30 次與配額。
- 被配額或頁面數拒絕的上傳伺服器會保留 1 小時讓人重試，daemon 不重試、直接刪除；刪掉頁面後請 Claude 再發布一次。
