# Git 防護

共用資料夾以可讀寫的方式掛進帳號的 Linux。VM 可能被攻破（例如 Claude 工作階段遭提示注入，而 guest 有免密碼 sudo），它就能在共用的 git 儲存庫裡寫入 git 設定或 hook；下次使用者在 Mac 上對那個儲存庫執行 git（或 shell 提示字元自動執行 `git status`），git 就會在 Mac 上執行攻擊者的程式。Git 防護在 Mac 端守住這些檔案。

實作在 `crates/cm-gitguard`（純防護邏輯，不知道 daemon 的存在）；`crates/cm-daemon/src/guard/` 負責接上 daemon。

## 使用者的決定（2026-10-14）

1. 共用資料夾維持可讀寫；寫進共用儲存庫的危險 git 設定會**自動撤銷，並通知使用者**。
2. 寫進共用儲存庫的 hook（`.git/hooks/*`，或 `core.hooksPath` 指向的資料夾裡的檔案）會**移到隔離區，通知使用者，可一鍵放回**。
3. 只有「能寫入該資料夾的帳號正在執行」期間的變更才算可疑。沒有這種帳號執行時的變更是使用者自己的，會默默成為新的基準；原本就有的設定（例如既有的 `core.hooksPath`）永遠不動。

## 受防護的資料夾與時期

- 每個有可修改帳號（能存取、又不在 `FolderView.readOnly` 裡）的共用資料夾都受防護；所有帳號都只能讀取的資料夾不需要。一個資料夾可以有多個寫入帳號。誰能寫入哪個資料夾只從一個函式取得：`crates/cm-daemon/src/guard/writers.rs` 的 `guarded_folders`，它包裝 `sharing::writable_folders`。
- 任何一個寫入帳號處於 `starting`、`running` 或 `stopping` 時算「正在執行」：這段期間 VM 可能寫入。
- **時期（epoch）**：寫入帳號開始時，資料夾進入時期，起點記為當下減 1 秒；最後一個寫入帳號停止 3 秒後（VM 最後的寫入可能晚一點才落地）做一次「關閉檢查」，檢查完才結束時期。時期一開始就寫進磁碟，所以防護在時期中途停止（daemon 當掉、強制結束）時，下次啟動會先用同一個起點把整個資料夾檢查一遍，再相信任何東西。
- 時期中，一個檔案只有在「它本身與它到共用資料夾之間的每一層資料夾」的變更時間（ctime，由核心設定，VM 無法回溯）都早於時期起點時，才被當成使用者自己的變更；否則一律當成帳號的變更。把整個資料夾搬進來會更新被搬的資料夾的 ctime（裡面檔案的 ctime 不變），所以算在路徑上的每一層資料夾。
- 沒有時期時，看到的一切都直接成為基準。

## 監看與掃描

- **FSEvents**：每個受防護的資料夾一條 stream，檔案層級事件，延遲 0.2 秒，在自己的序列 dispatch queue 上送達。binding 在 `cm-platform` 的 `folder_events`（`fsevents.rs`；Windows 的 `ReadDirectoryChangesW` 是 `windows.rs`），對話列表也用同一套（`docs/conversation-sync.md`〈對話列表〉）。沒有用 `notify` crate：它的 FSEvents 後端延遲固定為 0、不能 flush、每次增減路徑都會以「從現在起」重建 stream（中間的事件會遺失），而且每個 watcher 一條執行緒。CoreFoundation 的宣告來自 `core-foundation-sys 0.8.7`（servo/core-foundation-rs 維護；已經因 `security-framework` 在 lockfile 裡；查無 RustSec advisory），FSEvents 與 libdispatch 的幾個函式自己宣告。
- **事件篩選**在回呼裡完成，只做字串比對：
  - 路徑有 `.git` 這一層（不分大小寫）：只留 `.git` 本身，以及其下的 `config`、`config.worktree`、`commondir`、`hooks/…`，和 `modules/`、`worktrees/` 裡名稱像 git 檔案的路徑；`objects`、`refs`、`logs`、`index` 等一律丟掉。
  - 其他路徑：只留名稱是 `config`、`config.worktree`、`commondir`、`gitdir`、`hooks`、`HEAD`、`objects`、`refs`，或上一層叫 `hooks` 的（bare 儲存庫與正在形成的 git 資料夾）。
  - 已知的額外路徑（被 include 的設定檔、自訂 hook 資料夾）。
  - 被搬進來或複製進來的資料夾（rename／clone 事件）：整個子樹找一遍儲存庫。
  - FSEvents 回報掉事件（`MustScanSubDirs`、`UserDropped`、`KernelDropped`、`RootChanged`）時，重新掃描。
- **上限**：每個資料夾最多等 2048 個路徑；超過時合併成它們所在的資料夾（最多 128 個，再超過就由最深的往上合併），合併到共用資料夾本身就改成一次全面掃描。等待中的掃描每個資料夾最多 256 個，超過就合併成一次全面掃描；事件要求的同一個掃描，上一次結束後至少隔 5 秒才再做。所以 VM 再怎麼灌事件，記憶體有上限，Mac 也不會一直忙著走訪。測試在約 7000 個檔案與資料夾的突發中確認同時等待的不超過 2176 項，且混在其中的危險設定仍被撤銷。
- **全面掃描**：資料夾第一次受防護時、寫入帳號開始時、關閉檢查時，以及事件遺失時。走訪不跟隨任何連結（`O_NOFOLLOW_ANY`），進到 git 資料夾裡只看 `modules` 與 `worktrees`，不讀 git 物件；最多 400 萬個資料夾。掃描在自己的執行緒，不會擋住事件處理。

## 什麼算儲存庫

- 任何 `.git` 資料夾（即使還不完整：之後補齊就會被 git 使用）。
- 任何像 git 資料夾的資料夾：有 `HEAD`，並有 `objects` 與 `refs`（或 `commondir`），和 git 的判斷相同：bare 儲存庫、`.git/modules/**` 裡的子模組、`.git/worktrees/*` 裡的連結工作樹。
- `.git` 檔案（`gitdir: …`）與 `.git` symlink：時期中出現或改變的，如果指向共用資料夾以外就移到隔離區；指向資料夾內的，目標照同樣的規則檢查。連結工作樹的 `commondir` 也一樣。Windows 上，這些檔案裡 Linux 寫的 `/mnt/cm-host/<磁碟>/…` 先換回 `<磁碟>:\…` 再判斷（見〈Windows：Linux 寫的指標（2026-11-13）〉）。
- 每個 git 資料夾檢查：`config`（連結工作樹用的是主要 git 資料夾裡的那份）、`config.worktree`、`include.path`／`includeIf.*.path` 拉進來而且在共用資料夾內的檔案（最多 10 層，條件一律視為成立）、`hooks/`（同樣在主要 git 資料夾裡），以及已核准的 `core.hooksPath` 指向而且在共用資料夾內的資料夾（相對路徑從 hook 執行的位置算起：工作樹頂層，bare 儲存庫則是 git 資料夾本身）。
- 使用者的全域設定（`~/.gitconfig`、`$XDG_CONFIG_HOME/git/config` 及其 include）裡指到共用資料夾內的 `core.hooksPath`、`init.templateDir`（其中的 `hooks/` 與 `config`）、被 include 的檔案：它們對每個儲存庫都有效，一樣受防護。每次全面掃描重新讀取。
- 防護從不碰共用資料夾以外的檔案：指向外面的東西只會被移走，不會被跟隨。

## 危險設定

設定以和 git 完全相同的方式解析（`config/parse.rs`，照 git 的 `config.c`）：區段名稱與變數名稱不分大小寫，引號裡的子區段保留大小寫，`[a.b]` 的寫法整段轉小寫；CR LF；UTF-8 BOM（不完整的 BOM 會被拒絕）；續行；`#`／`;` 註解；跳脫（值只接受 `\\ \" \n \t \b`，子區段的反斜線保留下一個字元）；最後一行沒有換行；區段標頭後同一行接著變數；變數名稱與值在第一個 NUL 截斷（git 以 C 字串傳遞，`[core "fsmonitor\0x"] y = …` 會被 git 讀成 `core.fsmonitor`）。解析器自己寫：`gix-config` 會帶進一大串頻繁出破壞性版本、且有過 RustSec advisory 的 gitoxide crate，而我們需要的是和真正的 git 一字不差，外加每個項目在檔案裡的位置。驗證方式：單元測試涵蓋上面每個情況；property test 確認刪掉任意項目後，其他項目一個位元組都不變；差異測試以 400 個產生的檔案逐一和 `/usr/bin/git config --list -z` 比對（兩者接受同樣的檔案、讀到同樣的名稱與值）。

鍵比對的是 git 儲存的完整名稱（區段、子區段、變數）。列為「任何子區段」的規則也比對 git 不會讀的寫法（例如 `[core "x"] editor`），多擋無害。

### 會執行程式

| 鍵 | 條件 | 原因 |
|---|---|---|
| `core.fsmonitor` | 不是布林值 | 路徑會在 `git status` 等指令時被執行；`true` 只啟動 git 內建的 daemon |
| `core.hooksPath` | 任何值 | 把 hook 換到任意資料夾 |
| `core.sshCommand` | 任何值 | 經 SSH 連線時執行 |
| `core.gitProxy` | 任何值 | git:// 連線時執行 |
| `core.askPass` | 任何值 | 需要帳密時執行 |
| `core.editor`、`sequence.editor` | 任何值 | commit、rebase 時執行 |
| `core.pager` | 任何值 | `git log`、`git diff` 時執行 |
| `pager.*` | 不是布林值 | 該子指令的 pager |
| `core.alternateRefsCommand` | 任何值 | 以 shell 執行 |
| `diff.external`、`diff.*.command`、`diff.*.textconv` | 任何值 | `git diff`／`git log -p` 時執行；driver 可由受控的 `.gitattributes` 指定 |
| `difftool.*.cmd`、`difftool.*.path`、`mergetool.*.cmd`、`mergetool.*.path` | 任何值 | difftool／mergetool 執行的程式 |
| `merge.*.driver` | 任何值 | 合併時執行 |
| `filter.*.clean`、`filter.*.smudge`、`filter.*.process` | 任何值 | `git status`、checkout、add 時執行 |
| `credential.helper`、`credential.*.helper` | 任何值 | 需要帳密時執行，也可能把帳密交出去 |
| `gpg.program`、`gpg.*.program`、`gpg.ssh.defaultKeyCommand` | 任何值 | 簽章與驗證時執行 |
| `alias.*`（含 `alias.*.command`） | 任何值 | `!` 開頭是 shell 指令；其他 alias 也能遮蔽使用者全域的 alias，並帶 `--output=<路徑>` 這類寫檔參數 |
| `hook.*.command` | 任何值 | git 2.54 起的設定式 hook |
| `remote.*.uploadpack`、`remote.*.receivepack` | 任何值 | 本機路徑的遠端會在 Mac 上執行 |
| `remote.*.vcs` | 任何值 | 執行 `git-remote-<值>`，值未經檢查 |
| `submodule.*.update` | `!` 開頭 | 在 `git submodule update` 時執行 |
| `browser.*.cmd`、`browser.*.path`、`man.*.cmd`、`man.*.path` | 任何值 | `git help --web`、`git web--browse` |
| `guitool.*.cmd` | 任何值 | git gui 的工具選單 |
| `instaweb.httpd`、`instaweb.modulePath` | 任何值 | `git instaweb` 啟動的伺服器與載入的模組 |
| `interactive.diffFilter` | 任何值 | `git add -p` 時以 shell 執行 |
| `trailer.*.command`、`trailer.*.cmd` | 任何值 | commit 與 interpret-trailers 時執行 |
| `tar.*.command` | 任何值 | `git archive` 時執行 |
| `imap.tunnel` | 任何值 | `git imap-send` 時執行 |
| `sendemail.smtpServer`、`sendemail.sendmailCmd`、`sendemail.toCmd`、`sendemail.ccCmd`、`sendemail.headerCmd`（含 `sendemail.<identity>.*`） | 任何值 | `git send-email` 執行的程式（smtpServer 是完整路徑時也是程式） |
| `svn.authorsProg` | 任何值 | `git svn` |
| `gc.recentObjectsHook` | 任何值 | gc 時以 shell 執行 |
| `lfs.standalonetransferagent`、`lfs.customtransfer.*.path`、`lfs.customtransfer.*.args`、`lfs.extension.*.clean`、`lfs.extension.*.smudge` | 任何值 | git-lfs 執行的程式（`.lfsconfig` 不接受這些鍵，見下方） |

### 拉進其他設定或其他儲存庫

| 鍵 | 條件 | 原因 |
|---|---|---|
| `include.path`、`includeIf.*.path` | 任何值 | 讀進任意檔案作為設定；原本就有、指向共用資料夾內的檔案則一併受防護 |
| `init.templateDir` | 任何值 | 樣板（含 hook）會被複製進 Mac 上新建或重新初始化的儲存庫 |
| `core.worktree` | 指向共用資料夾以外（或無法解析） | checkout、reset、clean 會改寫外面的檔案；子模組的 `../../../lib` 這類值留著 |
| `submodule.*.gitdir` | 指向共用資料夾以外 | 子模組的 git 資料夾被導到外面 |

### 讀寫儲存庫以外的檔案

| 鍵 | 條件 | 原因 |
|---|---|---|
| `commit.template` | 任何值 | 把任意 Mac 檔案（例如私鑰）讀進共用資料夾裡的 `COMMIT_EDITMSG` |
| `format.signatureFile` | 任何值 | 把任意檔案附進 patch |
| `format.outputDirectory` | 任何值 | `git format-patch` 寫到任意資料夾（配合 `format.suffix` 可寫成會被 shell 讀取的檔名） |
| `http.cookieFile`、`http.*.cookieFile` | 任何值 | 讀入或寫出任意路徑 |
| `http.saveCookies`、`http.*.saveCookies` | 不是 false | 把伺服器的 cookie 寫進上述路徑（例如 `~/.zshrc`） |
| `gitcvs.logFile`、`gitcvs.dbName` | 任何值 | `git cvsserver` 寫入任意路徑 |

### 關掉保護

| 鍵 | 條件 | 原因 |
|---|---|---|
| `core.protectHFS`、`core.protectNTFS` | 不是 true | checkout 時可寫進 `.git` 這類路徑（例如種下 hook） |
| `protocol.allow`、`protocol.*.allow` | 不是 `never` | 打開 `ext::`（執行指令）與 `file` 等被限制的傳輸 |
| `remote.*.url`、`remote.*.pushurl`、`submodule.*.url` | `ext::`、`fd::` 開頭（不分大小寫；macOS 檔案系統不分大小寫，`EXT::` 一樣找得到 `git-remote-ext`） | 這兩種傳輸會執行指令或接到任意描述子 |
| `url.<base>.insteadOf`、`url.<base>.pushInsteadOf` | `<base>` 是 `ext::`、`fd::` | 把一般網址改寫成上述傳輸 |
| `http.sslVerify`、`http.*.sslVerify` | 不是 true | 憑證不驗證，帳密可被中間人取得 |
| `http.sslCAInfo`、`http.sslCAPath`（含 `http.*.`） | 任何值 | 換成攻擊者的 CA |
| `credential.protectProtocol`、`credential.sanitizePrompt` | 不是 true | 關掉 git 對帳密外洩與終端控制字元的保護 |
| `sideband.allowControlCharacters`（含 `sideband.*.`） | 不是 `color`、`false` | 讓伺服器把終端控制序列送到 Mac 的終端機 |

### 看過但不列入

| 鍵 | 原因 |
|---|---|
| `uploadpack.packObjectsHook`、`safe.*`、`trace2.*` | git 只從系統、全域或命令列設定讀取，儲存庫裡的值無效 |
| `web.browser`、`help.browser`、`man.viewer`、`merge.tool`、`diff.tool`、`instaweb.browser` | 只是在已知工具或已定義的工具中挑一個；真正的指令（`*.cmd`、`*.path`）有列入 |
| `hook.*.event`、`hook.*.enabled` | 只把已設定的指令接到事件上；指令本身（`hook.*.command`）有列入 |
| `core.attributesFile`、`core.excludesFile`、`mailmap.*`、`blame.ignoreRevsFile`、`diff.orderFile`、`gpg.ssh.allowedSignersFile`、`gpg.ssh.revocationFile` | 只讀成規則或清單，不執行、不寫回儲存庫 |
| `http.proxy`、`remote.*.proxy`、其他 `url.*.insteadOf`、其他傳輸的網址 | 不執行程式；憑證驗證開著時看不到內容。會讓 Mac 直接連到 VM 指定的伺服器（見殘留風險） |
| `gc.repackFilterTo` | 寫出的是二進位 pack 檔 |
| `fsmonitor.socketDir`、`core.sharedRepository`、`extensions.*` | 不執行程式、不讀外部檔案 |
| `help.htmlPath` | 只會在瀏覽器開一個網址 |
| `.lfsconfig`（工作樹裡的檔案） | git-lfs 只接受一小組無害的鍵（`lfs.url` 等） |

## 撤銷

- **設定檔**：比對目前的危險項目與基準核准的項目（名稱加值，各算一次）。新的項目連同所在的行一起刪掉（同一行還有區段標頭時只刪項目本身）；改過值的項目換回基準的原文；其他每個位元組都留在原位。改完重新解析驗證，所有危險項目都必須已核准，否則改為放回整個基準副本（沒有副本就把檔案移走）。git 讀不懂的檔案（或大於 1 MiB）同樣整個放回或移走，`details` 為 `*`。寫入方式：同資料夾的暫存檔、`fsync`、保留原本的權限位元（不保留 setuid 等）、`rename` 取代。
- **Hook**：hook 資料夾裡除了 `*.sample` 以外的一般檔案與 symlink（不論是否可執行）。新的或改過的先以 `rename` 移開（拿到的一定是那一瞬間的版本），存進隔離區，再刪掉；如果基準有使用者的版本，就以「不覆蓋」的方式放回。同一次檢查的多個 hook 合成一個項目。
- **連結**：見「什麼算儲存庫」。放在 config 或 hooks 位置的新 symlink 一律移走，並放回使用者的檔案。
- 檔案操作一律以 `O_NOFOLLOW_ANY` 開啟（路徑任何一層是 symlink 就失敗），寫入透過不跟隨連結開啟的資料夾描述子；讀取時 FIFO 不會卡住。
- 撤銷失敗（權限不足、檔案被鎖）時送出 `git_guard_failed`。
- 同一個路徑 60 秒內再被撤銷，會併入前一個項目（保存最新的原檔），不再另外通知。

## 隔離區與基準的保存

```
<資料根目錄>/guard/
  folders/<路徑的 SHA-256>.json   每個受防護資料夾的時期與基準（危險項目的原文、hook 的雜湊）
  blobs/<SHA-256>                使用者自己的設定檔與 hook 的副本，單檔 1 MiB、合計 64 MiB
  quarantine/<id>/manifest.json  項目：時間、種類、路徑、細節、帳號、狀態、拿走了什麼、留下了什麼
  quarantine/<id>/original-…     撤銷前的設定檔；rewritten-… 為撤銷後的版本；hook-…、link-… 為移走的檔案
  counters.json                  下一個項目編號（永不重用）
```

- 所有檔案權限 0600、資料夾 0700。
- 資料夾紀錄每秒檢查一次是否要寫出。寫入失敗時只在第一次與原因改變時記 warning（之後是 debug），恢復時記一次 info；重試間隔從 1 秒加倍到最多 5 分鐘，帳號開始或停止、時期結束、防護停止時則立刻再試。
- Windows 的 `rename`（暫存檔取代、隔離、放回）一律經 `NtSetInformationFile`，相對於釘住的上層資料夾 handle：Windows 11 build 28000 的 `SetFileInformationByHandle` 對任何帶 `RootDirectory` 的改名都回 ERROR_INVALID_PARAMETER（87），同樣的請求直接交給核心則成功（2026-10-22 在測試機上以探針確認）。
- 隔離區最多保留 300 個有副本的項目、合計 256 MiB，超過時最舊的副本被刪除（狀態 `expired`）；紀錄最多留 1000 個，`guard.list` 回傳最新的 200 個。超過 16 MiB 的 hook 只移走、不保存（不能放回）。
- 不再受防護的資料夾，紀錄會被刪除；之後重新受防護時重新建立基準。
- log 只記路徑、鍵名與項目編號，不記檔案內容或設定值。

## 通知與放回

- 通知碼與參數見 `docs/protocol.md`「Git 防護」。每個資料夾最多連續 5 則，之後每 20 秒多 1 則；被壓下的數量以 `git_guard_throttled` 告知。
- `guard.restore` 只在每個被動過的路徑都還是防護留下的樣子時才放回（以雜湊比對），否則回 `guard_file_changed`，什麼都不改。放回的內容同時成為基準，即使帳號仍在執行也不會再被撤銷。
- `cm guard list [--json]`、`cm guard restore <編號>`。

## 測試

- `cargo test -p cm-gitguard`：解析器（含 property test 與對 `/usr/bin/git` 的差異測試）、規則、改寫計畫、檔案操作（不跟隨連結、FIFO、原子取代）、事件篩選與上限、掃描；端對端（真實 FSEvents、暫存資料夾、獨立的 home）：新增危險設定被撤銷並保存、使用者原有的設定保留且被改的值換回、沒有寫入帳號時的變更成為基準、放回與拒絕放回、資料夾內新建的儲存庫（含 bare）、include 的檔案與讀不懂的檔案、異常結束後重新啟動的檢查、hook 移走與放回、被改的 hook 換回使用者版本、子模組與 bare 儲存庫的 hook、指向外面的 `.git` 檔與 symlink、指向內部的 `.git` 檔、symlink 取代 config 時不寫穿、整個搬進來的儲存庫、事件突發的上限；以真正的 `/usr/bin/git` 證明撤銷後 `git status` 不再執行 fsmonitor、`git commit` 不再執行 hook（同時以未受防護的儲存庫證明攻擊本身有效）。
- `cargo test -p cm-daemon --features fake --test guard`：帳號執行時寫入的設定被撤銷、送出通知（含 `id` 與帳號）、`guard.list`、`guard.restore` 與錯誤碼、帳號停止後的變更成為基準。
- `cargo test -p cm-cli --test guard`：`cm guard list`（含 `--json`）與 `cm guard restore`。

## 已知限制與殘留風險

- **工作樹裡被 hook 執行的程式碼**：hook 常執行工作樹裡的檔案（husky 的 `.husky/<hook>`、`pre-commit` 框架、lint-staged、npm scripts、Makefile，或 symlink 到工作樹的 hook）。VM 改這些檔案和改一般程式碼無法區分，防護不處理。使用者自己的 hook 會照常執行它們。
- **時間差炸彈**：沒有寫入帳號時，Mac 上的 git 寫出的東西都算使用者的。例如 VM 推上一個含「內嵌 bare 儲存庫」（工作樹裡的 `foo/HEAD`、`foo/config`、`foo/hooks/…`）的 commit，使用者在帳號停止時 checkout，它就成為基準。建議使用者在全域設定加 `safe.bareRepository = explicit`。
- **連往 VM 指定的伺服器**：`remote.*.url`、`http.proxy` 等不擋，Mac 上的 `git fetch` 會直接連到 VM 指定的位址，對方看得到 Mac 的真實 IP（繞過帳號的代理伺服器）。
- **PATH 裡的共用資料夾**：使用者的 PATH 若含有共用資料夾裡的路徑（例如 `./node_modules/.bin`），VM 可替換其中的程式；這不只是 git 的問題。
- **共用資料夾裡的 symlink**：`core.worktree` 等在資料夾內的路徑，之後可能被換成指向外面的 symlink；防護只在設定改變時判斷。
- **使用者自己在帳號執行時改設定**：也會被撤銷（決定 3 的取捨）；可在通知或 `cm guard restore` 放回。
- **1 秒寬限**：帳號開始前 1 秒內做的變更，若事件還沒處理就被當成帳號的。
- **反應時間**：事件約 0.2 秒後送達；撤銷前的這段時間，Mac 上剛好執行的 git 仍可能讀到危險設定。
- **防護無法啟動**時 daemon 照常執行並記錄錯誤，共用儲存庫沒有防護（沒有阻止帳號啟動）。
- **停止時仍有帳號在執行**（正常結束或當掉）：時期留在磁碟上，下次啟動會檢查整個時期內的變更，包括 Claude Manager 沒在執行時使用者自己做的變更；其中的危險設定會被撤銷並通知（可放回）。
- **網路卷宗**：FSEvents 對網路卷宗可能不送事件，這時只剩帳號開始與停止時的全面掃描。
- **大小寫敏感的磁碟**：名稱比對不分大小寫，在大小寫敏感的磁碟上會多防護一些不會被 git 使用的路徑。
- **未在真實 VM 驗證**：virtiofs 寫入應由 Mac 端的 VZ 程序完成、因而觸發 FSEvents，但目前只以 Mac 本機的寫入測試過。

## Windows：Linux 寫的指標（2026-11-13）

- **問題**：Windows 上共用資料夾 `C:\Users\x\repo` 在 Linux 裡是 `/mnt/cm-host/c/Users/x/repo`（Mac 上兩邊路徑相同）。Linux 裡的 `git worktree add` 把絕對路徑寫進工作樹的 `.git` 檔（`gitdir: /mnt/cm-host/c/Users/x/repo/.git/worktrees/<名稱>`）與 `.git/worktrees/<名稱>/gitdir`。防護原本照 Windows 的讀法把它當成目前磁碟根目錄下的 `\mnt\cm-host\…`，判定指向資料夾外而移走 `.git` 檔，所以 Windows 上無法從 Linux 建立工作樹（帳號協作也因此失敗）。
- **現在**：`.git` 檔的 `gitdir:`、`commondir`、連結工作樹的 `gitdir` 檔，內容是絕對的 `/mnt/cm-host/<磁碟>/…` 時，先用和分享資料夾相同的規則換回 `<磁碟>:\…`（`cm_model::windows_host_path`：單一小寫磁碟代號；沒有 `.`、`..`、空的路徑段；沒有控制字元、`\`、`:`；`/mnt/cm-host/<磁碟>` 本身是磁碟根目錄），再照原本的規則判斷：在共用資料夾內就留下，目標照常檢查；其他一切（別的 `/…` Linux 路徑、別的磁碟或資料夾、不合規則的寫法）照舊算指向外面而移走。相對路徑照舊。Mac 不換。
- **為什麼可以留下**：Windows 上的 git 仍把這種指標讀成 `\mnt\cm-host\…`，那裡通常什麼都沒有，git 只會回報不是儲存庫。那個位置若在某個可寫的共用資料夾內，裡面的 git 資料夾本來就受防護；不在的話 VM 寫不到。
- **設定值不換**：`core.worktree`、`submodule.*.gitdir`、`include.path`／`includeIf.*.path`、`core.hooksPath` 由 Windows 上的 git 自己讀，同樣讀成 `\mnt\cm-host\…`，而不是 Linux 指的資料夾。防護要守的是 Windows 上的 git：換算的話，`core.worktree` 會被留下，Windows 上的 git 卻會把資料夾外的 `\mnt\cm-host\…` 當成工作樹；include 與 hook 資料夾則會去防護 Windows 上的 git 根本不讀的位置。所以這些設定照舊以 Windows 的讀法判斷：`/mnt/cm-host/…` 的 `core.worktree`、`submodule.*.gitdir` 仍會被撤銷。git 為子模組寫的 `core.worktree` 是相對路徑，不受影響。
- **限制**：Linux 建立的工作樹，Windows 上的 git 不能直接使用（原因同上）。
- **測試**：`cm-model` 的換算規則在每個平台都測；`cm-gitguard` 的 Windows 單元測試（`path_text`、`repo`、`rules`）與 `tests/windows.rs` 的端對端測試：指向資料夾內的 `.git` 檔與 `commondir` 留下；指向 `C:\Windows`、`/home/…`、別的磁碟，以及 `cc`、大寫磁碟代號、含 `..` 的寫法都被移走。

## 實機確認（2026-10-14）

用真實的 Linux 帳號（release 版 daemon，獨立的 `CM_HOME`）共用一個測試 repo，從 Linux 裡改它：

- `git config core.fsmonitor /tmp/x`：Linux 寫入後 2 秒內，Mac 上的 `.git/config` 已不含這個鍵，`cm guard list` 出現第 1 項。virtiofs 的寫入確實會觸發 Mac 端的 FSEvents。
- 寫入可執行的 `.git/hooks/post-checkout`（會建立標記檔）：2 秒後 Mac 上的 hook 已移走；在 Mac 上 `git checkout -b` 沒有建立標記檔。
- `cm guard restore 1`：設定原樣放回。
