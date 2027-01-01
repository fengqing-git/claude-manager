# agy：帳號裡的 Google Antigravity CLI

`agy` 是 Google 的 Antigravity 命令列工具，帳號裡的第三家，和 Claude、Codex 並列；程式裡叫 `antigravity`。這份文件寫它在 Linux 裡的樣子、登入與額度、移除、對話怎麼跑、我們給它的工具、歷史對話、帳號副本，和看官方程式真的怎麼做的離線試驗台。

使用者裝在這台電腦上、給協作派話的 Antigravity（`HostAgentKind::Antigravity`，`docs/delegation.md`〈這台電腦上的 agent〉）是另一回事：登入、額度、設定都不相干。

## 程式從哪裡來

- 官方的程式，一個字不改。它不是自由軟體，我們沒有轉發的授權：不放進安裝包、不放進倉庫、也不放在自己的伺服器上。每個帳號的 Linux 自己從 Google 的網址下載（`THIRD-PARTY-NOTICES.md`）。
- 版本釘死：號碼、網址、大小與 SHA-512 都只寫在 `crates/cm-instance/src/agy/release.rs`，使用者不能選，它自己的更新也關掉。
- 壓縮檔 123 MB（arm64）、134 MB（x64），解開是單獨一個檔案，355、378 MB。

## 在 Linux 裡的檔案

| 路徑 | 是什麼 | 誰的 |
|---|---|---|
| `/usr/local/lib/cm/agy/<版本>/agy` | 官方的程式，可以有兩個版本並排 | root |
| `/usr/local/lib/cm/agy/current` | 指著現在用的那一版 | root |
| `/usr/local/lib/cm/agy/.download/` | 還沒下載完的部分，裝好就刪 | root |
| `/usr/local/libexec/cm/agy` | 啟動小程式（`agy-launcher`），App 只叫這一個 | root |
| `/usr/local/bin/agy` | 同一個小程式，給終端機用；那裡已經有別人放的就不動它 | root |
| `/usr/local/libexec/cm/agy-settings` | 檢查、修改 agy 的設定（`settings.py`） | root |
| `/usr/local/libexec/cm/agy-shell` | agy 跑每條指令以前，bash 先讀的檔：把指令放進有上限的那一組（`docs/host-builds.md`〈資源上限〉） | root |
| `/usr/local/libexec/cm/agy-plugin`、`agy-mcp`、`agy-guard`、`agy-guard.py` | 寫外掛的、啟動工具的、工具執行前先問的（見〈我們的工具、hook 與說明〉） | root |
| `~/.gemini/config/plugins/claude-manager/` | 我們自己的外掛，整個由 App 寫；每次開機和內容變了就整份換掉 | App |
| `/var/lib/cm/agy/key` | 使用者的 API 金鑰與網址，權限 600 | 使用者 |
| `~/.gemini/antigravity-cli/settings.json` | agy 自己的設定 | 使用者 |
| `~/.gemini/antigravity-cli/antigravity-oauth-token*` | Google 帳號的登入，agy 自己寫的。用真帳號看過，1.6.6 寫的是 `antigravity-oauth-token-unified` 和空的 `…-session`，裡面有信箱；App 只看在不在，不打開 | 使用者 |
| `~/.gemini/antigravity-cli/conversations/`、`brain/` 等 | 對話 | 使用者 |
| `~/.cache/cm/agy-modes/<對話程式的編號>` | App 的對話現在是哪種模式，中轉寫、hook 讀 | App |
| `~/.gemini/` 底下其他的 | 說明檔、技能、hooks、MCP，和 Google 別的程式共用 | 使用者 |

## 安裝與換版本

`keep.rs` 決定什麼時候做，`install.sh` 與 `unpack.sh` 做。分塊下載的 `pieces.sh` 和 Codex 是同一份（`crates/cm-instance/src/codex/`），改它就是改 Codex 跑的腳本，那邊有測試盯著。

1. 先看空間：壓縮檔剩下的部分加解開後的大小，再多留 200 MB，不夠就不下載。
2. 分塊下載，斷了從斷掉的地方接著來；SHA-512 不對就整份刪掉，絕不解開。
3. 解開後整份放好，再用使用者的身分、空的家目錄啟動一次 `agy acp`，看它答不答得出自己的版本。這一步不必連網，也不必登入。
4. 答得出來才把 `current` 換過去。答不出來就留著原來的那一版，下次再試，不重新下載。

沒有常駐的服務：換過去以後，新開的對話用新版，正在跑的用著原來的檔案。舊版等沒有程式在用了才刪（`files.sh` 的 `tidy`，每次開機和裝好以後看一次）。

## 啟動小程式

終端機和 App 的對話都經它。它用 `exec` 變成官方的程式，所以結束它就是結束 agy，自己不留東西；agy 開的命令不歸它管，只替它們設好 `BASH_ENV`，讓記憶體和 CPU 有上限。

- 一律帶 `AGY_CLI_DISABLE_AUTO_UPDATE=true` 與 `AGY_CLI_FORCE_FILE_TOKEN_STORAGE=true`。沒有後一個，agy 會先去找系統的鑰匙圈。
- `AGY_CLI_FORCE_FILE_TOKEN_STORAGE` 官方文件裡沒有寫，`agy --help` 和更新記錄也沒有別的設定可以代替。官方的更新記錄（1.5.27）說，沒有鑰匙圈或經 SSH 執行時，它本來就把登入存成檔案；這個變數只是讓它每次都這樣。不帶的話，帳號裡 Claude Desktop 和 Google Chrome 各自的鑰匙圈開著或關著，登入就可能存在不同的地方，終端機裡登入的對話找不到。換版本時再看一次有沒有寫明的做法。
- 存了金鑰、agy 的設定也說要用金鑰（`"modelProvider": "gemini"`），才帶 `GEMINI_API_KEY`；填了自訂網址再加 `GOOGLE_GEMINI_BASE_URL`。使用者自己把設定改回 Google 帳號以後，留著的金鑰就不會再交出去。外面留著的同名變數先清掉，不會混進去。
- 參數是 `acp` 時先檢查設定檔。讀不了，或有一條權限規則寫錯，就以 78 結束，標準錯誤的最後一行說是哪個檔案、哪裡不對；還沒裝好是 127。

agy 把自己的環境變數交給它跑的每個命令，所以模型跑一次 `env` 就看得到金鑰，對話紀錄裡也會有。

## 金鑰與登入

- 金鑰經標準輸入送進 Linux，不在命令列參數、記錄檔和錯誤訊息裡；存好以後只問得到「有沒有」和網址的主機名（`key.rs`、`sign_in.rs`）。
- agy 自己會在網址後面接 `/v1beta`，所以存的時候把結尾的 `/v1beta` 和 `/` 去掉。
- 要用金鑰，還得在 agy 的設定裡寫 `"modelProvider": "gemini"`；只給環境變數沒有用，`agy acp` 也不理命令列上的 `--settings`。存金鑰時一起寫，寫不成就整件退回，原來那把還在；做到一半斷電，下次存金鑰時先放回原來那把。刪掉時一起拿掉。
- 用金鑰的時候 `agy login`、`agy logout` 會被拒絕。要先試 Google 帳號、成功了再清掉金鑰，就寫 `agy --settings '{"modelProvider":""}' login`，旗標要在子命令前面。
- Google 帳號登入成功以後一律清一次金鑰，不管之前有沒有存：設定還說要用金鑰的話（例如帳號是從副本來的），`login` 會成功，`agy acp` 卻每段對話都說沒有人登入。清掉以前，問登入狀態得到的是「沒有」。

## agy 自己的設定

`settings.json` 只收嚴格的 JSON：有註解、是空的、不是物件，`agy acp` 都不說話，只當沒有設定（連權限規則一起），然後說沒有人登入。權限規則也一樣：`permissions` 的 `allow`、`ask`、`deny`（大小寫不拘）只要有一個不是文字清單，agy 就把整組規則丟掉，禁止的也不算，而且不說。所以由我們先檢查，說得出是哪個檔案，不替使用者改。要改的時候只動指定的幾個鍵，別的照舊；檔案是連結就改它指到的那一個。agy 每次啟動可能重排這個檔案，不要逐字比對。

## 帳號的 agy 現在怎樣

背景服務的 `crates/cm-daemon/src/agy/` 管每個帳號的 agy，方法是 `provider.*`（`cm-proto` 的 `provider_account.rs`），狀態在 `InstanceStatus.providers`。裝到哪裡、怎麼登入、哪裡不對、模型、額度都記在資料庫（`provider_accounts`），Linux 關著或背景服務重開以後照樣看得到。

- 只經官方的程式問 Google（`login --status`、`models`、`usage --json`），不讀登入憑證，也不照時間去問：有人打開畫面、說完一輪、或要開始對話時才問。同時問的算一次；額度最多一分鐘一次，模型一小時一次。Linux 開起來時只看裡面有什麼，不問 Google，所以在終端機裡登入的人要等下一次有人看才有名字。
- `problem` 是要人來處理的事：
  - **停用**（`suspended`）：Google 停了這個帳號的使用權。結束它的對話，之後什麼都不問 Google，直到使用者按「再試一次」、換一種登入或登出；一輪說完、設定檔壞了都蓋不掉它。用自訂網址的時候不算停用：中轉站說了同樣的話，也只當成一般的被拒，照原話顯示。對話、看狀態、讀模型、讀額度和登入都認得出它，用的是同一套認法（`cm_chat::agy::suspension_in`）。登入時才被告知的，那次登入失敗並說明停用和申訴的地方，帳號原本的登入照舊。我們自己沒有碰過停用；被停用的人在 [Google 的公開論壇](https://discuss.ai.google.dev/t/172869)貼過原話：「Eligibility check failed: PERMISSION_DENIED (code 403): This service has been disabled in this account for violation of Terms of Service. Please submit an appeal to continue using this product.」這一句認得出，畫面照原話顯示。裡面沒有申訴的網址，所以［打開申訴網頁］開的是 Google 收申訴的那一頁（`appealPage.ts`）；原話裡有 Google 自己的網址時，開的是那一個。
  - **金鑰被拒**（`keyRefused`）：換一把、按「再試一次」、或之後有一輪說得完，就清掉。用金鑰時 agy 說沒有人登入（`Authentication required`），也算這一種。自訂網址說的不擋新對話，因為它可能只是在說那一次。
  - **設定檔壞了**（`settingsBroken`）：說出是哪個檔案；改好以後下一次開始對話就清掉，不用按什麼。
- 登入的人換了（存金鑰、登入、登出、終端機裡換了人），`sign_ins` 加一，還開著的對話憑它知道要不要重開。
- 同時幾段對話平常是 2，使用者可以改成 1 到 12。

### 登入

- **金鑰**：Linux 沒開就先開，存好就回答，不先試；行不行，第一句話就知道。存好以後才清掉原來的 Google 登入。還沒存好的時候每個視窗都看得到（`signingIn.way` 是 `apiKey`），取消不了。
- **Google 帳號**：跑 `agy login`（`--no-browser` 就是拿代碼回來的那一種），從它印出的字裡取網址，只在帳號自己的 Google Chrome 裡開。沒有 Chrome 就先裝。agy 看 `DISPLAY` 或 `WAYLAND_DISPLAY` 有沒有設，決定要開瀏覽器還是改要代碼；帳號有自己的瀏覽器，但它的畫面只在開著的時候才有，Linux 平常不設這兩個，所以登入時帶 `DISPLAY=:0`。`BROWSER` 是 Linux 平常那個 `open-url`，真的會開在這個 Chrome 裡；agy 交給它的就是印出來的同一個網址，App 自己已經開了，就不再開第二次，取消以後、程式還沒結束的那一下也不開（`guest_browser/own.rs`）。App 還沒讀到網址以前，別的程式要開的 Google 登入頁先留著，知道不是同一個就補開。十分鐘沒人登入就放棄；代碼已經貼回來的，再給它一分鐘（貼完到登好大約要 8 秒）。成功以後才清掉金鑰，而且一律清（理由見〈金鑰與登入〉）；失敗或取消，原來的照舊。
- 一個帳號同時只有一次登入：後按的取代先按的，兩個視窗同時按也一樣。取代、取消、登出、改用金鑰時，都等前一個程式真的結束才往下做，免得它在最後一刻又把人登入。輪到誰，照按下的次序，按下的那一刻就排好（`agy/turns.rs`）。正在存金鑰或登出時按的登入也算後按的：照樣看得到，等前面的做完才開始，只有它自己結束時才從畫面上拿掉。登出先收對話再清登入，還在跑的 agy 才不會把登入寫回來。Linux 停了或背景服務停了就當作沒開始過，不顯示失敗。
- agy 用 Google 帳號時把那個帳號的 Google 專案代號留在 `cache/default_project_id.txt`，官方的 `logout` 不清。下一個人不該用到上一個人的專案，所以登出和改用金鑰時，App 刪掉這一個檔。直接換一個 Google 帳號登入時，等登入成功了才刪，而且只在檔案還是開始登入時那個樣子、登入的又不是同一個人的時候刪（比的是檔案的校驗值，專案代號不離開 Linux；原來是誰，看 App 最後一次知道的電子郵件，不知道就只比檔案）。官方程式什麼時候寫這個檔，官方文件沒有說，我們也沒有錄到：公司帳號的專案是登入時自己選的，可能那時就寫好了新的，所以變過的一律留著。沒登成或取消了，原來的照舊。有兩種很窄的情形會漏掉：開始登入時還沒有這個檔，登入途中原來那個人的對話才第一次寫它；或是刪掉以後，原來那個人的對話還在跑（一輪沒做完，或留著背景命令），又寫了一次。漏掉時，下一個人會用到上一個人的專案；因為不知道官方程式什麼時候寫，會不會真的發生也不知道。刪掉以後 agy 下次用到時自己再問一次。`~/.gemini/config/projects/` 裡可能有使用者自己的規則，不動。
- 找不到螢幕，或 `SSH_CONNECTION`、`SSH_CLIENT`、`SSH_TTY` 有一個設了（空的也算），`agy login` 會自己改成拿代碼回來的那一種，網址也換一個。所以是哪一種看網址裡的 `redirect_uri`：回到這台電腦的不用代碼，其他的都要。
- 沒登成的原因（`provider_sign_in_failed` 的 `reason`）：

  | `reason` | agy 1.6.6 說的 |
  |---|---|
  | `code`：代碼打錯、過期，或是另一次登入的 | `token exchange failed: oauth2: "invalid_grant" "…"`（另一次的代碼是 `Invalid code verifier.`）；貼的是另一次的整個網址時是 `oauth callback state mismatch` |
  | `refused`：在 Google 的頁面上拒絕了 | `access_denied`、`denied in the browser` |
  | `slow`：Google 收了，但太久沒有回答，這次登入作廢 | `Post "…:loadCodeAssist": context deadline exceeded` |
  | `other`：其他，例如沒有網路 | `… dial tcp: lookup …: Temporary failure in name resolution` |

- 登入成功時印 `Signed in as zoe@example.com (Antigravity Starter Quota).`，括號裡是方案；之後 `login --status` 印的括號是登入方式（`Google OAuth`），不是方案。所以在這裡登入的人才知道方案，在終端機裡登入的不知道。額度旁邊的方案（`ProviderQuota.plan`）也是這一個：它只在登入時聽得到，之後換了方案，要重新登入才會變。
- 網址、代碼和金鑰都不進記錄檔、資料庫、錯誤訊息和命令列參數；程式說的失敗原因裡，網址從 `?` 起剪掉。

### 額度

`usage --json` 有幾組、每組有哪些上限，都由 Google 決定：1.6.6 在最小的方案上只有一組 `Gemini Models`，裡面只有一週的上限（`gemini-weekly`）。認不得的整項略過，絕不當成「沒用過」。用金鑰的時候沒有額度，就說沒有，不寫 0。

## 移除

中途失敗（例如電腦上留的對話刪不掉），帳號就還有 agy：重新裝回來，登入要再做一次，可以再按一次移除。

`remove.sh` 結束還在跑的 agy，刪掉程式、我們放的檔案、金鑰和它的登入。`~/.gemini/antigravity-cli/` 裡的東西分四種：

| 是什麼 | 怎麼辦 |
|---|---|
| 使用者寫的：設定、快捷鍵、技能、配色主題（`themes/`）、狀態列腳本（`statusline.sh`） | 留著 |
| 對話，和終端機裡打過的每句話（`history.jsonl`） | 留著；要連對話一起刪時才刪，有檔案的 worktree 仍然留著 |
| 知道是 agy 自己的：登入、快取、記錄 | 刪掉 |
| 不認得的 | 搬到 `~/.gemini/removed-antigravity-cli/`（已經有了就加號碼），不刪；移除的結果會說搬到哪裡（`AgyRemoved::set_aside`） |

- 這幾份名單都在 `remove.sh` 裡。離線試驗台每跑完一個場景，就看 agy 有沒有在 `~/.gemini/`、`config/`、`antigravity-cli/` 這三層寫出名單上沒有的名字（`scripts/agy/names.py`），換版本時靠它。更裡面的看不到；場景沒做到的事會寫出什麼，它也看不到。
- `~/.gemini` 底下其他的一律不動。`antigravity/mcp_oauth_tokens.json` 是 agy 登入 MCP 伺服器用的，和 Antigravity 桌面 App 共用，所以也留著。
- `~/.gemini` 或 `antigravity-cli` 是連結或掛載的，就不進去刪：那可能是電腦上的資料夾。要刪對話時會直接說不行。

## 對話的程式

每段對話一個 `agy acp`，由一個小程式守著（`apps/desktop/guest/agy/keeper.py`，下面叫「守程式的」）。App 這邊開的只是通到它的路（`relay.py`）：路斷了，agy 和它正在做的事都不受影響。兩半的程式隨 App 走，每次開路時從標準輸入送進去，Linux 裡不必先裝什麼。

- agy 印的每一行都編號，從 1 數。App 說讀到哪裡，守程式的才放掉那之前的；重接時從下一行接著給，不漏、不重複。App 給 agy 的每一行也編號，斷線時只到了一半的不算，重接後整行再送一次，送過的不會送第二次。超過 960 KiB 的一行拆成幾段走。
- 沒人讀的行最多存 16 MB。滿了就不再讀 agy 的輸出，agy 自己會停下來等，等有人讀了再接著來，一行都不丟（試過：沒人讀 65 秒，之後 3000 段一段不少、順序不變）。單獨一行超過 64 MB 才會放棄那一行，並且說出是哪一行、有多大。
- 沒有人連著超過五分鐘，守程式的就結束 agy，自己也走。
- 同時幾段（`programs.rs`）：滿了就請閒著最久的那一段讓出位子，它的程式先結束，下次說話再開；在做事、在等人、背景還有命令的不請。都在忙時，從來沒開過的對話回 `chat_limit_reached`；以前開過的（讓出過位子的、背景服務重開以後的、從清單裡打開的）不結束，等有位子再開，說的話留著到時送（`ChatHost.recovery` 是 `waitingForPlace`）。大致照先後：一段新對話若在前三十秒內就開始等人讓位，可能先輪到它。
- 換了登入的人以後，下一輪一定先換程式再開始，不用前一個人的額度：排著的、新打的都算。正在跑的一輪照樣跑完，但不再往裡面插話，那些話留到下一輪。背景還有命令時程式留到那時才換，命令跟著結束。路斷著時說的話，等路接回來再看一次有沒有換人，換了就不給原來的程式。只有一種照不到：換人以前已經插進那一輪、agy 還沒讀到的，仍然算在前一個人身上。
- 對話結束了，agy 可能還沒走完；它開著就可能把登入再寫回來。所以登出和停用要等這個帳號的 agy 都走了才往下做，最多等三十秒（`outlived.rs`）。到時還有沒走的（例如對話的資料夾已經不共用，一時連不到守程式的），登入照樣先清掉，它不再算在同時幾段裡，App 接著試，要聽到守程式的說收完了（`ended`）才算，中轉半路斷掉的不算；Linux 停了就不再試，免得又把它開起來。等它真的走了，再清一次登入，後來新開的對話不用等。這中間在這裡登入過、正在登入、或已經換了別人的，就不清。分不出來的只有一種：在終端機裡用同一個帳號又登入了，會跟著被清掉。
- 結束時先關 agy 的輸入，它會自己停下並收掉它開的命令；不聽的，約四秒內強行結束。之後再把同一個標記底下還在的程序一次收完，轉到背景的、用 `setsid` 脫離的都算。守程式的自己被強行結束時，由另一個程序收。
- 守程式的照吩咐走完，中轉說一聲收完了（`ended`），那個位子就空出來。路已經斷了、沒聽到這一聲的，App 另開一個中轉去收，聽到才算（`left.rs`）。資料夾沒答應、設定檔讀不了，是中轉自己說的，那時還沒有守程式的，不用收。
- 守程式把存著的金鑰從每一行裡遮掉，只有使用者自己打的話原樣留著，那是認得出同一句話的唯一辦法。換掉或清掉的舊金鑰沒有人再存著，重講過去的對話時靠樣子認：`GEMINI_API_KEY` 後面的值，和 Google 金鑰固定的樣子（`AIza…`、`AQ.…`，`masks.py`；後一種是網上的人說的，官方文件沒寫）。模型在自己的話裡單獨講出一把舊的、又不是 Google 樣子的金鑰，就認不出來。

後台重開或更新時，帳號的 Linux 會跟著停（`docs/architecture.md`），所以那時 agy 也停了，對話從紀錄接回來。上面說的「程式接著跑」是指後台還在、只有路斷掉的時候。

### 別處也開著同一段對話

agy 只在打開時讀一次對話檔（`conversations/<編號>.db`），之後照自己記得的寫。兩個程式同時開著同一段，後寫的會照步數一步一步蓋掉先寫的，沒有任何提示：問的那句不見了，蓋剩的半段還會接在不相干的回答後面（場景 `beside`）。

- App 自己：同一段只有一個守程式；在 App 裡「在終端機繼續」時先收掉這邊的，再開那邊的（`Elsewhere`）。
- 使用者自己在終端機打 `agy -c`：攔不住，但看得出來。一輪說完以後 agy 不再寫東西，所以閒著時內容變了就是別人寫的。守程式在閒下來一秒後記住內容（`beside.py`），下一句要送之前比一次；變了就不收，說 `stale`，執行者重開程式，把別處說的讀進來，再送那一句。只打開、沒說話的終端機不會讓它重開。
- 要比內容，不能比大小和時間：agy 閒滿 30 秒會把檔案關上，旁邊的 `-wal` 併進主檔再刪掉，兩個檔的大小、時間都變，內容沒有變。之後就不再碰了：閒滿八分鐘再送，照樣收下，沒有當成別人寫過。比的時候照 SQLite 公開的格式，把 `-wal` 裡已經寫完的頁算進去；檔案沒被碰過就不用再讀。一般的對話讀一次不到 20 毫秒，50 MB 約三分之一秒。
- 認不準就算變了：檔案讀不了，或 `-wal` 裡有不寫明屬於哪一份的頁（SQLite 一次寫很多、又退回一部分時會留下），都重開一次。agy 閒著時自己說了話，要重新記以前也先比一次。
- 光比內容還有兩種時候認不出來：一輪結束到記住內容以前（約一秒，路正好斷著就到接回來為止），和背景還有命令的時候（它一直印東西，agy 自己就會寫檔，所以那時不比）。所以每一句要送以前，守程式的還看 agy 自己的記錄 `transcript.jsonl` 裡有沒有不是從這裡送的人話（`spoken.py`，場景 `spoken`）：
  - 人說的話在那裡有自己的一種（`USER_INPUT`），模型一拿到就寫，哪個程式說的都一樣，說完馬上被強行結束也在。背景命令、子代理、計時器都是別的種類。
  - 守程式的記得自己送過哪幾句，照開頭約 450 個字認；太長的 agy 只留頭尾各約 2,000 位元組，控制字元不留；計劃模式裡 agy 會去掉頭尾的空白、在前面加「/plan 」，兩種樣子都認。認不出的就是別處說的，照樣說 `stale`，背景的命令跟著那個程式結束。
  - 認出一句，前幾輪裡還沒出現的就不會再出現了（剛說完馬上按停的，agy 從來不記），一起忘掉，免得以後把別處說的同一句當成自己的。同一輪裡的不忘：一次讀到好幾句插話時，agy 寫下的次序會亂。
  - 沒來得及讀的插話，agy 會留到下一個程式的第一句旁邊才寫，帶著原來的時間；比開程式還早的先略過，不拿來認。引擎也會把那一句再送一次，所以模型在同一次請求裡會看到兩遍。這是故意留著的：agy 補不補寫看不準，不送就可能丟。
  - 使用者自己的 hook 用 `injectSteps` 的 `userMessage` 塞進去的話，也記成人說的。agy 會當場用 `user_message_chunk` 說出來，所以照它認；載入對話時重講過去也是用它，那些不算。我們送的話它平常不這樣說，只有停止時還有插話沒讀到，下一句才會被說回來：和還沒出現的某一句相同就不再記。
  - 正在跑的一輪不為這個打斷，等下一輪要開始再換。只有模型已經說完、在等它留下的命令或子代理時，別處說過話以後再插進來的那一句會換程式。
  - 沒有這份記錄、或哪天換了寫法，就只剩比內容和看鎖。在終端機裡退回幾句、沒說新話就離開的，記錄裡看不出來，仍然靠比內容。
- 終端機裡只是開著、還沒說話時，內容沒有變，可是它已經讀過了，之後一說話就會蓋掉 App 這邊的。所以每一輪開始以前，守程式的再看一眼 `presence/<編號>.lock` 有沒有別的程式鎖著（終端機裡的 agy 開著就一直鎖，`agy acp` 從來不鎖）：鎖著就不收，一樣說 `stale`，那句話留著，執行者重開時由 `Elsewhere` 回 `conversation_in_use`。看不出是誰鎖的也當成別人。已經在跑的一輪不打斷，可是終端機開著的時候也不再插話進去：終端機一說話，插進去的那句和它的回答就從 agy 的對話裡沒有了。守程式的替 agy 回一個「這一輪不收」（`-32097`），那句話回到 App 裡等著，命令和子代理照跑；這一輪完了再送，那時終端機還開著才停在 `conversation_in_use`。路斷著時說的話，App 在路接回來、送出去以前把「要開始一輪」再說一次，守程式的才會照樣看。路斷著時插進一輪的話，那一輪在接回來以前已經跑完了（送過的都有了回答），也當成要開始一輪來看；`stale` 排在還沒讀的那幾行後面，App 先聽到那一輪怎麼結束的。只剩一種看不到：那一輪在背景留著命令，agy 要等命令跑完才回答，這時插進去的話不看鎖，終端機那邊說過話的仍然看得到。`Elsewhere` 說沒有、守程式的卻連著兩個都還沒收下一句就說 `stale` 時，不再重開，一樣停在 `conversation_in_use`。
- 還有一個空檔：終端機裡的 agy 啟動後約 1.3 秒才鎖。這時從 App 說的話照樣送出去，之後會被它蓋掉。

### 一輪沒做完時它怎麼說

agy 沒有哪個欄位說出錯：錯誤是回答裡的最後一步，這一輪照樣以 `end_turn` 結束（場景 `errors`）。「⚠ 」後面多半是 `agent executor error: …`，帶著服務的回應；有些換成一句話，是 agy 自己的，或服務要它說的（錯誤的詳細資料裡有 `uiMessage`），所以什麼話都可能。我們認樣子，不認句子（`crates/cm-chat/src/agy/failure.rs`）：

- 單獨一步，原文以一個換行和「⚠ 」開頭，以一個換行結尾。模型自己的話開頭一般沒有換行。重講過去時原文一字不差。
- 後面沒有用量。有用量就是服務算過的回答，是模型自己這樣寫的。
- 分不清的只有一種：使用者自己填的服務不報用量，模型的回答又恰好整段以一個換行和「⚠ 」開頭、以一個換行結尾，那和真的出錯一字不差，也會當成沒做完。很少見，話照樣看得到。

再照字眼分，由上往下，先中先算：

| 服務回什麼 | agy 說什麼 | 我們當成什麼 |
|---|---|---|
| 帳號被停用（403） | `This service has been disabled in this account for violation of Terms of Service. …`，空一行，`Submit Appeal: 網址` | 停用，之後什麼都不往外送 |
| 太忙：`MODEL_CAPACITY_EXHAUSTED`、`RATE_LIMIT_EXCEEDED`（429、503） | `Our servers are experiencing high traffic right now, …`，括號裡是錯誤本身；或 `No capacity available for model … on the server` | 太忙，引擎給出去的話以 `Overloaded · ` 開頭；括號裡寫著 `exhausted your capacity` 或 `exhausted your quota`、又說要等超過五分鐘的，算額度用完 |
| 登入失效、金鑰不對（401、400） | 多半是 `agent executor error: …` | 要重新登入、金鑰被拒 |
| 額度用完：`QUOTA_EXHAUSTED`、`INSUFFICIENT_G1_CREDITS_BALANCE`、`PREPAID_BALANCE_EXHAUSTED`（429） | `You have exhausted your quota on this model.`、`… Your quota will reset after 1h0m0s.`、`Your AI credits balance is too low to continue.`、`Your organization is out of prepaid AI credits. …` | 額度用完，說了多久就記下，排著的話留著 |
| 連不上、被掛斷；等到逾時（504） | `There was a network issue connecting to the server, …`；`The request timed out …` | 沒連上，以 `Connection lost · ` 開頭 |
| 憑證不對 | `Unable to establish a secure connection due to a TLS certificate error. …` | 憑證的問題，以 `SSL certificate error · ` 開頭 |
| 其他：要驗證身分（`VALIDATION_REQUIRED`）、地區不支援…… | `Verification Required`、`This feature is not available in your location.`，什麼話都可能 | 沒做完，原樣給人看 |

協作裡只有以 `Overloaded · ` 和 `Connection lost · ` 開頭的會自己等一等再試，所以服務自己寫的話碰巧這樣開頭時，前面留著「⚠ 」。

名目照 Google 公開的程式和 agy 程式檔裡的寫，在離線試驗台上一種一種回給它看；沒有真的用完過額度、也沒有真的被停用來核。

### 信任的資料夾

`agy acp` 從來不問就跑資料夾裡的 hooks 和 MCP，所以由我們在開程式以前問。答應過的記在 agy 自己的設定 `~/.gemini/antigravity-cli/settings.json` 的 `trustedWorkspaces`，和它的終端機畫面同一份：一個絕對路徑的清單，只認一字不差的路徑，上一層答應過不算。我們多認一種：`<專案>/.claude/worktrees/` 底下的 worktree，跟著專案算（`trust.py`）；要開新的 worktree 時，分頁不管在專案的哪一層，問的和記的都是整個專案，因為 worktree 裡是整個專案的 hooks 和 MCP。設定檔讀不了就不開，說是哪個檔案。

官方文件說那份清單由它自己加（<https://antigravity.google/docs/settings/>）。1.6.6 只有終端機畫面會問、會加：`agy --help` 和 `agy acp --help` 裡沒有加一個資料夾的旗標或子命令，`agy acp` 自己也不問，所以由我們寫，只加人剛答應的那一個。每次換版先看這兩份說明，哪天有了就換過去。

協作的對話沒有人在看，開到一半問不到人，所以在選由誰做的時候就先說清楚、按下去才算（`docs/crew.md`〈替人答應資料夾〉）。

### 量到的

官方的 1.6.6，在離線試驗台上：

| | |
|---|---|
| 記憶體 | 剛開 125 MB，說了 60 輪約 300 MB，重開後約 150 MB |
| 重開一段 60 輪的對話 | agy 自己 1.1 到 1.6 秒，連中轉一起 2.9 秒；Linux 剛開機後第一次約 7 秒 |
| 閒著時的 CPU | 十秒裡 0.02 到 0.08 秒 |
| 照規矩結束 | 0.3 秒 |

- 對一個還活著的程式再 `session/load` 同一段對話，會停掉它正在做的一輪，也殺掉它背景的命令。所以路斷了只接回原來那個程式，不重新載入。
- 命令印出不是 UTF-8 的東西，agy 轉給我們時已經是合法的 UTF-8。載入一段對話時，單獨一行可以有 4 MB。
- 磁碟滿了，agy 會自己結束。

## 我們的工具、hook 與說明

全放在一個自己的外掛裡：`~/.gemini/config/plugins/claude-manager/`（`crates/cm-instance/src/agy/plugin.rs`、`plugin.py`）。放進去就算啟用，不問人；使用者自己的 `mcp_config.json`、`hooks.json`、`GEMINI.md` 一個字都不動。

| 檔案 | 是什麼 |
|---|---|
| `mcp_config.json` | 我們的工具，和使用者在 App 裡給帳號加的 MCP |
| `hooks.json` | 每次用工具以前叫 `agy-guard` |
| `rules/claude-manager.md` | 在這個 Linux 裡怎麼工作（`plugin-rule.md`）；子代理也讀得到。換編譯的地方時重寫，開著的對話說的還是舊的那句，擋不擋則馬上照新的 |
| `claude-manager.json` | 哪些工具在 App 的對話裡不必問人，和 Claude、Codex 同一份規則；也靠它認得這個資料夾是我們的 |

- 內容變了就整份換掉：先在旁邊寫好，再和原來的一次對調，斷在哪裡都只會是整份舊的或整份新的。別人放在同一個位置的東西、連到別處的資料夾都不碰，那時就沒有外掛。
- 使用者用 `agy plugin disable claude-manager` 關掉，就一直關著，App 不替他打開。每次開對話的程式以前看一眼（`plugin.py look`）：沒有在用，就在對話裡說一句，計畫模式也不給選。計畫模式裡每次送話以前，中轉再看一眼（`guest/agy/modes.py`，約 25 毫秒）：agy 每一輪都重讀設定，對話開著的時候也可能被關掉。那時這句話不交給 agy，退回來等人決定。五秒內看不出來（電腦太忙）也不交，但計畫模式照舊選著，再送一次就會再看。關著的時候，人每送一句，引擎請中轉再看一眼（`_claude-manager/look`，中轉自己答，不到 agy 那裡）：開回來了，計畫模式就又給選。人本來選的是計畫模式、因為關掉才讓開的，那句先等這一眼：開回來了就回到計畫模式再送；還關著才照畫面上的一般模式送；看不出來就留著，請人再送一次。人還沒說話以前，App 自己的話（子對話的回報之類）也不先送；再來一句就再看一眼，開回來了就一起照計畫模式送。人選過別的模式的，不等也不留。存檔和結束以後記著的照計畫模式寫，下次打開還關著就再讓開一次；還在跑的時候說的是真的在用的模式，它開的子對話跟著那個。agy 正在跑的程式不用重開，下一輪就又有工具、又問 hook（場景 `ownplan`）。`agy plugin uninstall` 刪掉的，下次開機又會有。
- 移除 agy 時連這個資料夾一起刪；`config.json` 裡「外掛開著」那一筆是 agy 自己寫的，留著。App 關掉時不必做什麼：Linux 也停了。

agy 不照我們的外掛走，自己一個字都不說。`look` 認得下面這些，看不懂的一律當成沒有在用（場景 `hidden` 逐個試過）：

- 使用者關掉它（`config.json`），或他自己的 `hooks.json` 關掉同名的 hook、`plugins.json` 排除它。
- 專案的 `.agents`、`.agent`、`_agents`、`_agent` 裡有一樣的設定。agy 讀這些檔比 JSON 寬：可以有註解、多一個逗號，`Enabled` 大寫也算。
- 另一個外掛的 `plugin.json` 也叫 `claude-manager`，資料夾叫什麼都一樣；或另一個外掛的 `hooks.json` 關掉我們的。`plugins.json` 可以指到別處的資料夾，那裡也看。
- 我們自己的檔案被改過。

### 工具

- 名字：agy 把外掛裡的伺服器叫成 `<外掛>_<伺服器>`，所以是 `claude-manager_host` 這種，畫面上仍照 Claude、Codex 的叫法。伺服器名只留英文字母、數字、`_`、`-`，最多 32 個字；agy 收得下別的，但那種伺服器一個工具都不給。
- 經這台電腦的伺服器都由 `agy-mcp` 啟動（寫成網址的由 agy 直接連，網址和標頭寫在外掛的 `mcp_config.json`，所以終端機裡的 `agy` 也用得到）：先走到 agy 自己的資料夾（外掛的伺服器從外掛的資料夾啟動），拿掉環境裡的金鑰，再把 `CM_AGY_CHAT` 換成 `CM_CONVERSATION`。背景服務靠它知道是哪一段對話叫的，認不出來就拒絕（`crates/cm-daemon/src/mcp/codex/conversations.rs`）。協作的 `task`、`crew` 和人自己的對話才有的 `cm`（開子對話）每段對話的清單裡都有，不該有的連不上；終端機裡的 `agy` 沒有它，所以拿不到只給某段對話的工具。
- 外掛裡的 `timeoutSeconds` 放到 100000，跑多久都等得到（試過 195 秒）。
- 只有某個專案才有的伺服器不在外掛裡，隨 `session/new` 給那段對話（`mcp/agy/opening.rs`）。agy 對這種只等 180 秒，改不了；和使用者自己設定裡的同名時，用使用者的。`sse` 的沒有給，因為沒有試過。
- 協作的對話拿不到工具就不開，和 Codex 一樣；人的對話照開，畫面說工具沒準備好。

### 擋編譯、擋改檔

`agy-guard`（`crates/cm-instance/src/builds/agy_guard.py`）在每次用工具以前跑，做三件事：計畫模式裡擋住會改東西的；該在電腦上編的擋下來，說改用哪個工具（`docs/host-builds.md`）；我們自己的工具在 App 的對話裡不必問人。擋下的不會讓整輪停住，模型聽得到理由，接著做別的；按「拒絕」才會停。

agy 的計畫模式自己只是一句提示，什麼都不擋。hook 也聽不到現在是哪種模式，所以：

- App 的對話：中轉把 `session/set_mode` 交給 agy 以前，先寫進 `~/.cache/cm/agy-modes/`，hook 讀那裡。
- 終端機的 `agy`：看使用者的話是不是帶著 `/plan`。子代理沒有這句話，跟著它的主對話算。
- 計畫模式裡，不認得的命令和工具都算會改東西；agy 自己的計畫檔可以寫。命令照名單放行（`builds/looking.py`）：程式、參數、引號、轉向裡有一樣不認得就擋。子代理要自己的工作區（`Workspace` 不是 `inherit`）也擋，那會在專案裡留下分支和資料夾。
- 電腦上和 SSH 的命令，在計畫模式裡只看的也照常問人；別的模式和 Claude、Codex 用同一份不必問人的名單。
- agy 看到 hook 出錯、超時、或答的不是一份 JSON，就當作沒有意見，照跑。所以 `agy-guard` 外面還有一層 sh：裡面的程式壞了，計畫模式照樣全部擋下，並說是檢查壞了；編譯那一半則放行，和另外兩家一樣。

擋不住的：

- 使用者自己加的 MCP 工具。計畫模式裡照常先問他，他答應了就會執行。
- 開子對話、傳話給子對話（`cm` 的工具），和 Claude、Codex 一樣：先照規矩問人，開出來的不會比開它的那段寬，所以也在計畫模式裡。早先開的那個，照它自己的模式。
- 終端機裡的 `/goal`；在 App 的一般模式裡自己打 `/plan`。這兩種 agy 都不說是在計畫。
- 不在計畫模式時，`run_workflow` 的腳本裡跑的編譯。
- 外掛沒有在用的時候，全部擋不住：App 不給計畫模式，但終端機裡的 `agy` 沒有人看。一輪開始以後才被關掉，那一輪也來不及。
- 使用者可以只關一個伺服器（`agy mcp disable claude-manager_host`）。他自己的 `mcp_config.json` 裡如果有一個就叫 `claude-manager_…`，叫到的是他的那個。
- 名單上的程式被換掉：使用者在自己的 shell 裡把 `ls` 設成別的東西，或 `PATH` 前面有同名的程式。

## 歷史對話

清單、看過去、刪除、倒回，都在 `crates/cm-daemon/src/agy/conversations/`；Linux 裡問 agy 的那一半是 `crates/cm-instance/src/agy/conversations.py`，每次從標準輸入送進去，在裡面開一支短命的 `agy acp`。

- **清單**：有人看著清單時，最多每分鐘問一次 Linux「有沒有變」（只看檔案的大小和時間，不開 agy），變了才開 agy 問 `session/list`。使用者在終端機裡開的也在，第一次看到時記進資料庫（`provider_conversations`）。沒人說過話的、子代理的不列。Linux 停著時用資料庫裡的，不會為了清單開 Linux。
- **名字**：在 App 裡改的名字存在 App 的資料庫，agy 沒有改名的介面；所以終端機裡看到的仍是 agy 自己取的。
- **金鑰**：清單上的標題和第一句話先遮過才進資料庫，和聊天裡同一個遮法（`masks.py`；App 自己開著的由 `without_agy_keys` 遮，兩邊有測試比對）。用自訂網址時，金鑰可以是任何樣子，而 App 這邊不留金鑰，所以不自己寫第一句話，等 Linux 遮過的讀回來才有。看過去時，使用者自己說的話照原樣，因為 App 靠它認出是哪一句。
- **看過去**：agy 只能整段重講，不能只要一頁。App 每次看一段沒開著的對話，先問它有沒有變，變了就整段讀進留底（`<帳號資料夾>/agy-conversations/<編號>/`），再從留底一頁一頁給。App 自己剛說過的也重讀一次：在終端機裡 `/rewind` 退掉幾句、沒說新話就離開，agy 的記錄一字不變，只看得出檔案動過（場景 `silentback`）。Linux 停著、沒登入、被 Google 停用時照樣看得到，畫面會說留底到什麼時候。終端機裡說過的，兩分鐘沒動靜就在背後讀進來，一次一段、最多最近的 50 段。App 自己開著的由執行者記，這裡不碰。
- **沒說完的半句**：模型說到一半被停下，agy 自己留著那一步（記錄裡是 `ERROR`），但 `session/load` 不再講它，終端機裡接著說過也一樣（場景 `stopped`）。所以 App 把那一步和它前面那句話記在一起（`said.jsonl` 的 `cut`），重讀時放回原位；agy 講了那一步，就用 agy 的。說的過程中每秒存一次（`saying.jsonl`），後台被強行結束也只少最後一秒。這半句只給人看，不會送回給 agy，它接下去時並不記得。寫下以前先遮掉 Google 樣子的金鑰；自訂網址的金鑰可以是任何樣子，模型剛好在這半句裡分幾段講出來時認不出。只有一個角落會漏掉半句：後台被強行結束以後，有人在終端機裡只貼圖片、不打字，agy 不講那一句，對圖片的回答就會被當成把半句重說了一遍。
- **刪除**：先在資料庫記下「要刪」，再刪 Linux 裡的，最後刪留底。Linux 停著或中途斷掉，下次開機接著刪完；這中間清單上已經沒有它。終端機正開著的不刪，說清楚是終端機佔著；別的程式（例如編輯器自己的 agy）開著的也不刪，只說有另一個程式開著。
  - **看不出來的一種**：別的 `agy acp` 不鎖檔案，閒著 30 秒會把檔案關掉，之後沒有辦法知道它還開著那段對話（場景 `idleopen`）。這時刪得掉；那個程式再說一句，agy 照樣回答，檔案不會回來。終端機不受影響，它一直鎖著。App 自己開著的由 App 自己知道，也不受影響。
- **倒回、從這裡分出**：agy 從那句話以前的一步複製出新的一段，再接著說。發送時間和圖片由 App 帶過去，原來那段不變，檔案不退回。終端機開著時不複製。
  - 步號會重複（在終端機裡退回過），所以複製前先比那一步的時間：比使用者看見它的時候還新，就不複製，請人重新打開這段對話再按一次。
  - 複製完的檢查沒過、超過 28 秒（畫面自己等 30 秒），或等的人已經走了，剛複製的那份會收回。Linux 正好在這幾秒裡關掉時收不回，清單上會多一段。
- **太長的**：一段對話重講超過 60 MB 就不讀，畫面說太長；記住當時的樣子，沒有人再接著說以前不在背後重試。
- 在終端機裡刪掉的，清單下次就沒有；留底再放 30 天才刪。只有確定檔案不在才算刪掉：資料夾沒有權限、連結指向不在的地方、Linux 停著、讀到一半斷掉，清單和留底都保持原樣。

### 刪一段對話清掉哪些地方

`agy conversations clean --yes <編號>` 只刪 `conversations/` 裡的檔案。說過的話還留在別處（場景 `deleting`），我們接著清：

| 哪裡 | 怎麼辦 |
|---|---|
| `brain/<編號>/`，子代理的也是 | 整個刪掉 |
| `history.jsonl` 裡這段對話打過的字 | 刪掉那幾行 |
| `cache/` 裡提到它的 | 去掉那幾筆，去不掉的整個檔案刪掉，agy 會重做 |
| `log/` 裡提到它的，和印出使用者打的字的那幾行 | 換成一樣長的空白：正在寫這個檔案的程式會從原來的位置接著寫 |
| `conversation_summaries.db` | `clean` 刪了列，字還留在檔案裡，所以再 `VACUUM` 一次 |

從這段分出去的對話是完整的一份，不受影響（場景 `deleting_forks`）。

### 官方文件沒寫、我們用到的

每次換版先跑 `history`、`longpast`、`keylist`、`unreadable`、`deleting`、`rewinding`、`failedturn`、`takenback`、`silentback`、`stopped`、`idleopen`、`deleting_forks`、`spoken`、`errors` 這幾個場景。

| 是什麼 | 為什麼要 | 有沒有寫明的替代 |
|---|---|---|
| `brain/<編號>/.system_generated/logs/transcript.jsonl` | 每一步的時間，和第一句話。`session/load` 重講時不給時間 | 沒有。讀不到時對話照樣看得到，只是沒有各自的時間。在終端機裡退回以後它接著往下寫，步號會重複，所以只算最後那一輪（場景 `takenback`）。對話的程式也靠它認出別處說過的話（場景 `spoken`，見「別處也開著同一段對話」） |
| `presence/<編號>.lock` 上的鎖 | 看終端機是不是正開著這段對話 | 沒有。`clean` 自己不看，正在用的也刪得掉 |
| `brain/<編號>/.system_generated/subagents/` | 刪一段對話時，連它的子代理一起刪 | 沒有 |
| `history.jsonl`、`log/`、`cache/`、`conversation_summaries.db` | `clean` 以後話還在裡面 | 沒有 |
| `session/fork` 的 `_meta.jetbrains.air.fork.messageId` | 從中間的一步複製。不帶它就是整段複製 | 沒有。複製完會重讀一次，帶到了下一句話的回答就刪掉、說不行，不會拿錯的一段接著說。它複製到那一輪結束為止，出錯那一輪的錯誤也在裡面（場景 `failedturn`） |

## 帳號副本

`~/.gemini` 底下只帶走名單上的（`assets/cm-archive-copy.py` 的 `GEMINI_FILES`、`GEMINI_FOLDERS`）：說明檔、技能、規則、hooks、設定、配色主題、狀態列腳本。不在名單上的一律不帶，所以登入檔換了名字或位置也不會跟著出去；對話和 Codex 一樣不帶。我們存的金鑰不帶。

- `config/mcp_config.json` 故意不帶：使用者自己加的 MCP 伺服器在那裡，金鑰常常就寫在裡面。
- `config/config.json` 不帶：Google 的幾個程式共用的權限規則寫在那裡，和別的東西放在一起。**寫在那裡的「拒絕」規則，在副本裡就沒有了**，`config/projects/` 裡各專案的也一樣；匯出畫面和 `cm account-archive export` 會先說。「我們的外掛被關掉」也記在那裡，所以到了新的地方是開著的。寫在 `antigravity-cli/settings.json` 裡的還在。
- 子代理的工作樹在 `antigravity-cli/worktrees/<對話>/subagent-…/`，對話關了也還在，沒提交的變更只在那裡。不帶走，匯出前先問（`provider_worktrees_left_out`）。
- `config/plugins/` 不帶：別人的外掛和我們自己的（`claude-manager/`）都在那裡，裡面會有金鑰。我們那一個到了新的地方，下次開機由 App 重寫；使用者自己加的要重新加，匯出畫面和 `cm account-archive export` 會先說。
- `config/global_workflows/`（工作流程）和 `config/sidecars/`（自動任務）也不帶，匯出畫面和 `cm account-archive export` 會先說。
- 不帶的只是 agy 自己存的登入。在帳號的 Chrome 裡登入的 Google 是 Chrome 的資料，照舊跟著副本走，匯出畫面會說。
- Linux 的系統日誌（`/var/log/journal`）照舊跟著走，只有帳號有 Codex 時才不帶（理由見 `cm-daemon/src/account_archive/README.md`）。agy 用 `sudo` 執行過的命令，整行會記在裡面，和 Claude 一樣；App 自己不把金鑰和登入寫進日誌。
- 我們放在 Linux 裡的都不帶（`/usr/local/lib/cm/agy`、`/usr/local/libexec/cm/agy*`、`/usr/local/bin/agy`、`~/.cache/cm/agy*`），裝回來時重新放。
- 登入在系統的鑰匙圈裡時（只有不經我們的小程式啟動的 agy 會放進去），整份副本不做（`provider_sign_in_in_keyring`），因為鑰匙圈裡的東西拆不開；要到當初登入的那個程式裡登出。
- 移除時搬到 `~/.gemini/removed-antigravity-cli*/` 的不帶，誰的 agy 都一樣：裡面可能有登入。
- 以上說的是 App 放過 agy 的帳號，拿掉以後也算（`provider_accounts` 的那一列還在，見 [data-model.md](data-model.md)）。App 從來沒放過、使用者自己裝的，整個跟著副本走，和 0.1.73 以前一樣；有登入的先說一聲（`provider_sign_in_goes_along`），在鑰匙圈裡或是一個檔案（`antigravity-oauth-token*`）都一樣。兩種都不讀內容：鑰匙圈只看有沒有它的名字，檔案只看在不在、是不是空的。

## 同一段對話只開在一個地方

agy 是一段對話一個程式。App 開的（`agy acp`）和終端機裡的互不知道，誰都不攔誰：兩個一起開著同一段，後寫的會把先寫的那幾句悄悄蓋掉（1.6.6，離線試驗台看到的）。一個結束了再開另一個就沒事，兩邊說過的都在。所以由 daemon 把關，同一段同一時間只開在一個地方（`cm-daemon` 的 `chat/in_terminal.rs`、`streams/attach/beside.rs`）。Claude 和 Codex 沒有這道關。

「在終端機繼續」和手打的 `cm shell 帳號 -- agy --conversation <id>` 走同一條路：

1. 先佔住這段對話。從這時起 App、另一個視窗、手機、協作都接不起來，回 `conversation_in_use`（`place: terminal`），不會排著等。
2. App 裡的還在回答、等人回答、有背景命令或排隊的訊息時，什麼都不動，先問使用者（`atWork`）；同意了才帶 `stopsWork` 再來一次。
3. 結束 App 裡的 agy，等它真的退出（最多 15 秒），再看 Linux 裡沒有程式開著這段的檔案（最多 10 秒），才開終端機。等不到就不開，App 照樣能接回去。
4. 終端機開著時，這段對話的 host 說 `endedBy: terminal`。終端機不論怎麼結束，等裡面的 agy 也退了，先把在終端機裡說的讀回來（最多等 10 秒，讀不到以後再讀），才放開、改回 `exited`，App 自己接回來。還在讀的時候，回到對話、再開一個終端機、刪除都一樣等它，最多 20 秒；終端機真的還開著時，約三秒就說還開著。

Linux 裡誰開著，看的是 agy 自己留下的東西，不靠我們記著，所以 App 重開、daemon 重新啟動、使用者自己在終端機裡開的，都算得到：

- 終端機裡的 agy 啟動約 1.3 秒後，會一直鎖著 `~/.gemini/antigravity-cli/presence/<對話>.lock`，結束後約半秒放開（檔案還在，只是沒人鎖）。前面這 1.3 秒靠第 1 步的佔住。
- `agy acp` 從來不鎖，只是開著 `conversations/<對話>.db`，`session/close` 也不放，要等程式結束。

跑的是哪一個 agy：「在終端機繼續」、`agyN`、`cm shell 帳號 -- agy` 一定是我們的啟動程式（不經 PATH），用我們裝的那一版和帳號的登入。在帳號的 shell 裡手打 `agy` 則照 PATH 找，使用者自己裝在 `~/.local/bin/agy` 的會先被找到：那一個用它自己的版本，登入可能放進金鑰環，App 看不到，帳號副本也會因此先請人登出。我們不動它；要用我們的就打 `/usr/local/bin/agy`。

擋不住的：不經 `cm` 和「在終端機繼續」開的。使用者在帳號的 shell 裡手打 `agy -c`、`agy --conversation <編號>`、`agy -r <編號>`，或在 agy 裡面換到另一段，daemon 都不經手，攔不下來。App 還沒開著那一段時，接起來以前會看到鎖，不接；已經開著時，就真的兩邊都開了，只能在送下一句以前認出內容變了（見「別處也開著同一段對話」）。

## 對話裡的提問、計畫、待辦、子代理和命令

引擎在 `crates/cm-chat/src/agy/`。下面是官方 1.6.6 在試驗台的樣子，和我們照著做的事。

**批准**（場景 `approve`）：官方只問這一次，「這段對話都允許」是引擎自己記的，命令要一字不差才算。agy 自己的命令沙盒（`enableTerminalSandbox`，預設關著）打開以後，模型可以在 `run_command` 帶 `BypassSandbox: true`，要這一條到沙盒外面跑，批准請求裡原樣帶著它：批准卡第一行就說出來，不給「這段對話都允許」，以前答應過的同一條命令也不套用。沙盒關著時 agy 不收這個參數；開著時只收 `true`、`false`，別的寫法在來問以前就擋掉。自動模式照 Google 的文件會自己打開這個沙盒；用 API 金鑰時沒有這個模式，沒有實際試過。

**提問**（場景 `ask`）：`ask_question` 走 ACP 的表單，一次可以問好幾題，每題至少兩個選項，也收自己寫的話。一張卡放不下時分成幾張接著問，全部答完才一次送回。跳過、或沒有答案時，模型聽到「使用者跳過」，這一輪照樣走下去。問的時候不能插話；停止、程式斷了、App 重開，卡就收掉。讀不懂的表單回「不答」，對話裡留一行說明。

**計畫**（場景 `plan`）：
- 計畫模式只是 agy 在每句話前面自己加上 `/plan `；話本身已經是命令時不加，所以在計畫模式裡打 `/goal …`，它照樣會動手。真的不讓它改檔案的是我們的 hook，不是這個模式。
- 計畫寫在 `~/.gemini/antigravity-cli/brain/<對話>/`，不問人；標了 `RequestFeedback` 的那一份才是要人看的。這個資料夾裡的檔案不算這一輪改過的檔案。
- 一輪結束時還有要人看的計畫，就出計畫卡。照做：先換成會改檔案的模式，再送一句 `I approve the plan. Implement it.`；模式換不過去就不送，卡重新問一次。要它再改：把話當成下一句送。人直接說別的，卡就變成普通的一段話。卡還在等的時候，App 自己要送的話（例如子對話的回報）先等著。
- 重開對話以後，還在計畫模式就接著問，否則只留下那段話。
- 已知的限制：計畫卡在等人時，App 自己排著的話（例如子對話的回報）會先等著；這時 App 剛好重開，就記不得那句是 App 自己的，會先送出去，計畫卡變成普通的一段話。不會因此動手改檔案。Codex 的對話也一樣。

**待辦清單**（場景 `bits`）：`update_steps` 每次給整份，最多十二項，狀態有 `pending`、`in_progress`、`done`、`skipped`、`failed`。狀態寫錯的那次不算。

**子代理**（場景 `sub`、`subs`、`subfail`）：
- 只看得到它叫了哪些工具，編號是「子代理:呼叫」。沒有一處說哪個編號是哪一個，也不說它做完了；子代理自己再派出去的，連派了都不說。
- 所以在做的只有一個名字時，批准卡才寫名字，否則只說是子代理問的；面板裡分不清的幾個，標題把可能的名字都寫上。
- 模型沒有別的原因又開口，就算有一個做完；算到最後一個才一起標成做完。整輪結束時全部收尾。
- 被人拒絕的那個就此結束，主對話不會因此再被叫起來。模型用 `manage_subagents` 結束的也一樣；它正在問的那張卡，官方不會收回，由我們收掉。
- 主對話那次請求失敗、或人拒絕了主對話的一個工具時，這一輪結束，派出去的還在做：之後照樣會來問批准，做完也會再把主對話叫起來。所以那時候不收尾，它的卡也留著等人答；出錯那一行馬上畫出來，對話的狀態仍然算在做，直到它們做完或停下。這時按停止，agy 收得到，也會停掉它們，下一句可以馬上送。
- 有一個做完卻沒有人聽到時，最多十分鐘後算做完。

**命令**（場景 `slashmid`、`guarded`）：`/goal`、`/plan`、`/learn`、`/schedule`、`/browser`、`/grill-me` 寫在話裡任何地方都算命令，貼一段紀錄也會中。`/goal` 會一直做到完成，一直花錢。所以不在開頭的，送出去時在斜線前面墊一個看不見的字（U+200B）；模型讀到的沒有它，人看到的自己那句話也沒有，只有 agy 的紀錄裡有。命令清單照它給的列。

**開子對話**（場景 `starts`）：agy 的對話用我們的 `cm` 工具（`start_session`、`send_to_session`、`list_sessions`）開子對話，規則和卡片與 Claude、Codex 的同一份（`docs/daemon-chat/remote.md`〈子對話（P3）〉）。和 Codex 不同的三處：
- 工具叫過來時，只說是哪一段對話、是不是它的子代理，不說是哪一次呼叫。對話那邊的卡是照同一次呼叫畫的，所以拿要開的內容一字不差地去對，遮掉的金鑰除外：中轉先把它換成三個圓點才交給 App，那個位置只認一段沒有空白的英文字母、數字和半形符號（`chat/sub_sessions/starts.rs`，最多等十秒）；對不上，或有兩張一樣的，就不開，回一句請它一次開一個。
- 回答只有文字傳得回來，附帶的資料會被丟掉，所以結果寫在文字的最後一行（`claude-manager/outcome {…}`），卡片和重開後的紀錄都從那一行讀。只認最後一行：前面可能是模型自己寫的字。
- agy 對每個 MCP 工具都會來問批准。這幾個由我們的 hook 先放行（`claude-manager.json` 的 `mcp__cm`），外掛沒有在用時由引擎直接答應，都不出批准卡；要不要開，一律由開始卡或人剛說的話決定，在不問人的模式裡也一樣。

## 離線試驗台

`scripts/agy/` 看官方的 agy 真的怎麼做，不用帳號、不用金鑰、不連網：一個沒有網路、看不到真的家目錄的隔間（bubblewrap），一個照劇本回答的假 Gemini，和一批場景。

```sh
python3 -I scripts/agy/scenes.py                  # 全部，約四分鐘（八個 CPU）
python3 -I scripts/agy/scenes.py --quick          # 不含要等半分鐘到三分鐘的八個，不到一分鐘
python3 -I scripts/agy/scenes.py approve steer    # 只跑這幾個
python3 -I scripts/agy/scenes.py --compare 資料夾  # 和另一個版本比：各說了哪些對方沒說過的
python3 -I scripts/agy/scenes.py --record 資料夾   # 把收發留下來當測試樣本
```

- 要在 Linux 上跑，需要 bubblewrap 與 curl。官方的程式第一次用時從 Google 下載、核對，放在 `target/agy/`。
- 每個場景檔案的開頭寫著它看什麼、App 的哪一部分靠它；`ok`、`WRONG` 是一條一條的事實。錯了會自動單獨再跑一次。
- 劇本寫在人說的話裡：`script([run("echo hi")], [say("done")])`，一個方括號是模型被問一次。
- `installed` 是唯一一個用我們自己的腳本裝真的程式、經啟動小程式聊天（也真的開一次終端機畫面）、再移除的場景。改了 `crates/cm-instance/src/agy/` 就跑它。
- 收發和全部輸出留在 `target/agy/scenes/<時間>/`。做成樣本時，編號、時間、連接埠都換成固定的。

試出來、和官方文件或直覺不同的事，寫在各場景裡。最常碰到的：按「拒絕」以後整輪就停（`deny`）；模型那邊的錯誤是回答裡的一段字（`errors`）；話中間的 `/goal` 也算命令（`slashmid`）；一個程式開兩段對話會混到彼此的說明檔（`twocwd`）；沒信任過的資料夾，裡面的 hook 和 MCP 不問就跑（`trust`）；帶進去的 MCP 工具一次最多 180 秒（`slowmcp`）；正在使用的對話也刪得掉（`shell`）；一條規則寫錯，整組規則都不算（`settings`）。
