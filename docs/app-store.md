# 插件商店（App 這一端）

插件商店在 Claude Manager 的帳號伺服器上。App 的視窗從不直接連商店：`store.*` 與 `plugin.preview` 都由 daemon 以登入的人去取、檢查之後再交給視窗，圖片也一樣。這份文件說明 daemon 的商店客戶端（`crates/cm-daemon/src/app_store/`），型別在 `crates/cm-proto/src/app_store.rs`（`store.*`）與 `crates/cm-proto/src/plugin.rs`（`plugin.*`）。插件怎麼呼叫 daemon、各項能力涵蓋哪些方法，見 [plugins.md](plugins.md)。

`store.*`、`plugin.*` 的方法與事件全部標 `never`：只有 App 自己的視窗與命令列用得到，插件碰不到。

| 檔案 | 內容 |
|---|---|
| `status.rs` | 商店對登入的人開不開 |
| `server.rs` | 以登入的人發請求；商店的拒絕換成 App 的錯誤代碼 |
| `catalog.rs`、`social.rs`、`images.rs` | 目錄與插件頁；評分、留言、按讚、檢舉；圖示、截圖與開發者頭像 |
| `notes.rs` | 一個版本的更新說明（`store.releaseNotes`） |
| `wire.rs` | 把伺服器的回答讀成 App 的型別 |
| `keys.rs` | 商店公鑰 |
| `document.rs` | 簽章文件：套件、停用清單、授權 |
| `package.rs` | 取得、驗證與下載套件 |
| `preview.rs`、`abilities.rs`、`sentences.rs` | 安裝面板與「這個插件會做的事」 |
| `blocklist.rs` | 停用清單 |
| `reports.rs` | 安裝回報 |
| `license.rs` | 授權 |
| `handlers.rs` | `store.*` 與 `plugin.*` 方法 |

## 商店開不開

`store.status` 回 `{open, isAnswered, installable}`，變了就發 `store.changed`。

- `open`：伺服器上一次對這個人的回答（`GET /v1/store/status`）。依伺服器上的使用者 id 記在 `<data>/store/status.json`，重新啟動也沿用。取不到答案時沿用上一次的；沒人登入、或從來沒拿到過答案，就是關著。請求得到 `store_closed` 時也記成關著。
- `isAnswered`：`open` 是伺服器對登入的人答過的話，不是還沒問到時先當成關著；是的時候才帶。沒人登入、從來沒拿到過答案都不帶。第一次答「沒有開放」時 `open` 沒變，也照樣發 `store.changed`。
- 什麼時候問：daemon 啟動時、每 30 分鐘、換人登入時；`store.status` 發現答案超過一分鐘時也在背景再問一次（這次先回手上的答案）。從來沒答過的時候，App 每分鐘看一次，不必等到下一個 30 分鐘。
- 關著的時候，除了這個問題與停用清單，商店的什麼都不取：其他方法直接回 `store_closed`，沒登入回 `auth_required`。
- 商店沒對登入的人開放時，「設定」照樣列出「開發者」與「插件」，裡面寫「應用商店還沒有對你開放」：目前分批開放，他不用做什麼。沒人登入、還沒問到時 `open` 也是關的，所以有 `isAnswered` 才這樣寫（`features/plugins/useIsStoreClosed.ts`）；第一次登入時不會先閃過這一句，問不到伺服器也不會這樣說。商店自己的頁面（裝了插件才進得去）照同一個條件寫；還沒問到時寫「正在載入…」，先列出這台電腦裝的；連問都被拒絕時（視窗顯示另一台電腦）寫原因；和背景服務斷線時沒問到的，每分鐘再問一次。
- `installable`：這個建置有沒有商店公鑰（見〈商店公鑰〉）。沒有時安裝一律回 `unavailable`，商店仍然可以瀏覽。

## 伺服器的回答不可信

插件名稱、介紹、評價、留言都是別人寫的，伺服器也可能出錯或被入侵，所以 `wire.rs` 照這些規則讀：

- 型別不對的項目整個丟掉，清單裡其他項目照常顯示，不會因此出錯；整份回答讀不懂時回 `internal`。
- 名稱、摘要、評價、留言都有長度上限（比商店自己的規則寬），超過就丟掉那一項；去掉會隱藏或反轉文字的字元（控制字元、零寬字元、方向控制字元）。
- 識別碼必須是 UUID，`slug`、版本、`build`、游標、網域都照格式檢查；平均分數必須在 0 到 5 之間，否則當成沒有。
- 圖示與截圖只收商店的圖片路徑（`/v1/store/plugins/{slug}/images/{version}/{build}/{檔案}`，副檔名是 png、svg、jpg、jpeg、webp），別的路徑當成沒有圖。
- 插件頁的文字依要的語言挑；沒有那種語言時繁簡中文互相代替，再來英文，再來任何一種。回答的 `language` 是實際用的語言。
- 開發者另外寫的資料（下面幾項）全部可有可無：舊的伺服器沒有、開發者沒填、型別不對，都當成沒有，不會讓整份回答讀不下去。
  - 維護中的說明：一行，最多 200 字，只在 `maintenance` 為真時留著；目錄的 `maintenanceNote` 與插件頁從 `maintenanceNotes` 挑出的語言都放進 `maintenanceNote`。
  - 截圖說明：`captions` 和 `screenshots` 一一對應，丟掉的截圖連說明一起丟，缺的是 `null`；一行，最多 300 字。
  - 更新說明：`versions[].notes` 與 `/package` 的 `notes`，保留換行，最多 4,000 字，超過就當成沒有。
  - 開發者的 `website`、`support`、`privacy`：只收 `https:`、主機是網域名稱（不收 IP、`localhost`）、沒有帳號密碼、沒有空白或隱藏字元、最多 2,048 位元組的網址，其他的當成沒有。
  - 開發者頭像：只收這位開發者自己的頭像路徑（`/v1/store/publishers/{開發者 id}/avatar/{頭像 id}`），別人的或別的路徑當成沒有。

視窗這一端的規則：一律當純文字顯示；`description` 是 Markdown，渲染時不執行裡面的 HTML、不自動載入遠端圖片，**連結只允許 `https:`**，其他種類的連結（`http:`、`javascript:`、`file:`、相對路徑等）只顯示文字。維護中的說明、截圖說明、更新說明不是 Markdown，保留換行原樣顯示，裡面的網址也不變成連結；開發者的網站、支援頁、隱私權政策再檢查一次是 `https:`，用系統的瀏覽器開。

## 圖片

`store.image {path}` 回 `{dataUrl}`。圖片要登入的權杖才拿得到，所以由 daemon 取：只收上面那種路徑、PNG、SVG、JPEG、WebP，最多 10 MiB，而且檔頭要和副檔名相符。開發者頭像的路徑沒有副檔名，只收檔頭是 WebP 或 JPEG 的。取到的存在 `<cache>/store/images`（以路徑的 SHA-256 命名；路徑含版本，所以同一個路徑的內容不會變），超過 400 張就只留最新的 300 張。SVG 可能帶程式，視窗只能把 `dataUrl` 放進 `<img>`。

## 商店公鑰

商店的套件只用商店公鑰驗，絕不用帳號伺服器的公鑰；停用清單與授權反過來，只用帳號伺服器的公鑰。

| 建置 | 信任的商店公鑰 |
|---|---|
| 沒指定伺服器（`CM_BUILD_SERVER_URL` 沒設） | 開發用商店公鑰：它的私鑰只用在開發者自己電腦上的伺服器 |
| 指定了伺服器 | 只有建置時給的 `CM_BUILD_STORE_KEYS`（和 `CM_BUILD_SERVER_KEYS` 同樣的寫法）；沒給就沒有，`installable` 是 `false` |

- 正式版只內建正式的商店公鑰。為某台伺服器建置、`CM_BUILD_STORE_KEYS` 卻帶著開發用公鑰（認 key id 或公鑰本身）時，**建置直接失敗**；伺服器是這台電腦（`http://127.0.0.1`、`http://localhost`、`http://[::1]`）的除外。這是 `keys.rs` 的編譯期檢查，有測試。
- `CM_STORE_KEYS` 指向一個公鑰檔，裡面的公鑰加進信任的清單，給開發與測試用。和其他改變 App 信任什麼的 `CM_*` 變數一樣，安裝好的 App 不理它（見 `crates/cm-platform/src/overrides.rs`）。

## 簽章文件

伺服器的簽章文件是信封 `{payload, signature, keyId}`：`payload` 是 JSON 文字，`signature` 是 Ed25519 簽章。

- 套件文件（`typ: "storePackage"`）簽的是 `cm-store-package\n` 加上 `payload` 的位元組，前綴讓伺服器金鑰簽的其他文件不能被當成套件。停用清單（`storeBlocklist`）與授權（`storeLicense`）沒有前綴。
- 驗得很嚴：`payload` 有長度上限（套件文件 2,796,204 字）；`keyId` 必須是信任清單裡的；簽章必須是不補齊的 base64url，剛好 64 位元組，最後一個字元不能有多餘的位元；`typ` 與 `v` 要對。任何一項不對就拒絕。
- 套件文件驗過章之後再檢查內容：插件 id、`slug`、版本、`build`、SHA-256 的格式；大小不超過開發者身分的上限（一般 50 MiB、合作 200 MiB、官方 512 MiB）；能力與網域的寫法；檔案最多 5000 個、合計大小有上限、路徑照 manifest 的檔名規則、不分大小寫不重複、檔案不能同時是資料夾。原生程式的套件只收官方發布的。
- 測試用的向量和伺服器共用同一份（`app_store/fixtures/signed-documents.json`），每一個都測；改掉文件的一個位元組就驗不過。

## 安裝面板與「這個插件會做的事」

`plugin.preview {slug, version?, language?}` 同時取簽章文件與插件頁，**先驗簽章文件**：

- 面板上插件是什麼、會做什麼（`id`、身分、版本、`build`、種類、`native`、`minApp`、`support`、下載大小、能力）都來自驗過章的文件；插件頁沒有人簽章，只提供名稱、圖示、開發者名稱與每項能力的理由（`why`）。插件頁的 `id` 和文件的不同就拒絕（`plugin_package_invalid`）。
- 能力的句子由 daemon 依文件的 `permissions` 與 `network` 組成，伺服器的句子一概不用：伺服器被入侵時，它可能少報一項能力，簽章文件不會。句子四種語言逐字照 [plugins.md](plugins.md)〈能力〉那張表（`sentences.rs`，有測試核對繁體中文和表上的「安裝時的說明」逐字相同）；順序固定，和開發者宣告的順序無關；`storage`、`ui` 不顯示；每個網域一項「連線到：網域」。
- 文件列了這個版本不認得的能力時，`support` 是 `needsNewerApp`。
- 面板打開前先更新停用清單（一分鐘內取過就不再取）；這個版本被擋住時 `blocked` 不是 `null`。
- 回答的 `package` 是文件裡 zip 的 SHA-256，`plugin.install` 要原樣帶回來；安裝時重新取的套件不同就回 `conflict`。

插件頁（`store.plugin`）的 `abilities` 只供瀏覽：認得的能力用 App 自己的句子，不認得的用商店的文字。

## 下載

套件只從 App 設定的伺服器下載，路徑由文件裡的 SHA-256 自己組成（`/v1/store/packages/{sha256}.zip`），不跟著伺服器給的網址走。下載沿用 App 元件下載的做法（`crates/cm-daemon/src/delivery/download.rs`）：先寫進 `.part` 檔、中斷了從已下載的地方接著下（自動接三次），完成後比對文件的大小與 SHA-256，不符就刪掉並回 `plugin_package_invalid`。

## 停用清單

停用清單讓有問題的插件或版本在每台電腦上停下來或被移除。

- daemon 啟動時與每 30 分鐘取一次 `GET /v1/store/blocklist`，**不帶登入的權杖**：沒登入、被停權、登入過期、商店關著都照樣取，否則有問題的插件在那些電腦上就停不掉。
- 只用帳號伺服器的公鑰嚴格驗章；只採用 `serial` 比記住的大的清單。取不到、驗不過、`serial` 比較小：一律沿用本機存的上一份（`<data>/store/blocklist.json`），**絕不當成「沒有停用」**。
- 本機那份在啟動時再驗一次；驗不過（例如伺服器換了金鑰）就先不用，但它的 `serial` 照樣擋住更舊的清單。
- 每一項指名插件 id 與版本（`"*"` 是全部版本），`action` 是 `uninstall`（連資料移除）或 `disable`（停止、不能再打開）；同一個插件有好幾項時 `uninstall` 優先，不認得的 `action` 當成 `disable`。`reason` 是給使用者看的一行字。

## 安裝回報

裝好、更新好、移除之後，App 告訴商店（`POST`／`DELETE /v1/store/installs`），商店用它算安裝數與誰能評分。回報不影響插件能不能執行，所以從不讓安裝失敗：送不出去（離線、太頻繁、伺服器出錯、開發者維護中）就存在 `<data>/store/reports.json`，之後再送（啟動時、有新回報時、之後每 10 分鐘）；伺服器說永遠不會收的（插件或版本不存在、已下架、參數不對、不允許）就丟掉。每個插件只留最新的一筆，最多 500 筆。

## 授權

付費插件的授權（`GET /v1/store/plugins/{slug}/license`）只取、用帳號伺服器的公鑰驗章、記在 `<data>/store/licenses/`。授權不擋任何插件：沒有、過期或驗不過都照常執行。

## 錯誤代碼

商店的拒絕換成 App 的代碼，四種語言的說明在 `crates/cm-proto/locales/errors.*.json`。

| 商店說的 | App 回的 |
|---|---|
| 商店沒對這個人開放 | `store_closed`（`store.status` 也變成關） |
| 插件已下架、停用或刪除 | `plugin_unavailable`（`reason`：`delisted`、`disabled`、`deleted`） |
| 開發者維護中 | `plugin_maintenance` |
| 沒裝過就評分 | `plugin_not_installed` |
| 開發者評自己的插件 | `invalid_request`（`field: slug`；視窗照 `canRate` 不顯示評分，平常碰不到） |
| 找不到插件、版本、留言 | `not_found`（`what`：`plugin`、`version`、`comment`…） |
| 商店管理員暫時不讓這個人留言、評分、檢舉（403 `muted`） | `muted`（`until`：到什麼時候） |
| 商店管理員停了這個人的商店權限（403 `store_suspended`） | `store_suspended`（`until`：到什麼時候；沒有期限就不給） |
| 不允許這個人這樣做 | `invalid_request` |
| 套件或簽章文件沒通過檢查 | `plugin_package_invalid`（`reason` 只給記錄看） |

參數在送出前就先檢查（`slug`、id、游標、字數），不對就回 `invalid_request`，`params.field` 是哪一個參數。

`muted` 與 `store_suspended` 只留伺服器給的 `until`（RFC 3339，秒）；原因代碼與管理員寫的原因不轉給 App。留言、評分、檢舉的地方照 App 的語言說一句：什麼不能做、到什麼時候，沒有期限就說「目前」（`communityErrors.ts`）。

## 目錄的排序與更新說明

- `store.catalog` 的 `sort` 是 `popular`（預設）、`new` 或 `rating`；`popular` 不送出，舊的伺服器照樣能用。商店畫面記住上次選的排序（視窗的 `localStorage`，`cm:store-sort`）。
- `store.releaseNotes {slug, version, language}` 回 `{version, notes}`：問 `GET /v1/store/plugins/{slug}/package?version=` 拿那個版本的 `notes`，依語言挑一種；沒寫是 `null`。已安裝頁的更新提示只有在拿得到說明時才放「更新內容」，打開是「這次更新了什麼」的面板，可以在裡面直接更新。說明不在簽章文件裡，只供顯示，不影響安裝。

## 測試

| 指令 | 內容 |
|---|---|
| `cargo test -p cm-daemon --lib -- app_store:: auth::signed` | 簽章文件（和伺服器共用的向量、嚴格的讀法、改一個位元組）、套件文件的檢查、停用清單只採用更新的、能力的句子（和 [plugins.md](plugins.md) 逐字相同）、伺服器回答的讀法（伺服器寫的 JSON 範例、真實伺服器的回答，型別不對與超出範圍的項目）、圖片的路徑與檔頭、安裝回報的重送、錯誤代碼、商店公鑰與編譯期的檢查 |
| `cargo test -p cm-daemon --lib app_store::real_tests -- --ignored --nocapture` | 對這台電腦上的商店伺服器（環境變數見 `app_store/real_tests.rs` 開頭）：註冊、發布一個插件、目錄與搜尋、插件頁、圖示、安裝面板、下載並驗證、改過的簽章文件與伺服器上改了一個位元組的 zip 都被拒、評分與留言、登出後照樣取得停用清單並在停用後馬上擋住、重新啟動後沿用 |
