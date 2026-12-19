# 帳號專屬瀏覽器

## 帳號 Linux 裡的 Google Chrome

在 macOS 與 Windows 上，每個帳號（新的與既有的）的瀏覽器都是帳號 Linux 裡的官方 Google Chrome，以自己的 App 出現在 Dock／工作列（`docs/claude-desktop.md`〈Google Chrome〉）。它是帳號唯一的瀏覽器；連線和 Linux 裡的其他程式一樣，只經帳號的網路出口（`docs/netstack.md`、`docs/proxies.md`）。

- **安裝**：首次佈建沒有 Chrome 的步驟：佈建完成（`done`）之後，Chrome 和之後的開機一樣在背景安裝，從 Google 的 apt 套件庫裝最新的 `google-chrome-stable`（金鑰只認指紋 `EB4C1BFD4F042F6DDDCCEC917721F63BD38B4796`）與字型、鑰匙圈等套件；Claude 工作階段不等它。失敗只記警告，下次開機或開啟 Chrome 時再試。安裝的檔案先寫成目標旁這次專用的暫存名稱再改名，Claude Desktop 與 Chrome 的安裝程式放同一個檔案（顯示程式、portal 設定）時不會拿走對方的。使用者自己寫的 apt 來源檔只註解掉其中的 Chrome 項目（原檔留成 `.save`）。安裝完成前就要開頁面時，開啟 Chrome 的流程先安裝（顯示進度）再顯示頁面。
- **更新**：開啟 Chrome 時從不找新版，也不等更新。每天最多一次，開機後在背景先下載，只在沒有任何 Chrome 工作階段、拿到獨占鎖 `/var/lib/cm/browser/lock` 時才安裝；每個工作階段的啟動程式拿著同一把鎖的共用鎖，安裝途中開啟的最多等 2 分鐘。Chrome 開著時照樣下載、留在 apt 的快取，最後一個 Chrome 視窗關掉時立刻安裝（關掉前又打開就等下一次關掉）；apt 忙碌時排隊等它（和 Claude Desktop 的每日更新共用 `cm-instance` 的 `desktop/updates.rs` 與同一套規則，輪流用 apt）；需要安裝東西的開啟會中止進行中的更新。更新失敗當天不重試（記在 daemon 的記憶體裡，重新啟動就忘）。
- **Cookie 與密碼**：Chrome 以 `--password-store=gnome-libsecret` 把加密金鑰放在帳號 Linux 的 GNOME 鑰匙圈，和 Claude Desktop 是同一個鑰匙圈；打開它的密碼只存在這台電腦的鑰匙圈，經啟動程式的 stdin 第一行交給 Linux，帳號副本也帶著（`docs/claude-desktop.md`〈介面約定〉）。以前用 `basic` 存的 Cookie 與密碼照樣讀得到，之後寫入的以鑰匙圈的金鑰加密。這台電腦弄丟密碼時鑰匙圈會被移到一旁，Chrome 加密存的 Cookie 與密碼也跟著讀不到，要重新登入。
- **Linux 的預設瀏覽器**：http、https 與 HTML 交給我們的 `open-url`（不是 `google-chrome.desktop`），標記是 `/etc/cm/browser`。終端機工作階段的連結走 OSC 7701；沒有終端機的由 `cm-mcp open-url` 經 hub 送給 daemon；`claude://` 連結先交給 daemon，送回執行中的 Claude Desktop。
- **主機端開網頁**：`browser.open`、登入連結、引擎授權、終端機與對話裡的連結都開在帳號的 Chrome。串流還沒開時網址先排隊（最多 8 個、約 5 分鐘），daemon 送 `desktop.wanted`（見 `docs/protocol.md`）。App 裡使用者開的網頁先在這個 App 開 Chrome；Chrome 開在另一台電腦或另一個 App 時先問要不要搬過來（`docs/claude-desktop.md`〈開在別的 App 裡〉）。
- **登入**：Claude Code 的登入保留它自己的 `localhost` 回呼，在 Linux 裡的 Chrome 按同意後自己完成，通常不用貼驗證碼。Linux 裡還沒有 Chrome（未裝好或裝不起來）時改給手動驗證碼的連結，請求保留著，可拷貝到任何瀏覽器開啟（引擎授權的 `waiting` 以 `isAutomatic` 告訴介面要不要驗證碼欄）。
- **焦點**：Linux 是不受信任的一方，不能把鍵盤拉進自己的視窗。只有使用者要求的開啟（帳號的瀏覽器按鈕、點的連結、App 自己發起的登入、Dock／工作列圖示、「開啟 Chrome」）會讓 Chrome 取得焦點。Linux 裡的程式要開的頁面、終端機裡的登入（任何程式都能送）與送給 Claude Desktop 的 `claude://`（`desktopOpenUri` 帶 `fromGuest`）只送進去並提示注意，不搶焦點、不叫出小程式。Chrome 沒開時，這類要求也不自己叫出 App 或 Chrome：`desktop.wanted` 帶 `fromGuest`，App 跳通知讓使用者按「開啟 Chrome」。終端機的登入連結只認 `…/oauth/authorize`，每帳號 10 秒最多 5 個。
- **帳號副本**：Chrome 的 profile（`~/.config/google-chrome`）在帳號的 Linux 磁碟裡，跟著副本走（`crates/cm-daemon/src/account_archive/README.md`）。
- **協定與插件 API**：`browser.*` 方法與事件已經公開，照舊保留（`api/baseline.json`）。`browser.open` 開在帳號的 Chrome；`browser.close`、`browser.status` 一律回 `stopped`；`browser.claudeExtension` 一律回 `isInstalled: false`；`browser.localServices.*` 回 `invalid_request`。快照的 `guestBrowser` 恆為 `true`、`browsers` 是空表，事件 `browser.status` 與 `browser.guest` 不再送出。

## 舊版的主機瀏覽器

到 v0.1.62 為止的版本另外內附一個自建的 Chromium，在這台電腦上當帳號瀏覽器，連同內建的 Chrome DevTools MCP、`host.cm.localhost` 等本機網站、每個帳號的瀏覽器指紋、記憶體上限與 Claude 擴充功能的偵測。這些都已刪除，原始碼與說明留在 `v0.1.62` tag。

- **舊資料**：帳號資料夾裡的 `browser/`、鑰匙圈（Windows 是認證管理員）裡它的加密金鑰與資料庫裡的 `browser_*` 表留在原處，不匯入 Chrome，也不刪除。兩邊的 Cookie、登入與歷史互不相通，第一次用 Chrome 時重新登入。
- **舊的帳號副本**：帶 `browser` 欄位與 `browser/` 條目的副本照樣匯入，這部分照樣核對雜湊，但略過、不寫到磁碟。匯出時照舊寫一份 `profile_present: false` 的 `browser` 欄位，舊版 App 讀 schema 3 以上的副本時要求有這一欄。
- **Windows 升級**：安裝程式的 `--prune-install` 清掉舊版安裝目錄裡的 `browser\` 與 `mcp\`（`docs/windows/BUILD.md`）。
