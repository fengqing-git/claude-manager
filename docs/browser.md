# 帳號專屬瀏覽器

## 團隊瀏覽器：帳號 Linux 裡的 Google Chrome（擁有者 2026-12-03 決定）

團隊瀏覽器是帳號伺服器上每位使用者一個的開關，由公司的人員在後台替使用者打開；App 裡沒有開關。打開的人在 macOS 與 Windows 上，每個帳號（新的與既有的）的瀏覽器都是帳號 Linux 裡的官方 Google Chrome，以自己的 App 出現在 Dock／工作列（`docs/claude-desktop.md`〈Google Chrome〉）。其他人照舊使用下面〈主機瀏覽器〉的自建 Chromium，和以前完全相同。

- **開關**：daemon 讀 `GET /v1/me` 的 `teamBrowser`（舊伺服器沒有這個欄位、或沒有人登入時都是關），兩次同步之間每 5 分鐘再讀一次，後台改了幾分鐘內生效；最後一次的答案跟著登入保存，daemon 重新啟動時沿用（`docs/membership.md`）。只在 macOS 與 Windows 作用。測試以 daemon 的 `Options::guest_browser`（`GuestBrowserChoice`：`Server`、`Always`、`Never`）固定，發行的程式一律 `Server`。
- **告訴 App**：快照的 `guestBrowser` 與事件 `browser.guest {isActive}`（`docs/protocol.md`）。
- **打開時**：執行中帳號的 Linux 立刻改寫設定（見下方〈Linux 的預設瀏覽器〉），缺少的 Chrome 在背景安裝；這台電腦上開著的帳號瀏覽器全部關閉。停著的帳號在下次開機時處理。安裝完成前就要開頁面時，開啟 Chrome 的流程先安裝（顯示進度）再顯示頁面。
- **關掉時**：連結改回開在這台電腦的帳號瀏覽器；Linux 拿掉設定，已裝的 Chrome 與它的資料留在 Linux 裡，不移除。還在等 Chrome 的網頁不再等；保留 Claude Code `localhost` 回呼的登入請求結束（這台電腦到不了 Linux 裡的回呼），帶手動驗證碼的照舊保留。
- 已經開著的網頁留在原本的瀏覽器。
- **不搬資料**：兩邊的 Cookie、登入與歷史互不匯入，第一次用 Chrome 時重新登入。主機瀏覽器的資料原封保留，開關關掉後照舊可用；Chrome 的 profile（`~/.config/google-chrome`）在帳號的 Linux 磁碟裡。
- **安裝**：首次佈建沒有 Chrome 的步驟：佈建完成（`done`）之後，Chrome 和之後的開機一樣在背景安裝，從 Google 的 apt 套件庫裝最新的 `google-chrome-stable`（金鑰只認指紋 `EB4C1BFD4F042F6DDDCCEC917721F63BD38B4796`）與字型、鑰匙圈等套件；Claude 工作階段不等它。失敗只記警告，下次開機或開啟 Chrome 時再試。安裝的檔案先寫成目標旁這次專用的暫存名稱再改名，Claude Desktop 與 Chrome 的安裝程式放同一個檔案（顯示程式、portal 設定）時不會拿走對方的。使用者自己寫的 apt 來源檔只註解掉其中的 Chrome 項目（原檔留成 `.save`）。
- **更新**：開啟 Chrome 時從不找新版，也不等更新。每天最多一次，開機後在背景先下載，只在沒有任何 Chrome 工作階段、拿到獨占鎖 `/var/lib/cm/browser/lock` 時才安裝；每個工作階段的啟動程式拿著同一把鎖的共用鎖，安裝途中開啟的最多等 2 分鐘。Chrome 開著時照樣下載、留在 apt 的快取，最後一個 Chrome 視窗關掉時立刻安裝（關掉前又打開就等下一次關掉）；apt 忙碌時排隊等它（和 Claude Desktop 的每日更新共用 `cm-instance` 的 `desktop/updates.rs` 與同一套規則，輪流用 apt）；需要安裝東西的開啟會中止進行中的更新。更新失敗當天不重試（記在 daemon 的記憶體裡，重新啟動就忘）。
- **Cookie 與密碼**：Chrome 以 `--password-store=gnome-libsecret` 把加密金鑰放在帳號 Linux 的 GNOME 鑰匙圈，和 Claude Desktop 是同一個鑰匙圈；打開它的密碼只存在這台電腦的鑰匙圈，經啟動程式的 stdin 第一行交給 Linux，帳號副本也帶著（`docs/claude-desktop.md`〈介面約定〉）。以前用 `basic` 存的 Cookie 與密碼照樣讀得到，之後寫入的以鑰匙圈的金鑰加密。這台電腦弄丟密碼時鑰匙圈會被移到一旁，Chrome 加密存的 Cookie 與密碼也跟著讀不到，要重新登入。
- **Linux 的預設瀏覽器**：開關打開時，http、https 與 HTML 交給我們的 `open-url`（不是 `google-chrome.desktop`），標記是 `/etc/cm/browser`；關著時每次開機移除這些設定。終端機工作階段的連結照舊走 OSC 7701；沒有終端機的由 `cm-mcp open-url` 經 hub 送給 daemon；`claude://` 連結先交給 daemon，送回執行中的 Claude Desktop。
- **主機端開網頁**：`browser.open`、登入連結、引擎授權、終端機與對話裡的連結都開在帳號的 Chrome。串流還沒開時網址先排隊（最多 8 個、約 5 分鐘），daemon 送 `desktop.wanted`（見 `docs/protocol.md`）。`browser.status` 回報 `stopped`，daemon 不啟動主機核心。App 裡使用者開的網頁先在這個 App 開 Chrome；Chrome 開在另一台電腦或另一個 App 時先問要不要搬過來（`docs/claude-desktop.md`〈開在別的 App 裡〉）。
- **登入**：Claude Code 的登入保留它自己的 `localhost` 回呼，在 Linux 裡的 Chrome 按同意後自己完成，通常不用貼驗證碼。Linux 裡還沒有 Chrome（未裝好或裝不起來）時改給手動驗證碼的連結，請求保留著，可拷貝到任何瀏覽器開啟（引擎授權的 `waiting` 以 `isAutomatic` 告訴介面要不要驗證碼欄）。
- **焦點**：Linux 是不受信任的一方，不能把鍵盤拉進自己的視窗。只有使用者要求的開啟（帳號的瀏覽器按鈕、點的連結、App 自己發起的登入、Dock／工作列圖示、「開啟 Chrome」）會讓 Chrome 取得焦點。Linux 裡的程式要開的頁面、終端機裡的登入（任何程式都能送）與送給 Claude Desktop 的 `claude://`（`desktopOpenUri` 帶 `fromGuest`）只送進去並提示注意，不搶焦點、不叫出小程式。Chrome 沒開時，這類要求也不自己叫出 App 或 Chrome：`desktop.wanted` 帶 `fromGuest`，App 跳通知讓使用者按「開啟 Chrome」。終端機的登入連結只認 `…/oauth/authorize`，每帳號 10 秒最多 5 個。
- **開著時停用**，關掉後恢復（沒有團隊瀏覽器的人一直可用）：內建的 Chrome DevTools MCP、`host.cm.localhost` 等本機網站（`docs/browser-local-services-design.md`）、每個帳號的瀏覽器指紋、主機瀏覽器的記憶體上限、主機 profile 裡 Claude 擴充功能的偵測與安裝按鈕。
- **帳號副本**：不論開關，照舊帶主機瀏覽器的資料（除非使用者選擇不含），匯入時也照舊放回，開關關掉後就能接著用；Chrome 的資料在 Linux 磁碟裡，跟著副本走。

## 主機瀏覽器（沒有團隊瀏覽器的人）

以下各節描述自建的主機 Chromium：沒有團隊瀏覽器的人在 macOS 與 Windows 都用它，App 照舊內附核心；團隊瀏覽器開著時它不啟動。

帳號列表、登入連結、資料庫與 daemon 已接入帳號瀏覽器介面。macOS arm64 已接入受控程序啟動、簽章檢查與私人 IPC，正式核心已通過原生視窗、加密 Cookie、歷史紀錄及關閉重開驗證。Windows 核心與 WFP 的實機驗證尚未完成，產品入口繼續拒絕未通過的啟動；不能將 macOS 結果視為 Windows 已通過。Windows 版規劃見 `docs/browser-windows.md`。核心版本與 156 → 158 的變動見 `docs/browser-chromium-158.md`。

## macOS 受控啟動

外層 Seatbelt 會阻止 Chromium 再套用子程序原有沙盒，故使用者已選擇由 daemon 分別啟動程序。`cm-browser-launcher` 只執行同一個 App 資源目錄內的已驗證核心，先限制主程序的網路，並禁止它直接 fork 或啟動其他程式；Chromium 的 helper 透過另一條私人 Unix 通道請求 daemon 啟動，再在原有沙盒的最早入口加入同樣網路限制。具有原生沙盒的 helper 不改用寬鬆替代沙盒；本來無沙盒的 helper 至少套用網路限制。

三條不同的 Unix 通道分別傳遞控制指令、`cm-netstack` DNS/TCP 資料及 helper 啟動／結束要求。網路通道不監聽主機 TCP port，TLS 仍在 Chromium 內完成；每條通道中斷都會結束該帳號瀏覽器及受管子程序。helper 請求只能使用簽章清單內的固定執行檔、指定角色及明確傳入的 fd；禁止動態載入注入、關閉沙盒與外部偵錯 port。程序權限以隨機 token 和 daemon 實際持有的 child 綁定，同一個瀏覽器生命週期內拒絕重用 PID。

Chromium 原有的 ProcessSingleton 鎖與 cookie 機制仍保留。daemon 為每次啟動建立 `/private/tmp/cm-browser-<32位十六進位識別碼>` 的 0700 目錄；啟動器只允許主程序在該目錄的 `SingletonSocket` 執行 Unix bind／listen，不允許其他 socket 或網際網路連線。此路徑不傳給 helper；受管核心也不會自行終止另一個 Main。`CM_CHROMIUM_*` 是 daemon 提供的內部啟動資料，不是使用者設定覆寫入口。

核心、helper 及啟動器必須與執行中的 daemon 使用相同簽章憑證。核心內已簽章的 manifest 保存資源、函式庫的大小與 SHA-256，啟動時比對完整檔案集合，並在 helper 啟動前重新檢查檔案和 symlink 身分。診斷核心的 CDP pipe 與 mock Keychain 不得出現在產品 manifest；沒有任何環境變數能讓已安裝的 adapter 接受診斷核心。

簽章檢查經固定的 `/usr/bin/codesign` 子程序執行，驗證執行中 daemon 的 PID、資產完整性及簽署憑證 SHA-256，並保留檔案檢查前後的身分比對。這避免在多執行緒 daemon 內初始化 Security.framework 時，觸發 macOS libnotify 與 fork 的競態；驗證程序仍使用封閉的檔案描述元與時間／輸出上限。

`scripts/browser/build/run.py --production` 以保留既有磁碟限制的方式產生並建置產品核心，只有明確的 `gen --production` 可以把診斷輸出改成產品設定。`scripts/browser/package_macos.py` 必須取得建置鎖，確認 `ninja -n chrome` 沒有待完成工作，才會複製並簽署資源；目標目錄必須是全新的。macOS App 建置另會檢查 `binaries/browser/` 的產品 manifest 並內附 `cm-browser-launcher`，診斷核心不得進入這條封裝路徑。

磁碟空間有限時，`--refresh-owned-stage` 只允許更新既有、尚未安裝的專用驗證包，並保存先前的 manifest 與收據。更新內層核心後，須使用同一憑證重新簽署外層 `CM Browser Verification.app`，再驗證外層及 launcher 的簽章；不能把尚未重新封印的包視為可執行的驗證版本。

核心來源依序執行 `scripts/browser/build/apply_patches.py`（network／fingerprint／bootstrap recipes）、`scripts/browser/product_patch.py --apply`（兩平台共用的產品層，Windows 另加 Windows 層），macOS 最後再執行 `scripts/browser/macos_spawn_patch.py --apply`（只剩受控啟動與沙盒）。前兩個指令以 `--platform macos-arm64|windows-x64` 選擇平台，必須從全新的原始碼樹依序套用。受控啟動 recipe 保存修改前基準與每次 SHA-256 收據；`build/export_bundle.py` 可匯出包含 Chrome、Blink、權限、語系與沙盒修改的合併 patch。舊的 `build/refresh_patches.py` 只處理前三組 recipe，遇到受控啟動來源會拒絕覆寫；上游調整需使用新的固定 checkout 重新依序產生全部 patches。

關閉流程會等待 daemon 持有的主程序及全部 helper 完成回收。若啟動途中失敗且回收尚未完成，帳號仍保留該 session 與忙碌狀態，刪除會失敗並保留資料，之後才可重試；不會把仍使用中的 profile 當成已停止。

主程序的 `HOME` 由作業系統使用者資料庫取得，供原生 Keychain 使用；瀏覽資料仍固定在帳號的 `--user-data-dir`，暫存目錄也獨立。helper 的 `HOME` 一律由 daemon 改回帳號 profile，不接受任意路徑。正式核心不使用 mock Keychain，也不更改 Keychain ACL。

正常關閉先等網站儲存與 Cookie 寫入完成，再執行 Chromium 關閉。控制 session 保留到程序退出，避免提早關閉 IPC 導致 daemon 強制結束尚未收尾的主程序；逾時仍保留有上限的強制回收。主程序最多有 15 秒自行結束（與 Windows 相同），之後才強制結束。

強制結束時若資料庫寫到一半，會留下有內容的 journal，瀏覽器啟動前的檢查會因此拒絕整個 profile（`account_key_required`），而唯一會處理 journal 的瀏覽器又起不來，帳號瀏覽器就永遠打不開。因此兩個平台的 daemon 在每次啟動前、該帳號瀏覽器已關閉時，先處理受檢資料庫（各 profile 根目錄、`Network/`、`Storage/ext/…`）旁的 journal：已同步的 hot journal 交給 SQLite 自己回滾；表頭仍為 0 的 journal 代表資料庫檔從未被改，SQLite 會忽略它，直接移除。兩種都要先取得資料庫寫入鎖，仍被執行中瀏覽器持有的資料庫不會被動到；symlink、硬連結或不屬於本人的檔案一律略過（`crates/cm-daemon/src/browser/journals.rs`）。

## 只走帳號代理

帳號瀏覽器的唯一出口是 broker，broker 只經帳號自己的代理連外（SOCKS5 直連；其他協定經該代理在 127.0.0.1 上的 Xray-core，與 VM 共用同一個，見 `docs/proxies.md`）。兩個平台的受管核心都不讀主機的系統代理、PAC 或 WPAD（`chrome/browser/net/proxy_service_factory.cc`）；受管的網路模組另把每個請求都解析為直連（即 broker），所以 Chromium 原則、擴充功能、啟動參數或自訂 proxy client 設定的代理也不會生效（`services/network/network_context.cc`）。兩處修改都由 `scripts/browser/bootstrap/managed_proxy.py` 產生。

這修正了宿主機開著 Clash 等工具的「系統代理」時，帳號瀏覽器全部顯示 `ERR_PROXY_CONNECTION_FAILED` 的問題：舊核心會把請求送往 `127.0.0.1` 上的主機代理，而 broker 拒絕連往本機與區網。TUN／增強模式這類 VPN 在作業系統層攔截的是 daemon（或 Xray-core）連往代理伺服器的連線，影響範圍與 VM 相同；網站看到的出口仍是帳號代理，但這一段路線不在 App 的控制範圍內。

2026-11-15 的驗證範圍：recipe 測試與釘選原始碼錨點測試通過；macOS 正式核心增量重建後 `cm_browser_network_unittests` 50 項通過，已封裝簽章於 `target/browser-engine/macos-product-managed-proxy-20261115.noindex`（manifest `a64162d6…`），尚未放進 `apps/desktop/src-tauri/binaries/browser`。真實瀏覽器以 `host_policy_service_worker_and_cache_are_isolated` fixture 前後對照：沒有系統代理時，舊核心（`ffd8e8d0…`）與新核心都通過；Mac 系統代理的 HTTP／HTTPS 指向 `127.0.0.1` 上可正常轉送的本機代理時，舊核心在公開網址步驟得到 `net::ERR_PROXY_CONNECTION_FAILED`，新核心照常通過、經測試 SOCKS5 建立 5 條連線。Windows 只改了 recipe，核心尚未重建。

執行這個 fixture 時，核心與 MCP runtime 要放在沒有 symlink 的系統碟路徑（例如 `~/Library/Caches/…`）：放在 `/private/tmp` 時核心看到的自身路徑是 `/tmp/…`，spawn broker 的路徑檢查會讓它以結束碼 13 退出；放在 `/Volumes/Data` 則會觸發卸除式磁碟區的權限詢問而卡住。launcher 只執行自身旁邊 `../Resources/browser/` 的核心，測試執行檔要以同一張憑證簽章。

## 區網

帳號設定「連線 → 區網」的開關同時管 Linux 與帳號瀏覽器（使用者 2026-11-16 決定共用）。瀏覽器的每條連線本來就經 broker 交給帳號的 `NetStack`，所以開關由 daemon 判斷，改了立刻生效，不必重開瀏覽器；位址範圍與連線方式見 `docs/netstack.md`〈區網存取〉的「帳號瀏覽器」。

- **開啟**：10/8、172.16/12、192.168/16、100.64/10 由這台電腦直接連，不經代理，對方看到這台電腦的區網 IP。經代理 DNS 解析到這些位址的名稱也放行。公網照舊只經帳號代理。
- **關閉**：broker 回 `lan_off`，核心把它換成 `net::ERR_BLOCKED_BY_LOCAL_NETWORK_ACCESS_CHECKS`（-385），導覽失敗時由 `WillFailRequest` 換上我們的說明頁：哪個位址被擋、到 Claude Manager 的帳號設定「連線 → 區網」開啟，以及開啟後區網連線不經代理。只在主框架顯示；子框架的 -385 也可能是 Chromium 自己的區域網路存取檢查，保留 Chromium 的錯誤頁。
- **說明頁的語言**跟 App 介面（`ui_language`，zh-TW／zh-CN／en／ja），不跟帳號瀏覽器的語言（那是帳號的地區設定）；App 改語言後，重開帳號瀏覽器才換。頁面是內嵌的靜態 HTML，沒有指令碼與外部資源，網址只顯示主機名稱並經過 HTML 跳脫；網站讀不到錯誤頁，所以不影響指紋。
- **連線失敗**：區網主機拒絕連線、連不到時，broker 分別回 `refused`、`unreachable`，核心顯示 Chromium 的 `ERR_CONNECTION_REFUSED`、`ERR_ADDRESS_UNREACHABLE`，不會誤報成代理問題；這台電腦的防火牆擋下時回 `rejected`。macOS 15 起，daemon 也需要「隱私權與安全性 → 區域網路」的允許，和 Linux 的區網存取是同一個權限。
- **Chromium 的區域網路存取檢查照舊**：使用者在網址列打開區網網址不受影響；公開的 HTTPS 網頁要讀區網會先詢問使用者，公開的 HTTP 網頁直接擋下。

- **快取**：開關開著時載入、仍在 HTTP 快取有效期內的區網網頁，關閉後再開同一個網址時，Chromium 可能直接從快取顯示；這不會產生新的區網連線（實測區網伺服器沒有收到請求）。重新整理或換網址就會看到說明頁。

**新舊核心相容**：舊核心看到不認得的錯誤名稱會關掉整條網路通道，看到多出的設定欄位會拒絕啟動。因此只有 manifest 帶 `lan_access: 1` 的核心（封裝時在主模組找到說明頁的 `<meta name="cm-lan-access" content="1">` 才會寫入）才會收到 `lan_off`／`refused`／`unreachable` 與設定訊息的 `ui_language`；舊核心改收 `rejected`／`closed`／`unavailable`，開關開著時一樣能連區網，關著時看到的是 Chromium 原本的錯誤頁。

**2026-11-16 的驗證**（macOS）：
- 自動化測試：
  - `cm-netstack` 的 `tests/gateway/lan_browser.rs` 共 7 項，涵蓋開關開／關時，私有網段、本機與保留位址、公網、名稱解析、換代理與關閉開關的情況。
  - daemon 的 broker 新錯誤名稱與舊核心相容、設定訊息的 `ui_language`。
  - 核心原生測試：`cm_browser_bootstrap_unittests` 36 項（含說明頁 5 項、`ui_language` 1 項）、`cm_browser_network_unittests` 50 項。
- 實機：增量重建的正式核心（manifest `140f45bc…`，`lan_access: 1`）以 `crates/cm-daemon/src/browser/devtools_acceptance_lan.rs` 執行：
  - 測試用的區網服務是在這台 Mac 的區網 IP 上用 `python3 -m http.server` 起的。
  - 關閉時顯示繁中說明頁（瀏覽器本身是 en-US）。
  - 開啟後載入區網網頁：伺服器看到的來源是這台 Mac 的區網 IP，代理沒有收到任何區網連線。
  - 公開網址只經測試代理。
  - 再關閉立刻恢復說明頁，區網伺服器只收到開啟期間的那一次請求。
- 核心尚未放進 `apps/desktop/src-tauri/binaries/browser`。
- Windows 核心尚未重建。

## 操作與狀態

- `browser.open` 接受 `{instance: UUID, url?: string | null}`。沒有 `url` 時，新開的瀏覽器停在 `about:blank`，不自動載入任何網站；瀏覽器已經開著時不做任何事。有 `url` 時只接受不含帳密的 HTTP(S) 網址，已開著的瀏覽器會在新分頁開啟它；錯誤與 `Debug` 不回傳登入網址或其中的驗證資訊。
- `browser.close`、`browser.status` 接受既有 `InstanceTarget`，可使用 UUID、帳號名稱或指令。三個方法均回傳 `BrowserStatus`。
- `BrowserStatus` 包含帳號 UUID、`state`、`unavailable`、`error`、`fingerprintVersion`；狀態為 `stopped`、`starting`、`running`、`stopping`、`blocked`、`failed`。阻擋原因分別為核心缺失／無效、系統隔離未就緒、平台不支援、代理不可用及身分損毀。
- `browser.status` 事件與 `Snapshot.browsers` 提供相同資料；訂閱單一帳號時只包含該帳號。狀態獨立於 Linux，`browser.open` 不呼叫帳號的 VM 啟動方法；原生啟動檢查未通過時也不建立新的網路閘道或嘗試代理連線。

## Claude 擴充功能

帳號設定「一般 → Claude 啟動參數」的「Claude in Chrome」開啟後，帳號的 `claude` 都帶 `--chrome`（`docs/protocol.md`「Claude 啟動參數」），Linux 裡的 Claude Code 經 Claude 的服務連到這個帳號瀏覽器裡的 Claude 擴充功能（不經 native messaging）。同時開了「Code Mode」時，進入 Code Mode 的工作階段裡不能用 Claude in Chrome（Claude Code 的限制）。

- 安裝：App 以 `browser.open` 在帳號瀏覽器開 Chrome 線上應用程式商店的頁面（`https://chromewebstore.google.com/detail/claude/fcoeoabgfenejglbffodgkkbkcdhcgfn`），使用者按「加到 Chrome」，再用這個帳號所用的同一個 Claude 帳號登入擴充功能。
- 偵測（`browser.claudeExtension`，`crates/cm-daemon/src/browser/claude_extension.rs`）：和 Claude Code 在一般瀏覽器裡找擴充功能的方法相同，看 profile 的 `Default`／`Profile N` 底下有沒有 `Extensions/fcoeoabgfenejglbffodgkkbkcdhcgfn/<版本>/manifest.json`。這是一般檔案，不加密；瀏覽器開著或關著都能讀，不跟隨 symlink。移除擴充功能時 Chromium 會刪掉資料夾，所以看得出來；停用的擴充功能仍算已安裝，也看不出是否已登入。兩個平台的 profile 結構相同。

## 記憶體上限

- 每個帳號瀏覽器的主程序加上所有仍在執行的 helper（renderer、GPU、utility）合計計算，上限是實體記憶體的 25%，最少 4 GiB。macOS 用各程序的 physical footprint（`proc_pid_rusage` 的 `ri_phys_footprint`，即「活動監視器」的記憶體欄）；Windows 用主程序 job 內每個程序的私有認可記憶體（`PrivateUsage`）。daemon 每秒取樣一次，不阻塞其他工作，也不讀取網址或網頁內容。
- 合計達上限的 80% 時送出提醒（`notice`：`browser_memory_warning`）；降回 70% 以下後才會再提醒。
- 超過上限且最大的程序是 renderer 時，只強制結束那個 renderer（`browser_memory_page_stopped`）：該分頁顯示當掉畫面，瀏覽器繼續執行，重新載入即可。之後等 5 秒讓記憶體釋放再判斷，仍超過就再套用同一規則。
- 以下情況經一般關閉流程關閉整個瀏覽器（`browser_memory_closed`），profile、Cookie 與歷史都保留：
  - 最大的程序是主程序、GPU、utility 或無法辨識的程序（網路服務在 utility 裡，結束它等於讓核心失效）。
  - renderer 結束失敗。
  - 60 秒內已結束 3 個 renderer，卻還需要再結束。
  - 連續超過上限 20 秒。
- 關閉後 `browser.status` 為 `stopped`，`error` 是 `cancelled` 並帶 `params.reason = browser_memory_limit`；App 在帳號列說明原因，再次開啟後說明消失。三種 `notice` 都會在 App 顯示通知。
- 每次動作以 `tracing::warn!` 記錄帳號 UUID、合計、上限、最大程序的角色與大小，不記錄網址或網頁內容。
- 量測在 `cm-platform` 的 `process_memory`；判斷規則是 `crates/cm-daemon/src/browser/memory_guard.rs` 的純邏輯，取樣與執行在 `memory_watch.rs`。macOS helper 的角色取自 daemon 啟動前已驗證的 `--type`；Windows 讀取 job 內各程序的命令列。
- 驗證界線：判斷規則、取樣迴圈、helper 登記、狀態與通知轉送及 macOS 量測有單元測試；尚未用真實 Chromium 驗證結束 renderer 後的當掉畫面與記憶體釋放。Windows 版只通過交叉編譯與 Clippy，尚未在實機執行。

## 身分與資料

資料庫 migration 10 在同一筆交易為既有帳號建立 `browser_identities`，新帳號建立與匯入也在帳號交易內生成身分。每筆包含 32 bytes 的系統隨機種子及演算法版本 1，種子有 UNIQUE 約束；查詢身分缺失、長度錯誤或不支援的版本只會回報損毀，不自動修補。

Chromium 資料路徑為 `instances/<uuid>/browser/`。關閉瀏覽器只管理執行中的程序，不刪除此目錄；刪除帳號沿用既有帳號刪除機制。既有 WebView 資料不會在啟動時清除；舊的登入剪貼簿模組已從桌面殼層移除，所有既有資料檔案保留。

Mac 帳號副本 schema 3 包含 `browser/` 的持久資料與原指紋種子；瀏覽器資料只在私有副本中轉為帳號獨立金鑰，匯入後由目標 Mac 的鑰匙圈保護。來源資料不搬走，舊 schema 1/2 與設定備份仍依原行為建立新種子；還原同一個既有帳號的設定不覆寫或補建身分。資料庫 migration 14 標示瀏覽器加密版本，缺少金鑰時拒絕啟動，不回退到共用金鑰。

## 語言、時區與代理定位

瀏覽器沿用帳號既有的 `Environment.locale` 與 `Environment.timezone`。語言轉換為 BCP 47 後，在 Chromium 初始化、HTTP `Accept-Language`、網頁語言與 ICU 格式化中使用；時區透過 Blink 原生時區管理套用到頁面與 Worker。這些設定不依賴頁面注入腳本。缺少或無法驗證設定時拒絕啟動，不改用主機預設值。

每次新啟動先透過帳號代理重新查詢出口 IP，再取得綁定該 IP 的概略位置，最多等待 10 秒。位置固定於這次瀏覽器執行期間；重新開啟既有視窗不重查。既有「跟隨代理地區」設定仍負責更新帳號語言與時區，手動選擇亦沿用原有操作。

網站定位保留各網站的允許／拒絕權限，只使用代理出口的概略座標，精度標示為 100 公里；不取用 Mac 的實際位置。出口或位置查詢失敗時，瀏覽器仍可啟動，但定位回報無法取得位置，不沿用另一出口或主機座標。變更帳號代理、語言或時區會先關閉該瀏覽器，重開後套用新設定，Cookie 與歷史仍保留。

## 登入與生命週期

daemon 收到 Claude Code 登入請求後，自動呼叫同帳號的瀏覽器介面；等待帳號鎖之後會再次確認登入請求仍有效。只有回到 `running` 才結束待開啟請求；啟動受阻時保留請求，介面可重試同一網址，登入後的驗證碼仍貼回終端機。預設流程不自動複製網址或改開系統瀏覽器。

同帳號的開啟／關閉與設定變更序列化；重複開啟交給既有 session 開新分頁並聚焦。明確停止、重新啟動、刪除帳號、變更代理／環境及 daemon 結束都會要求關閉相應瀏覽器；代理切換採關閉後重開，保留 profile。Linux 自己停止（閒置停止、在 Linux 內關機或意外停止）時同樣關閉該帳號瀏覽器；開著的瀏覽器不算忙碌，不會延後閒置停止。瀏覽器仍可在 Linux 停止時開啟，只有 Linux 從執行中自己停下時才會關閉它。這個關閉由帳號的 actor 通知 daemon 後在背景進行：actor 不等關閉完成，也不取帳號生命週期鎖（明確停止持鎖等待 actor，開啟在準備期間持鎖），只由瀏覽器自己的帳號鎖與開啟、關閉排序。批次停止及重設會暫停新啟動，daemon 關閉後拒絕所有新啟動。關閉失敗時保留管理權及失敗狀態，批次收尾仍嘗試其他帳號。

開啟前的權限、代理與位置查詢也列入忙碌狀態並受生命週期鎖保護，全域停止或還原不能越過尚未完成的開啟。代理更新在寫入設定與憑證前先關閉使用它的瀏覽器；開啟流程持有同一個代理設定讀鎖，避免位置查詢和實際連線採用不同版本的設定。

還原設定也會暫停新開瀏覽器；只要任一瀏覽器仍活躍，就回報忙碌並保留原設定，避免還原時替仍執行中的瀏覽器更換代理或帳號資料。

瀏覽器不是 daemon 關閉、而是自己結束時，daemon 日誌記一行：正常結束（結束碼 0）是 `info`「account browser exited」；其他是 `warn`「account browser ended unexpectedly」，附上原因（`control_closed`、`exited`、`proxy_lost`）和主程序的結束碼或訊號（Windows 的崩潰碼以十六進位顯示，例如 `0x80000003`）。正式版核心不留崩潰傾印，這行是事後查原因的依據；Mac 另可從客戶的 `~/Library/Logs/DiagnosticReports/Chromium-*.ips` 看到堆疊。

瀏覽器沿用帳號通行證限制；權限到期遵循現有通知與停止規則。只有瀏覽器在執行也會讓 daemon 被視為忙碌，避免命令列用戶端把它當成閒置服務替換。

## 固定指紋與原生顯示

瀏覽器指紋版本隨帳號種子保存。既有帳號保留版本 1，包含原有 Canvas／OffscreenCanvas、OfflineAudio、WebGL 讀回擾動及語音別名；只有新建帳號使用版本 2。複製／匯入帶有瀏覽器身分的帳號會保留來源版本，重新開啟或升級資料庫不會換版；舊格式且未包含瀏覽器身分的匯入會建立版本 2。主頁、iframe 與 Worker 使用同一份原生帳號設定，不透過 JavaScript 改寫 getter；核心不支援帳號版本時拒絕啟動，不能靜默降級。

版本 2 的 Canvas／OffscreenCanvas、ImageBitmap／VideoFrame 轉移、OfflineAudio 與 analyser 保留原生像素與樣本，不另加帳號擾動，避免純色、固定音訊及跨 API 讀回產生人造差異。版本 1 延續原有透明色彩、浮點格式與色彩空間處理，以及原有音訊轉換；實際播放與任意使用者音訊資料不另加噪音。兩版皆保留讀回邊界、格式及來源權限檢查。

版本 1 的 WebGL 1／2 RGBA unsigned-byte／float、normalized／packed 格式及 PBO 路徑延續固定差異；版本 2 使用原生讀回。版本 2 的 WebGL GPU 廠牌／renderer 與 WebGPU vendor 沿用 Chromium／Dawn 的實際字串，版本 1 保留原有概略別名。WebGPU 仍隱藏精確型號與驅動細節；公開能力與實際資源驗證採同一份受真實硬體限制的保守設定。標準功能、整數／深度／alpha-only 讀回、粗量化格式及 GPU 運算保留正確結果，允許共同欄位相同，不能宣稱所有可能的 GPU 測量皆已變成唯一值。

字型使用固定的常見選用集合及受保護的系統來源，排除使用者安裝的字型。必要的中文、日文、韓文及其他語言後備字型保留真實字形與排版；DOMRect、SVG、Canvas TextMetrics 不各自添加不一致的噪音。macOS `system-ui` 使用的 OS 保留中文字型只允許用於實際 fallback，經精確路徑、正規化結果及完整來源權限檢查，不開放直接列舉或任意 PrivateFrameworks 字型。

語音保留真實本機後端，不提供遠端語音；版本 1 使用帳號固定別名，版本 2 保留所選系統語音的原始名稱與 voiceURI，避免產生跨網站共用的帳號識別字串。macOS 字型／語音共用系統服務的連網歸屬仍未驗證，使用者已決定本輪暫不變動，不能列為帳號代理隔離已通過。

媒體介面提供帳號固定的虛擬相機、麥克風與輸出裝置，保留原有權限及 Chromium 的網站 salt；文件範圍 group ID 仍會隨文件變動，驗證比較持續的裝置 ID 與群組關係。受管本機相機軌道實際適配為 640×480／30 fps 的 I420 影像，麥克風實際適配為 48 kHz 單聲道、480-frame 區塊；不提供正式版假影像或假聲音。遠端 WebRTC、螢幕擷取及 WebAudio 自建串流保留原生管線；實體驅動驗收與診斷假裝置驗收分開記錄。

依使用者後續要求，螢幕解析度、DPR、CSS media query、實際渲染與滑鼠座標均維持正常主機行為，不使用帳號虛擬解析度。固定帳號身分的比較排除已驗證的原生顯示／視窗幾何，仍保留全部原始讀值、逐項變化及兩處螢幕採樣的一致性檢查；不以螢幕差異充作帳號唯一性。CPU／約略記憶體、字型選擇及媒體裝置的帳號設定維持原有規則。版本 2 不保證同一台主機上不同帳號的 Canvas、音訊或 GPU 測量不同；瀏覽器版本、共通系統字型度量、引擎功能等大眾欄位也允許相同。「不同」指整體身分組合，不能保證任意網站永遠無法關聯帳號，更新也可能改變部分讀值。

## 下次重建核心

- [ ] Renderer 在收到帳號種子前排版就中止（客戶回報：開 Oracle Cloud 主控台時 `Chromium Helper (Renderer)` SIGABRT，堆疊 `CSSFontSelector::GetFontData → CurrentAccountFingerprint()`）：種子原本只靠 channel-associated 的 `SetInitialConfiguration` 送達，和導覽提交沒有先後保證，先排版文字的 renderer 就撞到 `CHECK`。改為 renderer 在 `RenderThreadStarted()`、執行迴圈開始前，以 `[Sync, NoInterrupt] CmRendererStartup.GetAccountFingerprint` 向瀏覽器 IO 執行緒讀取種子並套用，所以任何文件、Worker、Worklet 出現前都已設定；原訊息照送，同值再套用不做事，不同值才中止（不可能發生）。萬一讀取失敗，讀值改用固定中性設定檔（零種子、版本 1，`deviceMemory` 最多 8），不中止、也不回到主機真實值；字型選擇器與 `screen.cc` 的中止檢查移除。檔案：`scripts/browser/fingerprint/startup_configuration.py`（新）、`account_fingerprint.{h,cc}`、`web_account_fingerprint.h`、`common_profile.py`、`rendering/patch.py`、`screen/patch.py`。驗證：`cm_account_fingerprint_unittests` 的 `AccountFingerprintStartupDeathTest.*`（6 項）；`crates/cm-daemon/src/browser/devtools_acceptance_renderer_stress.rs` 的 `renderers_stay_configured_through_a_startup_storm` 在 macOS 與 Windows 各跑一次，預期 `renderer-stress-receipt.json` 為 `"passed": true`、0 次 renderer 崩潰、`neutral_like_realms` 與 `fingerprint_problems` 皆 0。
- [ ] 放寬私人 DevTools 的輸出佇列：`scripts/browser/bootstrap/cm_browser_devtools_wire.h` 的 `kDevToolsOutputPackets` 由 128 提高到 16,384（和 daemon 每條連線的上限相同）。計數仍在 UI 執行緒處理寫完通知後才遞減：UI 執行緒產生訊息比寫出快，改在寫出執行緒遞減照樣會撞到 128，所以上限本身要容得下一整波。32 MiB 位元組預算不變（每則另計 256 位元組），8 條 DevTools 連線共用。仍會以 `limit` 中斷：一波超過 16,384 則、待送超過 32 MiB、單則超過 16 MiB。驗證：`cm_browser_bootstrap_unittests` 的 `CmBrowserDevToolsWire.OutputQueueTakesAFullReplayOnEveryConnection`；`crates/cm-daemon/src/browser/devtools_acceptance_console.rs` 的 console 測試設 `console_lines` 為 100、400 各跑一次，開啟頁面的那次工具呼叫也要成功（0.1.33 核心會失敗）。通過後再決定 daemon 是否保留清除 console 紀錄（`docs/mcp.md`）。
- [ ] Windows 以系統管理員身分執行時帳號瀏覽器無法啟動：開啟 UAC 時 Chromium 的 `MaybeAutoDeElevate()` 會經殼層以一般權限重開自己，新的那份沒有繼承控制與網路管道，啟動以 `IsolationUnavailable` 失敗。`scripts/browser/bootstrap/windows_elevation.py`（只在 Windows）在 `cm_browser::Initialize()` 驗證完參數後加上 `do-not-de-elevate`；`Initialize()` 位於 `BasicStartupComplete` 開頭，早於去提權，daemon 仍無法自行傳入這個參數。驗證：在已登入桌面的測試機，從系統管理員權限的工作階段執行 `scripts/browser/windows-runtime/elevated_smoke.ps1 -TestExe <cm_daemon-*.exe>`，預期 High 完整性下 `opens_and_closes_the_real_core` 通過並印出 `PASS an elevated (High integrity) account browser starts and closes normally`。

## 驗證界線

2026-11-06 的版本 2 變更通過新編原生元件的 95 項測試、7 份產品／版本傳遞來源的編譯器檢查，以及帳號升級、重開、匯入與相容性測試。完整 Chromium 重編仍受既有磁碟門檻阻擋，尚未驗證新版瀏覽器實際執行；已安裝 App 未更換，未發布，完整指紋驗收維持未通過。詳細結果在 `target/browser-fingerprint-v2-verification-20261106.json`。

產品測試涵蓋真實 daemon/client 的 RPC、事件與 snapshot、輸入驗證、沒有啟動 VM／代理流量、停止與刪除，以及暫存資料庫的身分穩定性、損毀拒絕、升級與匯入。session 管理測試使用明確的測試 adapter 驗證重複開啟、收尾失敗與並行狀態；不代表真的啟動 Chromium，也不代表真實 Cookie、歷史、指紋或作業系統網路隔離已通過。

前端預設 mock 同樣顯示核心未就緒，成功的瀏覽器狀態僅限測試明確啟用。2026-10-26 05:25 UTC 的早期接入測試曾將本機測試版安裝到 `/Applications/Claude Manager.app`，沿用既有簽章；4 個帳號、2 個代理及 8 個共用資料夾設定均保留，資料庫由版本 9 升級至 10。該次舊 App 與資料庫備份、安裝驗證位於 `target/mac-test-install-20261026T052558Z-71f085c8/`，未發布至伺服器；當時原生瀏覽器本體尚無法啟動，後續結果見下方正式核心驗證。

2026-10-26 UTC 的 macOS arm64 驗證：Rust 922 項通過、8 項既有環境測試略過；格式與 Clippy（全部 target、`-D warnings`）通過。前端 `pnpm check` 通過 Biome 742 個檔案、TypeScript 與 131 個測試檔案／666 項測試，`just gen-check` 通過。完整紀錄在 `target/browser-product-integration/`；Windows 產品編譯及實際原生瀏覽器驗收未執行。

後續原生實測證據：`target/ba-6e88f23b/` 的三個專用帳號完成指紋差異與重開穩定性、main／iframe／Worker／SharedWorker、Cookie／網站儲存／歷史隔離、獨立代理與切換、中斷及 IPC 中斷後回收。該次 PID 限定封包擷取共 165 筆，未觀察到 Core 直連、DNS、UDP 或 IPv6；此結論僅限該次擷取範圍。ServiceWorker 指紋尚未另行驗證。

最終正式核心的獨立測試頁實測在 `target/bi-d641b53c/`：不啟用診斷 gate／mock Keychain／CDP pipe，透過原生介面驗證 HTTPS、分頁、歷史、加密 Cookie、固定 Canvas 讀值與正常關閉重開。資料庫確認 Cookie 明文欄位為空、密文存在；關閉後 profile 的退出狀態為 `Normal`。最後受影響的 daemon 單元測試為 339 通過、5 略過，格式與 Clippy 通過；前端檢查維持 131 檔／666 項通過。

依使用者指示，後續自動驗證不再訪問 Claude 官網；Claude 登入、登入保留與文字對話由使用者自行驗證，不能算作已完成。2026-10-26 UTC 的 Windows SSH 複查仍逾時，Windows 實機結果維持未驗證。

2026-10-26 09:08 UTC 已把通過上述正式核心驗證的本機測試版安裝至 `/Applications/Claude Manager.app`。安裝後簽章、核心 manifest、App／daemon 啟動與四個帳號的瀏覽器入口均已確認；4 個帳號、2 個代理與 8 個共用資料夾保留，舊 App 及完整資料另有備份。安裝紀錄與驗證摘要在 `target/browser-controlled-spawn-checks-20261026/installed-native-verification.json`，未發布至更新伺服器。

語言、時區與定位的後續驗證在 `target/nr-3e5f90a7/`：四個專用帳號分別使用 en-US／New York、zh-TW／Taipei、de-DE／Berlin、es-419／Mexico City，每個帳號開啟兩次，再另做一次真實代理 GeoIP 與網頁定位比對，共九輪通過。主頁、iframe、DedicatedWorker、SharedWorker、ServiceWorker 的語系、日期／數字格式、冬夏時差及 Canvas 讀值一致，跨帳號 Canvas 不同；HTTPS 伺服器回傳的 `Accept-Language` 正確。ServiceWorker 使用單一限定網址的測試腳本攔截，其他 HTTPS 憑證驗證未改動。

定位允許、拒絕、重設後重新詢問及無座標時的錯誤均經實際瀏覽器驗證。真實代理位置查詢耗時約 5.96 秒，送入核心後與網站讀值相符，未要求主機定位。`target/ba-rgn-2a71/` 的三帳號完整回歸亦通過；本輪沒有重新取得全域封包擷取證據，不能把它當成新的全域流量保證。早期的簽章與首頁載入失敗紀錄保留於 `target/nr-3c7b9a21/`、`target/nr-57e12ab8/` 等目錄，後續完整重測通過。

2026-10-26 10:25 UTC 已將包含上述語言、時區與代理定位功能的版本更新至 `/Applications/Claude Manager.app`。最終安裝包的正式核心在 `target/bi-regional-candidate-6a72/` 通過繁體中文原生視窗、兩個 HTTPS 網頁、分頁、正常關閉重開及歷史保留驗證；不開啟診斷介面或 mock Keychain。網站與 Worker 的時區已隔離，原生歷史介面的顯示時間目前仍採主機時區。

本次更新保留 4 個帳號、4 組原指紋身分、2 個代理、8 個共用資料夾及原瀏覽資料，並保留舊 App 與新的完整資料備份。簽章、完整性與實際安裝包比對結果在 `target/browser-regional-20261026/installed-regional-verification.json`；原指紋資料表與安裝前備份的比對一致，資料庫完整性檢查通過。

已安裝版本在使用者完成 macOS 鑰匙圈授權後，實際透過帳號代理顯示 example.com 與 example.org。同帳號再次開啟沿用同一主程序，正常關閉後全部 helper 均回收；重開後原生歷史介面仍包含兩個網站，最後正常退出且沒有啟動 VM。證據在 `target/browser-regional-20261026/installed-browser-final.json`；過程未重新啟動 daemon、發送終止訊號、變更 Keychain ACL 或替換憑證。先前鑰匙圈延遲回覆的根本原因尚未確定，不能將後續成功視為已修正一項已知的系統問題。

2026-10-27 UTC 的擴充指紋驗證在 `target/fp-cjk-packet-b1d4f2/`：三個專用帳號共七次啟動，完成主頁、同源 iframe、DedicatedWorker、SharedWorker、ServiceWorker 及不同程序 iframe 的真實 API 比對，跨帳號不同、同帳號重開穩定。包含真實字型列舉／blob、自有遠端字型、靜音本機語音、專用假媒體裝置配對，以及 50 份 `system-ui` 中文字形像素檢查；假媒體僅存在於診斷核心。原生滑鼠、移動／調整視窗、縮放及全螢幕證據在 `target/fp-ui-ax-8fb27d/`，最終版螢幕與輸入來源保持相同；輔助使用的 primary action 仍未另行完成實機驗證。

本輪精確 PID 封包擷取歷時約 21.6 秒，共 183 筆封包，未觀察到 Core／helper 直接 TCP、UDP、DNS 或 IPv6 流量；代理中斷、恢復與 IPC 中斷亦完成驗證。封包範圍包含一個帳號第一輪的重複主頁及該擷取時段，不涵蓋全部帳號／realm，也不能證明 macOS 字型或語音系統服務完全沒有代為連網；完整指紋與全系統流量驗收旗標持續保留為未通過。第一次因等待期間增加 renderer 而被拒絕的擷取請求保留於 `target/fp-cjk-packet-8c91b4/`，沒有放寬程序範圍或改寫失敗結果。

最終正式核心在 `target/bi-cjk-final-3e8d0a/` 通過 HTTPS、繁體中文介面、DOM／Canvas／SVG 中日韓字形、同程序新增分頁、正常關閉重開、固定讀值及歷史保留驗證。Cookie 明文欄位為空且存在原生密文，網站儲存重開後保留，profile 以 `Normal` 退出；不啟用診斷 gate、mock Keychain、假媒體或 CDP。93 項原生測試全數通過；受影響 Rust 原生模組 45 項通過、5 項實機測試略過，格式與 Clippy 通過，桌面端維持先前 `pnpm check` 的 666 項測試通過，產品 UI／daemon 實際程式碼未變。

上述核心已更新到 `/Applications/Claude Manager.app`，保留原四個帳號、四組指紋種子、兩個代理、八個共用資料夾及全部既有資料。舊 App 與完整資料備份另行保留，安裝交易在 `target/browser-controlled-spawn-checks-20261026/install-20261027T050634Z-4268b641eb4e.jsonl`；安裝後背景服務與四個瀏覽器入口正常。使用者完成本次 macOS 鑰匙圈授權後，既有代理憑證讀取及出口位置測試成功，沒有修改 Keychain ACL；這不代表已修正視窗延遲的根本原因。本輪未自動造訪 Claude 官網，Claude 登入／文字對話與 Windows 實機驗收仍未完成。

2026-10-27（America/Los_Angeles）的後續本機測試版保留正常解析度、DPR 與瀏覽器版本。正式核心 165 項原生測試通過；`target/fp-8ba-supervised/` 的三個專用帳號完成七次啟動、98 個環境觀測，以及各 21 組虛擬媒體與 Canvas 轉移驗證。這是指定 API 的實測結果，不代表任意硬體測量均已唯一化。使用者明確暫緩真實相機／麥克風的三秒測試，未要求或修改相關權限；系統字型／語音服務連網隔離、Windows 與 Claude 登入仍維持未驗證，原有完整指紋驗收旗標不變。

同一份正式核心在 `target/pi165-persist-62bc1a/` 通過原生分頁、HTTPS、歷史介面、同帳號重複開啟、加密 Cookie／網站儲存及 Canvas 正常重開保留。原生全螢幕的主頁、同源與跨來源 iframe 共 18 個實際滑鼠目標、36 筆事件、144 個座標值逐項吻合；49 個觀測到的主程序與 helper 最後均正常退出。History 原檔曾出現唯讀鎖定及關閉後 CANTOPEN，原因未明；只對確認程序全退、無非空 WAL／SHM／journal 後的相同位元組快照完成 SQLite 檢查，不能把這項限制寫成原檔已成功查驗。

新版已安裝並開啟 `/Applications/Claude Manager.app`，原四個帳號、四組指紋身分、兩個代理與八個共用資料夾保留。安裝期間資料庫雜湊相同，新版啟動後全部 12 個資料表內容雜湊也一致；主介面可見四個瀏覽器入口，VM／工作階段為零且四個瀏覽器均未開啟。舊 App 與完整資料備份保留，未自動造訪 Claude 官網或發布更新；交易在 `target/browser-controlled-spawn-checks-20261026/install-20261028T061144Z-80d252168970.jsonl`，本輪紀錄在 `target/browser-fingerprint-completion-20261027/local-install-1793167430534640000/`。
