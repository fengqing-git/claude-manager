# 會員登入（daemon 的 `auth` 子系統）

Claude Manager 要先登入才能建立或啟動帳號：email 與驗證碼，或在瀏覽器以 GitHub、Google、Passkey 登入（伺服器有提供時），沒有訂閱、方案、禮品卡、通行證或帳號數上限。登入後連不上伺服器多久都照常使用。規則與伺服器端的合約在後端 repo 的 `docs/design.md`、`docs/api.md`（§4 是精確格式）；這份文件說明 daemon（`crates/cm-daemon/src/auth/`）怎麼做。所有對伺服器的請求只由 daemon 發出，App 與 `cm` 只呼叫 daemon 的 `auth.*`、`profile.*`（見 `docs/protocol.md`），永遠看不到 token。

## 伺服器與金鑰

| 項目 | 來源 |
|---|---|
| 伺服器網址 | 編譯時的 `CM_BUILD_SERVER_URL`；沒有時是開發用的 `http://127.0.0.1:58080` |
| 伺服器的舊網址 | `crates/cm-daemon/src/auth/config.rs` 的 `FORMER_URLS`：同一台伺服器搬家前的網址（`https://cmc.moe` 的舊網址是 `https://claude.hyo.moe`）。在舊網址登入的工作階段照用。daemon 從不連到舊網址 |
| 簽章公鑰 | 編譯時的 `CM_BUILD_SERVER_KEYS`（金鑰清單，格式見下）；沒有指定網址的開發版信任本機開發伺服器的公鑰（`1427647942a6a4ea`），指定了網址卻沒給金鑰的版本什麼都不信任 |
| 開發用覆寫 | `CM_SERVER_URL`（另一個伺服器）與 `CM_SERVER_KEYS`（再加信任的金鑰檔路徑）。和其他改變信任的 `CM_*` 一樣，安裝好的 App 一律忽略 |
| App 更新與 Linux 映像 | 不歸帳號伺服器管：來自 GitHub Releases（編譯時的 `CM_BUILD_UPDATE_REPO`），以發行公鑰（`CM_BUILD_RELEASE_KEYS`，沒有時是內建的 `7511a75dd153c3c2`）驗證，伺服器的公鑰不算數。設定在 `crates/cm-daemon/src/releases/`，格式見 `docs/release.md`，下方〈App 更新〉〈元件清單〉 |

- 網址必須是 HTTPS；只有 loopback（`127.0.0.1`、`::1`、`localhost`）可以用 HTTP。不能帶帳密、路徑、query。
- 金鑰清單：一行一把 `<keyId> <金鑰>`，或 JSON（後端 `.dev/signing-public.json` 的單一物件、物件陣列、`{"keys": […]}`）。金鑰是 32 bytes 或 Ed25519 SPKI，以 base64／base64url／hex 表示。`keyId` 必須等於公鑰 SHA-256 的前 8 bytes（小寫 hex），否則整份清單拒絕。可以有多把（輪換）。
- HTTP client：rustls＋內建 Mozilla 根憑證（不用系統的驗證器）、不走任何代理、不跟隨轉址、連線 10 秒、一般請求 30 秒、換新登入（refresh）90 秒、上傳頭像 120 秒、回應最多 1 MiB（頭像 256 KiB）。每個請求帶 `X-CM-Device`、`X-CM-App-Version`、`X-CM-Platform`（`macos`／`windows`）、`Accept-Language`（`zh-TW`／`en`，跟著介面語言；簡體中文送 `zh-TW`、日文送 `en`）；token 只放在標成 sensitive 的 `Authorization` header。

## 狀態

`AuthStatus.state`：

| 狀態 | 條件 | 能做的事 |
|---|---|---|
| `signedOut` | 沒有登入 | 只能註冊或登入 |
| `signedIn` | 已登入（祕密儲存裡有這台伺服器的登入）；連不上伺服器也一樣，多久都算 | 一切 |

- `AuthStatus` 另有 `user?`（個人資料的 id、email、名稱與頭像；還不知道是誰時省略）、`offlineSince?`、`server {url, turnstileUrl}`、`announcements`，以及沒有人登入時、在瀏覽器登入還在等或失敗了的 `webSignIn? {method, state, problem?}`（見下方〈在瀏覽器登入〉）。
- 連不上伺服器時 `offlineSince` 有值（第一次失敗的時間），恢復後清除。只是資訊，不影響能做的事。
- `GET /v1/me` 的 `teamBrowser`（舊伺服器沒有時當成 `false`）：公司在後台替這位使用者打開的團隊瀏覽器，帳號的瀏覽器因此是帳號 Linux 裡的 Google Chrome（`docs/browser.md`）。跟著個人資料存在 `state.json`，daemon 重新啟動後沿用；沒有人登入時當成關。
- `GET /v1/me` 仍帶 `plan`（`null`）、`expiresAt`（`2100-01-01T00:00:00Z`）與 `accounts {used, limit}`，是伺服器留給舊版 App 的；這個版本一個都不讀。
- 每次狀態有任何變化都送 `auth.changed`（內容同 `auth.status`）。

## 保存的東西

| 位置 | 內容 |
|---|---|
| `<資料>/auth/device-id` | 這台電腦的隨機 UUID（`X-CM-Device`），第一次產生；壞掉就換新的 |
| 系統的祕密儲存（Keychain `auth:session`、Windows 認證管理員） | `{server, refreshToken, stateKey}`：refresh token 只屬於記錄的伺服器，網址不同就當作沒登入、絕不送出。記錄的是這台伺服器的舊網址時照用（`state.json` 也一樣），第一次 refresh 前就改記成現在的網址 |
| `<資料>/auth/state.json` | 伺服器網址、個人資料、`offlineSince`、尚未告訴伺服器的帳號改名／刪除。以 HMAC-SHA256 封印，金鑰（`stateKey`）在祕密儲存裡；被改過或壞掉就整份不用（登入本身在祕密儲存，仍算登入，個人資料等伺服器回答）。舊版寫的檔案另有 `ticket`、`clock`，照樣讀得進來，這兩欄忽略 |
| `<快取>/auth/avatar.json` | 頭像的 `data:` URL（≤ 256 KB），只對應目前個人資料的 `avatarId` |
| `<資料>/monitoring/state.json` | 團隊納管席位的 email 與待送的狀態事件，以同一把 `stateKey` 封印（MAC 另外涵蓋用途標記，和 `auth/state.json` 不能互換）；登出時刪除，見 `docs/monitoring.md` |

- access token 只在記憶體。refresh 一次只進行一個（伺服器會輪替 refresh token，重複使用舊的會撤銷整個工作階段），而且只在存得下時才進行：
  - refresh 前先把手上的登入寫回祕密儲存。寫不進去（例如磁碟已滿、鑰匙圈拒絕）就不 refresh，回 `keychain_failed`／`keychain_denied`；背景同步把它當成暫時連不上伺服器，每分鐘再試，帳號照常執行。
  - 換到的新 refresh token 寫不進去時留在記憶體照用，每次 tick 重試，daemon 停止前再試一次；都失敗時記錄錯誤，下次啟動會要求重新登入。
  - 登出例外：不必存得下也會 refresh，好通知伺服器結束工作階段。
  - 伺服器一回答就忘掉舊的 refresh token，所以 refresh 的回答一定要收下：送出後就算發起的一方不等了（登出只等 5 秒、daemon 正在停止），也照樣等到回答、把新的 refresh token 存好，其他要用 token 的請求排在後面；回答最多等 90 秒，比一般請求長，這 90 秒照實際經過的時間算（含睡眠）。回答沒到時絕不換掉手上的 refresh token：下次照樣送同一張，伺服器在輪替後 5 分鐘內收下這台裝置送回的舊 token（伺服器 `docs/api.md` 的 refresh），超過就當成重複使用，撤銷整個工作階段。
  - 睡眠（`auth/wake.rs`，模擬執行環境不聽系統的睡眠通知）：系統說要睡時不再開始 refresh（回 `server_unreachable`，照暫時連不上處理），正在等回答的 refresh 最多讓系統多等 0.9 秒。醒來後第一個 refresh 先等伺服器回答過任何請求（沒有就自己問 `/healthz`，每 2 秒一次、最多 30 秒）。送出 refresh 後電腦睡過（系統說醒了，或實際經過的時間比醒著的時間多 5 秒以上）就不再等那個回答，網路回來後立刻用同一張 refresh token 再送一次（一次 refresh 最多送 3 次）。
- 伺服器回 `unauthorized`（refresh 失敗）、`session_revoked`、`user_banned` 時，這台電腦立刻登出：刪掉祕密、`state.json`、頭像快取。原因（`session_revoked` 的 `params.reason`：`refresh_reuse`、`admin`、`removed`（伺服器存的是 `device_removed`，兩種都認）、`banned`；伺服器另有 `signed_out`、`computer_signed_out`、`signed_in_again`（手機或自己登出的工作階段），電腦遇到時和沒說一樣算「未知」；`user_banned`；`unauthorized` 是過期；其他或沒說是「未知」）與當時配對的手機數記在 `<資料>/auth/ended.json`，`AuthStatus.ended` 在登出狀態下帶著它，登入畫面據此說明為什麼、配對的手機也一起登出、重新登入後到「設定 › 手機」重新加入；在這裡登出或重新登入就刪掉。
- 登出時盡量通知伺服器（5 秒），不管成功與否都在本機登出。

## 伺服器簽的文件

- 伺服器簽的是 `{payload, signature, keyId}`；簽章是對解碼後的 JSON 位元組做的 Ed25519（`verify_strict`）。每份都檢查 `v = 1` 與自己的 `typ`（元件清單 `manifest`、接收端外掛 `monitorPlugin`，見 `docs/receiver-plugins.md`；App 更新 `release` 只認發行公鑰，見 `docs/release.md`），所以一種文件不能冒充另一種。
- 伺服器仍替舊版 App 簽通行證（`typ = "ticket"`）；這個版本從不索取（不呼叫 `POST /v1/ticket`），啟動帳號也不看任何簽章文件。

## 什麼時候跟伺服器說話

| 時機 | 做什麼 |
|---|---|
| daemon 啟動、之後每 30 分鐘（連不上時每 1 分鐘重試）；登入、註冊後；新增帳號、匯入帳號副本、還原備份後盡快 | 同步：取公告；有人登入時再依序送出待辦的帳號刪除與改名、`GET /v1/me`、登記伺服器沒有的帳號並把名稱不同的排進改名（見下方〈帳號登記、改名、刪除〉）、取頭像 |
| 有人登入時，兩次同步之間每 5 分鐘 | 只讀 `GET /v1/me`，後台替使用者改的開關幾分鐘內生效（例如 `teamBrowser`，帳號的瀏覽器換了時送 `browser.guest`） |
| 登入後、之後每 `refreshSeconds` 秒（伺服器給的，限制在 1 分鐘到 1 小時；失敗時 1 分鐘後重試，舊版伺服器沒有這個端點時 5 分鐘後） | `GET /v1/monitoring`：團隊納管席位的加鹽雜湊清單，見 `docs/monitoring.md` |
| 有待送的狀態事件時每 10 秒；有追蹤中的席位時至少每 60 秒（心跳） | `POST /v1/monitoring/events`，見 `docs/monitoring.md` |
| 使用者送出回饋問題或建議時 | `POST /v1/feedback`、`PUT /v1/feedback/{id}/content`、`POST /v1/feedback/{id}/complete`（取消時 `DELETE`），見 `docs/feedback.md` |
| 帳號的 Claude 發布或修改分享頁、App 管理分享頁時 | `POST /v1/pages/uploads`、`PUT /v1/pages/uploads/{id}/content`（放棄時 `DELETE`）、`POST /v1/pages`、`GET`／`PATCH`／`DELETE /v1/pages[/{id}]`，見 `docs/share-pages.md` |

## 能不能啟動

同一個判斷（`Auth::permit`）用在每個會讓 Linux 開起來的地方：帳號的 actor 開機前（涵蓋 `instance.start`／`restart`、`terminal.attach`（`claudeN`、`cm shell`））。它只看這台電腦知道的事，啟動前不問伺服器；連不上伺服器不影響。拒絕的錯誤：

| 錯誤碼 | 何時 |
|---|---|
| `update_required` | 伺服器說過這個版本太舊，參數 `minimumVersion` |
| `account_copy_restricted` | 帳號是這位使用者不能執行的公司席位副本，見 `docs/monitoring.md`〈帳號副本〉 |
| `auth_required` | 沒有人登入 |

`terminal.attach` 在帳號沒執行時，於接受工作階段之前就檢查，所以 `claude1` 直接顯示原因。

### 沒有人登入時停止帳號

每 10 秒（以及狀態一有變化）檢查所有執行中的帳號（帳號瀏覽器開著的也算）。沒有人登入時（在這裡 `auth.logout`，或伺服器結束了工作階段：`unauthorized`、`session_revoked`、`user_banned`）立刻停止它們：先送 `notice`（`access_ended`，`params.reason` 是 `auth_required`），再關掉帳號瀏覽器、停止帳號，工作階段以 `access_ended` 結束。沒有倒數。`auth.logout` 回應後幾毫秒內開始停止，不等停完才回應。公司席位副本被擋下時也送同一個通知（`reason` 是 `account_copy_restricted`），見 `docs/monitoring.md`。

## 帳號登記、改名、刪除

- `instance.create`：沒有人登入時回 `auth_required`，什麼都不建立。否則先在本機建立（離線也可以），再請背景盡快同步，由同步登記到伺服器。匯入帳號副本、還原備份後也一樣。沒有帳號數上限。
- 登記：每次同步先 `GET /v1/accounts`，再對伺服器沒有的本機帳號依 slot 順序 `POST /v1/accounts {id, name}`，每次最多 200 個，其餘等下一次；待刪除的帳號不登記。伺服器上名稱不同的帳號排進改名待辦。重複登記同一個 id 不改變什麼，所以同步中途斷掉只是留給下一次。伺服器拒絕（id 屬於別人時 409 `invalid_request`；較舊的伺服器回 403 `subscription_expired`、`account_limit_reached`）只記 log，下次同步再試，帳號在這台電腦照常使用。伺服器丟掉沒登記的帳號的監控事件，所以這一步不能省。
- 改名：`instance.update` 改了名稱後 `PATCH /v1/accounts/{id}`。
- 刪除：本機刪除成功後 `DELETE /v1/accounts/{id}`。
- 改名與刪除連不上伺服器時記在 `state.json` 的待辦裡，下次同步時先送出；伺服器說不認得這個帳號就丟掉。
- 已知限制：沒登入時刪掉的帳號，伺服器不會知道（待辦清單隨登出清掉），它仍留在伺服器的帳號清單，要由管理後台刪除。

## App 更新

`crates/cm-daemon/src/update/`。啟動時、每 6 小時、`update.check` 時同時做兩件事，彼此不等對方成功：

- **GitHub**：`GET https://github.com/<repo>/releases/latest/download/latest-<平台>.json`（30 秒內），回應最多 256 KiB。這份指標是發行公鑰簽的 `{payload, signature, keyId}`，`typ = "latest"`、`v = 1`、平台相符、版本是 `MAJOR.MINOR.PATCH` 且比目前新、大小 1 位元組到 4 GiB、`sha256` 是 64 個小寫十六進位字元，`file` 必須**正好**是 `Claude-Manager-<版本>-macos-arm64.zip` 或 `Claude-Manager-<版本>-windows-x64-setup.exe`。下載網址由 daemon 自己組：`https://github.com/<repo>/releases/download/v<指標的版本>/<file>`（指標可能是從前一版原封不動帶過來的，所以一律用指標自己的版本）。說明 `notes` 依介面語言挑：繁中 → 簡中 → 英文，簡中 → 繁中 → 英文，英文與日文 → 英文 → 繁中 → 簡中；每種最多 8000 字，純文字。
- **帳號伺服器**：`/v1/updates` 只取 `minimumVersion`、`required`，它的 `latest` 不用。`disabledFeatures`（以前用來暫停新版對話引擎）0.1.56 起不再讀，後端照送也無妨；出事時改發修正版並設為必須更新（`docs/daemon-chat/stage2.md`〈遷移與回退〉）。連不上只記 log，GitHub 的更新照常。
- 沒有編譯時的 `CM_BUILD_UPDATE_REPO`（開發與測試版）就完全不檢查 App 更新，開發版不會被正式版取代。
- GitHub 說不出來（404：還沒有發布或最新一版沒有這個平台；429 或剩餘次數 0 的 403：限流；連不上、逾時、5xx）時，手動檢查的狀態是 `failed`，錯誤 `update_failed` 帶 `stage = check` 與 `reason`（`not_published`、`rate_limited`、`unreachable`、`refused`）；簽章或內容不對是 `update_invalid`、`reason = invalid`。App 安靜地顯示「無法檢查更新」並給下載頁面的連結。已經知道的新版本不因一次檢查失敗而消失；背景檢查的失敗只記 log。
- 下載：從上面的網址，中斷後以 `Range` 續傳，每次續傳都重新從 github.com 開始、拿新的簽名網址。大小與 SHA-256 必須等於指標，否則刪掉；完成後寫 `verified.json`，安裝前再算一次。安裝流程不變（`docs/release.md`）。

## 元件清單

Linux 映像不需要登入，也不經帳號伺服器（`crates/cm-daemon/src/components/source.rs`）：

- 版本由編譯進來的 `scripts/linux-packages/{arm64,amd64}.json` 的 `image.version` 釘住（Windows 用 amd64）。daemon 讀 `https://github.com/<repo>/releases/download/linux-image-<版本>/components-<平台>.json`，從不找「latest」；回應最多 256 KiB。沒有 `CM_BUILD_UPDATE_REPO` 的開發版用官方儲存庫 `zoefix/claude-manager`。
- 這份清單以發行公鑰驗簽章，`typ = "components"`、`v = 1`、平台相符。只採用 `kind: linux-image` 的第一項，版本必須等於釘住的版本，網址必須正好是同一個 release 裡的檔案（`…/releases/download/linux-image-<版本>/<檔名>`，沒有 query）。`cm_vm::image::ImageCache::install_pinned` 只安裝這個版本、網址、大小，驗證 SHA-512（優先）或 SHA-256，以及 `rawSha512`（展開後的磁碟）。不查 Debian 的 latest。
- 沒有任何雜湊的項目一律拒絕。沒有發布、限流、連不上、簽章不對都回 `download_failed`（參數 `component`、`detail`）。

## 連到 GitHub

App 更新與 Linux 映像的請求（`crates/cm-daemon/src/releases/`、`crates/cm-vm/src/image/cache.rs`）：

- 只跟隨 HTTPS 轉址、最多 5 次，只到 `github.com`、`release-assets.githubusercontent.com`、`objects.githubusercontent.com`；其他主機一律拒絕，不送出請求。
- 有設定系統代理（macOS 系統設定、Windows 系統設定或 `HTTPS_PROXY` 等環境變數）時經代理連線，因為有些人只能這樣連到 GitHub；loopback 位址從不經代理。內容的可信度只靠簽章與雜湊，代理看得到要下載什麼，但改不了。
- App 更新與清單只信任內建的 Mozilla 根憑證；映像下載照舊用系統的驗證器。

## 人機驗證開關

- 伺服器的管理後台可以關閉人機驗證。`auth.signInOptions` 向 `GET /v1/auth/options`（不需要登入、不帶 token）詢問，回答 `{"turnstile": true|false}`。
- 只有伺服器明確回 `false` 才算關閉：舊版伺服器沒有這個端點（404 或不是 JSON 的錯誤）、版本太舊（426，同時照常記下最低版本）、頻率限制（429，每個 IP 每小時 600 次）、回應壞掉、連不上、5 秒內沒有回應，一律當作 `true`，只記 debug log。回應最多 16 KiB。
- 關閉時 `auth.sendCode` 帶空的 `turnstileToken`。舊版伺服器一定要 token（空字串回 `turnstile_failed`），所以 daemon 只在伺服器最近一次明確回答 `false` 時才把空字串送出去：沒有這個答案（daemon 重新啟動、用戶端沒問過）就先問一次，仍不是 `false` 就不送出，直接回 `turnstile_failed`。送出後伺服器回 `turnstile_failed`（管理員剛重新開啟）時忘掉這個答案。開啟時一切照舊，錯的 token 回 `turnstile_failed`。
- 登入畫面每次出現時都重新詢問；送出後收到 `turnstile_failed`（管理員剛重新開啟）就顯示人機驗證，見 `docs/ux/screens.md`「登入與註冊」。

## 在瀏覽器登入

以 GitHub、Google 或 Passkey 登入都在系統瀏覽器完成，再交回 daemon（原生 App 的 OAuth，RFC 8252：loopback 轉址＋PKCE S256）。程式在 `crates/cm-daemon/src/auth/web/`。

1. `auth.signInOptions` 的 `methods {github, google, passkey}` 來自 `GET /v1/auth/options` 的 `methods`；伺服器沒有這個欄位（舊版）、回應壞掉或連不上時全部是 `false`，App 只顯示有提供的按鈕。
2. `auth.startWebSignIn {method}`：daemon 在 `127.0.0.1` 的隨機連接埠開一個只收一次的 HTTP 監聽，產生 32 個隨機位元組的 `verifier` 與 `state`（base64url、不補 `=`，43 字），回答開始網址 `{伺服器}/auth/app?method=&challenge=<base64url(sha256(verifier))>&state=&redirect=http://127.0.0.1:<port>/callback&lang=<zh-TW|zh-CN|en|ja>`，並送 `auth.changed`（`webSignIn.state = waiting`）。App 以 `open_external` 開啟。同一時間只有一個：再開始一次就結束前一個（關掉它的監聽）。
3. 瀏覽器回到 `/callback?code=&state=` 或 `/callback?error=&state=`。監聽只讀請求的第一行（最多 8 KiB、10 秒），同時最多讀 16 個連線；`state` 以固定時間比對。其他路徑回 404，沒有或不對的 `state` 回 400 頁面，都不結束等待、也不交換。
4. `state` 對的那一次結束監聽：帶 `error` 就以那個原因失敗（`access_denied`、`no_verified_email`、`account_banned`、`expired`，其他都當 `server_error`）；帶 `code` 就以 `POST /v1/auth/app/token {code, verifier, device}`（`device` 和 email 登入送的一樣）交換，回 200 的 `AuthResult` 時和 email 登入一樣保存工作階段，之後同步一次。400 `invalid_code`（`{"error":"invalid_code"}` 或一般的錯誤格式都收）是 `invalid_code`，403 是 `account_banned`，連不上是 `server_unreachable`，存不進鑰匙圈是 `not_saved`，其他是 `server_error`。交換開始後就算被取消也做完（瀏覽器那邊已經登入了，code 只能用一次）。
5. 瀏覽器看到依介面語言寫成的小頁面（已登入，或失敗原因）：沒有指令碼、不引用任何資源、`Referrer-Policy: no-referrer`、CSP 只允許它自己的樣式；不回顯請求的任何內容。
6. 10 分鐘（`Intervals.web_sign_in`）沒回來就以 `timed_out` 失敗並關掉監聽。失敗留在 `webSignIn` 直到下一次開始或 `auth.cancelWebSignIn`；以任何方式登入成功都清掉它，daemon 停止時監聽一起結束。
7. code、verifier、state 與 token 都不進 log（`tests/web_sign_in_logs.rs` 檢查）。

登入後：`auth.passkeys`（`GET /v1/me/passkeys`，最多 100 個，名稱去掉控制字元、最多 100 字，id 只能是英數、`-`、`_`）、`auth.removePasskey`（`DELETE /v1/me/passkeys/{id}`）、`auth.addPasskey`（`POST /v1/me/passkeys/ticket` 的一次性網址，必須和伺服器同一個 origin，相對網址以伺服器網址補全，否則不交給 App）、`auth.identities`（`GET /v1/me/identities`，只留 `github`、`google`）。

## 公司交付的帳號

公司（管理員）在後台把一份帳號副本（`.cmaccount`，App 的「匯出帳號」做的，以密碼加密）交付給一位使用者，指定平台 `macos-arm64` 或 `windows-x64`。伺服器端的介面見後台的文件；daemon 這一側在 `crates/cm-daemon/src/delivery/`：

- **什麼時候查**：有人登入時才查——daemon 啟動時、登入之後立刻、之後每 5 分鐘（`Intervals.deliveries`）。登出時什麼都不做；連不上就等下一次。只查這個平台（`GET /v1/deliveries?platform=`），另一個平台的交付從不下載、領取或回報。
- **檢查伺服器的資料**：id 必須是 UUID（本機檔名只由它組成，不用伺服器給的檔名，避免路徑穿越）、平台相符、大小 1 位元組到 50 GiB、SHA-256 是 64 位十六進位、檔名沒有控制字元；不合格的交付略過。解碼錯誤不引用回應內容。
- **流程**（一次一份）：磁碟空間（下載加解開的副本，再留 1 GiB）不足時直接回報失敗；下載到 `<資料>/deliveries/<id>.cmaccount.part`（0700 資料夾、不跟隨 symlink），中斷時以 `Range` 續傳（同一次檢查最多續 3 次，之後等下一次）；大小與 SHA-256 都相符才領取密碼（`POST …/claim`），用一般的帳號副本匯入流程匯入（新的帳號 UUID、名稱衝突加後綴；代理伺服器成為使用者清單上的一般代理，副本標為 `hidden` 的除外），在同一個交易裡記下 `managed_accounts`；回報結果（`POST …/result`），刪除本機檔案。
- **失敗**：以錯誤碼回報（例如 `checksum_mismatch`、`download_failed`、`not_enough_disk`、`backup_wrong_password`、`account_archive_conflict`），伺服器計一次嘗試，之後的檢查再試，直到伺服器的上限。斷線、伺服器忙或另一個帳號副本作業進行中不算失敗，不回報。回報送不出去時記在記憶體裡，下次檢查重送（daemon 重新啟動就遺失，已知限制）。成功但回報送不出去時，`managed_accounts.reported = 0`，之後每次檢查重送。
- **公司的代理伺服器**：0.1.32 起由郵箱清單管理（`docs/monitoring.md`「公司管理的代理」）：帳號的 Linux 登入清單上的席位時，代理才變成公司的（隱藏、鎖定），公司從郵箱清單替換。交付不再隱藏代理，`GET /v1/managed-accounts` 的 `proxy`／`proxyLink` 不再讀也不套用；只把舊版本已套用、還沒回報的版本以 `POST /v1/managed-accounts/{deliveryId}/proxy-applied` 補報。
- **用戶端**：每一步送 `delivery.changed`（`docs/protocol.md`），App 在匯入或失敗時顯示一則安靜的提示。
- **不記錄**：密碼、代理伺服器的位址與帳密都不進 log、錯誤或回報。

## 錯誤對應

伺服器的 `invalid_request`、`email_taken`、`email_not_registered`、`email_code_invalid`、`email_code_expired`、`rate_limited`、`turnstile_failed`、`user_banned`、`avatar_invalid`、`not_found`、`update_required`、`phone_remote_off` 以同名代碼轉給用戶端，`params` 照搬（只留 8 個以內、200 字以內、沒有控制字元的字串）。`unauthorized`、`session_revoked` 變成 `auth_required`；`account_unknown` 變成 `not_found`；其他代碼（包括較舊伺服器的 `subscription_expired`、`account_limit_reached`、`card_*`）變成 `internal`。連線失敗、逾時、閘道（502–504）是 `server_unreachable`。伺服器的 `message` 不轉給用戶端。

## 測試

| 指令 | 內容 |
|---|---|
| `cargo test -p cm-daemon --features fake --lib auth::` | 金鑰、簽章與 `typ`、封印（含舊版寫的 `state.json`）、狀態與啟動判斷、錯誤對應、輸入檢查；以及行程內假伺服器 `auth::fake::FakeAccountServer` 自己的測試 |
| `cargo test -p cm-daemon --features fake --lib -- update:: releases:: components::` | 更新指標與元件清單的檢查（金鑰、`typ`、平台、版本、檔名、網址、說明的語言）、GitHub 的位址與轉址主機、狀態碼的意義 |
| `cargo test -p cm-daemon --features fake --test updates --test components` | 經 daemon 協定、對假 GitHub（`auth::fake::FakeGitHub`：網站、下載主機、一個不該去的主機）：找到、下載、續傳時重新拿網址、竄改與別的金鑰、轉到其他主機、404／限流／連不上、帶過來的指標、說明的語言、開發版不檢查、帳號伺服器連不上照樣更新、最低版本；Linux 映像的安裝、取消、續傳、沒有發布、別的金鑰 |
| `CM_TEST_UPDATE_REPO=… CM_TEST_RELEASE_VERSION=… CM_TEST_RELEASE_KEYS=… cargo test -p cm-daemon --features fake --test updates_real -- --ignored` | 發布後手動跑：從真的 GitHub 讀指標、下載並驗證（版本要比這個建置新） |
| `cargo test -p cm-daemon --features fake --test membership` | 經 daemon 協定、對假伺服器的整個流程：未登入擋住建立與啟動、登入後建立與登記、沒有帳號數上限、改名與刪除（含離線待辦）、被拒的登記下次同步再試、離線多久都照常使用並在恢復後登記、伺服器結束工作階段、登出（立刻停止）、首次登入登記既有帳號、別人的帳號、重新啟動保留登入（離線也一樣）、改過的 `state.json` 不用（仍登入）、註冊、錯誤代碼、個人資料與頭像、公告、沒有清單時不下載、終端機工作階段也受限、在伺服器舊網址的登入搬到新網址後照用（另一個網址則當作沒登入） |
| `cargo test -p cm-daemon --features fake --test sign_in_options` | 人機驗證開關：開啟、關閉（空 token 寄得出驗證碼，重新開啟後被拒、之後不再送出空 token）、沒問過時 daemon 先問、舊版伺服器 404（空 token 不送出）、壞掉的回應與伺服器錯誤、連不上，後三者都當作需要人機驗證；伺服器提供的瀏覽器登入方式，舊版伺服器、壞掉的回應與連不上時一個都沒有 |
| `cargo test -p cm-daemon --features fake --test web_sign_in --test web_sign_in_logs` | 在瀏覽器登入（測試自己當瀏覽器，跟著假伺服器的轉址回到 loopback）：成功、新的人、伺服器回的各種錯誤、別的 state 與路徑不理會、伺服器拒絕的 code、交換時被停用、取消與再開始一次都關掉監聽、逾時、以驗證碼登入結束等待；Passkey 的列出、新增頁、移除與連結的帳號；log 裡沒有 code、state、challenge 與 token |
| `cargo test -p cm-cli --test auth` | `cm auth status`／`login`／`logout`，`cm auth login --github`／`--google`／`--passkey`（`--no-browser` 只印網址；印出網址、開瀏覽器、等到登入或失敗，Ctrl-C 取消，伺服器沒提供的方式直接拒絕），以及未登入時 `cm start`、`cm shell` 的訊息 |
| `cargo test -p cm-daemon --features fake --test membership_real -- --ignored --nocapture` | 對本機真正的後端（127.0.0.1:58080、Mailpit 58025、Turnstile 測試金鑰）：註冊、建立與啟動帳號、個人資料與頭像、登出再登入、刪除。每次註冊一個新的 `cm-client-test-<秒>@example.com` |
| `CM_TEST_EMAIL=… cargo test -p cm-daemon --features fake --test membership_real signs_in_and_out -- --ignored` | 以已註冊的使用者登入、取得頭像、登出 |

其他功能的測試以 `Endpoints::unchecked()`（只有 `fake` feature 才有）建立不檢查會員的 daemon；正式版本沒有這個選項，也不能從環境變數選。

## 開發

- `just dev` 的 daemon 預設連 `http://127.0.0.1:58080`，信任後端 `.dev` 的開發金鑰。
- 指向別的伺服器：`CM_SERVER_URL=https://… CM_SERVER_KEYS=/path/to/keys.json`（只有不在 App bundle 裡的程式讀）。
- 正式版本：`CM_BUILD_SERVER_URL=https://… CM_BUILD_SERVER_KEYS="<keyId> <base64url 公鑰>"` 編譯。
- 正式伺服器是 `https://cmc.moe`（0.1.40 以前的版本建置時是 `https://claude.hyo.moe`；伺服器兩個網址都回應，下載連結跟著被問的網址，見後端 `deploy/README.md`），簽章公鑰 keyId `6be8e7d44e460d40`（`CtmvNucyGnDCg5nzks5RQmM1e-PsIuKnz0XcbQ0gj_k`）；`just bundle-production` 以這組設定建置。部署方式見後端 repo 的 `deploy/README.md`。
- 登入畫面以 iframe 嵌入伺服器的 Turnstile 頁，所以 App 的 CSP `frame-src` 必須是同一個 origin：`just bundle` 會依 `CM_BUILD_SERVER_URL`（沒有時是開發伺服器）自動加上；Windows 用 `cargo xwin build` 建置 `cm-desktop` 時，要設 `TAURI_CONFIG='{"app":{"security":{"csp":{"frame-src":"<伺服器 origin>"}}}}'`，否則人機驗證載不出來。
