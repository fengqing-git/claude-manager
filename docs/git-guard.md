# Git 防護

共用資料夾以可讀寫的方式掛進帳號的 Linux。VM 可能被攻破（例如 Claude 工作階段遭提示注入，而 guest 有免密碼 sudo），它就能在共用的 git 儲存庫裡寫入 git 設定或 hook；下次使用者在 Mac 上對那個儲存庫執行 git（或 shell 提示字元自動執行 `git status`），git 就會在 Mac 上執行攻擊者的程式。Git 防護在 Mac 端守住這些檔案。

實作在 `crates/cm-gitguard`（純防護邏輯，不知道 daemon 的存在）；`crates/cm-daemon/src/guard/` 負責接上 daemon。

## 使用者的決定（2026-10-14）

1. 共用資料夾維持可讀寫；寫進共用儲存庫的危險 git 設定會**自動撤銷，並通知使用者**。
2. 寫進共用儲存庫的 hook（`.git/hooks/*`，或 `core.hooksPath` 指向的資料夾裡的檔案）會**移到隔離區，通知使用者，可一鍵放回**。
3. 只有「能寫入該資料夾的帳號正在執行」期間的變更才算可疑。沒有這種帳號執行時的變更是使用者自己的，會默默成為新的基準；原本就有的設定（例如既有的 `core.hooksPath`）永遠不動。

## 受防護的資料夾與時期

- 每個有可修改帳號（能存取、又不在 `FolderView.readOnly` 裡）的共用資料夾都受防護；所有帳號都只能讀取的資料夾不需要。一個資料夾可以有多個寫入帳號。誰能寫入哪個資料夾只從一處取得：`crates/cm-daemon/src/guard/writers.rs` 的 `guarded_folders`（從已讀出的設定計算的是 `writers_in`），它們包裝 `sharing::writable`。
- 任何一個寫入帳號處於 `starting`、`running` 或 `stopping` 時算「正在執行」：這段期間 VM 可能寫入。
- **時期（epoch）**：寫入帳號開始時，資料夾進入時期，起點記為當下減 1 秒（新共用的資料夾例外，見〈新共用的資料夾〉）；最後一個寫入帳號停止 3 秒後（VM 最後的寫入可能晚一點才落地）做一次「關閉檢查」，檢查完才結束時期。防護啟動後，還要等每個受防護的資料夾都走訪過一遍，才結束任何時期、刪掉任何基準：別的資料夾裡的儲存庫可能把 hook 或 include 指到這裡（見〈儲存庫自己的設定指到別處〉），走訪到它以前不會知道。時期一開始就寫進磁碟，所以防護在時期中途停止（daemon 當掉、強制結束）時，下次啟動會先用同一個起點把整個資料夾檢查一遍，再相信任何東西。
- 時期中，一個檔案只有在「它本身與它到共用資料夾之間的每一層資料夾」的變更時間（ctime，由核心設定，VM 無法回溯）都早於時期起點時，才被當成使用者自己的變更；否則一律當成帳號的變更。把整個資料夾搬進來會更新被搬的資料夾的 ctime（裡面檔案的 ctime 不變），所以算在路徑上的每一層資料夾。
- 沒有時期時，看到的一切都直接成為基準。

### 新共用的資料夾（2026-12-17，#31）

- **問題**：用 `git worktree add` 或 `git init --separate-git-dir` 建好資料夾後馬上共用給執行中的帳號，防護第一次看到它就開始時期，起點往回推 1 秒，剛寫的 `.git` 檔就算成帳號的；它指向資料夾外（主要儲存庫的 `.git/worktrees/<名稱>` 或外置的 git 資料夾），又沒有基準，於是被移到隔離區，Mac 上的 `git status` 跟著失敗。
- **現在**：資料夾第一次交給防護時就有執行中的寫入帳號，而且能確定之前沒有帳號寫得到它，時期起點就是交給防護的那一刻，不往回推：在那之前就有的一切，包括剛寫的 `.git` 檔，都是使用者的，成為基準。能確定指：磁碟上沒有它的紀錄（讀不到的紀錄也算有）；這次執行中，它、包住它的、它裡面的資料夾都不曾有寫入帳號（不再受防護的這種資料夾記到防護停止，超過 4096 個就一律不算新的）；daemon 也沒有在防護收到清單前交出共用資料夾（交清單失敗時 daemon 呼叫 `Guard::take_no_folder_as_new`，之後到防護停止都不算新的）。其他情況照舊往回推 1 秒；先共用給停止的帳號、之後才啟動的，也照舊。
- **為什麼沒有空檔**：共用資料夾交給 Linux 只有 `sharing::hand_out` 一條路。它以 `guard::read_for_sharing` 讀設定：在防護清單的鎖裡讀出帳號與共用資料夾，用同一份資料算出每個資料夾與其中執行中的寫入帳號（`writers::writers_in`）交給防護；放開鎖之後等到 `Guard::sharing_ready_at`（新資料夾時期起點後 1 秒；問不到時等最長的 `SHARING_DELAY`，1 秒）。等完再讀一次設定（等的時候它可能變了，例如資料夾改成唯讀或被移除），有變就再交給防護、再等，最多 3 輪；回傳的一定是防護已經拿到、也等過的那一份，`hand_out` 再用它交給 Linux。所以 Linux 拿到的每個可寫資料夾，防護都已經在監看並開始時期；Linux 最早的寫入也在起點 1 秒之後，只要 ctime 往下進位的誤差小於 1 秒（與往回推 1 秒依據的假設相同），就一定被當成可疑。跟隨事件的迴圈也在同一個鎖裡讀與交，防護拿到清單的順序就是讀的順序。只有剛出現新資料夾時才要等，一般最多 1 秒（等的時候設定一直在變，最多 3 輪），等的時候不佔著鎖，帳號啟動時的時期不會因此延後。
- **之後照舊**：留下的 `.git` 檔成為基準，之後被改、被刪，或旁邊多了指向外面的 `.git` 檔，都照〈什麼算儲存庫〉的規則移走，並放回使用者的版本。指向的 git 資料夾在某個可寫的共用資料夾裡時（例如另外共用的主要儲存庫裡的 `.git/worktrees/<名稱>`），其中的 `config`、`config.worktree`、`commondir`、`gitdir`、`hooks` 由那個資料夾照它自己的時期與基準防護；不在任何可寫的共用資料夾裡時，VM 寫不到。git 透過它讀的設定所指的 hook 資料夾與被 include 的檔案，見〈外部 git 資料夾的設定〉。
- Windows 走同一套程式；`tests/windows.rs` 也像 daemon 一樣先等到 `sharing_ready_at` 才寫入。

## 監看與掃描

- **FSEvents**：每個受防護的資料夾一條 stream，檔案層級事件，延遲 0.2 秒，在自己的序列 dispatch queue 上送達。binding 在 `cm-platform` 的 `folder_events`（`fsevents.rs`；Windows 的 `ReadDirectoryChangesW` 是 `windows.rs`），對話列表也用同一套（`docs/conversation-sync.md`〈對話列表〉）。沒有用 `notify` crate：它的 FSEvents 後端延遲固定為 0、不能 flush、每次增減路徑都會以「從現在起」重建 stream（中間的事件會遺失），而且每個 watcher 一條執行緒。CoreFoundation 的宣告來自 `core-foundation-sys 0.8.7`（servo/core-foundation-rs 維護；已經因 `security-framework` 在 lockfile 裡；查無 RustSec advisory），FSEvents 與 libdispatch 的幾個函式自己宣告。
- **事件篩選**在回呼裡完成，只做字串比對：
  - 路徑有 `.git` 這一層（不分大小寫）：只留 `.git` 本身，以及其下的 `config`、`config.worktree`、`commondir`、`hooks/…`，和 `modules/`、`worktrees/` 裡名稱像 git 檔案的路徑，以及 git 資料夾裡受防護的 hook 資料夾（接收推送時用的，見〈hook 資料夾的起點〉）；`objects`、`refs`、`logs`、`index` 等一律丟掉。
  - 其他路徑：只留名稱是 `config`、`config.worktree`、`commondir`、`gitdir`、`hooks`、`HEAD`、`objects`、`refs`，或上一層叫 `hooks` 的（bare 儲存庫與正在形成的 git 資料夾）。
  - 已知的額外路徑（被 include 的設定檔、自訂 hook 資料夾、在共用資料夾裡的全域設定檔，包括外部 git 資料夾的設定、全域設定與其他共用資料夾裡儲存庫自己的設定指到這裡的），以及它們在共用資料夾裡的每一層上層資料夾：上層換成 symlink 時，git 會跟著走。上層的事件（包括整個資料夾被搬走的 rename）會檢查它下面的這些路徑。全域設定的這些路徑有事件時，先重讀全域設定再檢查。
  - 被搬進來或複製進來的資料夾（rename／clone 事件）：整個子樹找一遍儲存庫。
  - FSEvents 回報掉事件（`MustScanSubDirs`、`UserDropped`、`KernelDropped`、`RootChanged`）時，重新掃描。
- **上限**：每個資料夾最多等 2048 個路徑；超過時合併成它們所在的資料夾（最多 128 個，再超過就由最深的往上合併），合併到共用資料夾本身就改成一次全面掃描。等待中的掃描每個資料夾最多 256 個，超過就合併成一次全面掃描；事件要求的同一個掃描，上一次結束後至少隔 5 秒才再做。所以 VM 再怎麼灌事件，記憶體有上限，Mac 也不會一直忙著走訪。測試在約 7000 個檔案與資料夾的突發中確認同時等待的不超過 2176 項，且混在其中的危險設定仍被撤銷。
- **共用資料夾以外的設定**：使用者自己指向外面的 `.git` 檔讓 git 讀的設定檔、儲存庫自己的設定從共用資料夾以外 include 的檔案、使用者的全域設定，不在任何一條 stream 裡。只要有資料夾在時期中，就每秒比對一次讀過的這些檔案（種類、權限位元、大小、ctime；原本不存在的、看不到的也比），並重新解析 `.git` 檔與 `commondir` 寫的路徑，以及這些設定和共用資料夾裡儲存庫自己的設定所寫、不在共用資料夾裡起頭的路徑（路徑上的 symlink 改指別處時，讀過的檔案可能都沒變）；有變就重讀，或重新檢查寫那個路徑的 git 資料夾（見〈什麼算儲存庫〉、〈外部 git 資料夾的設定〉、〈儲存庫自己的設定指到別處〉）。比對時不佔著防護的鎖：鎖裡只複製要比對的東西，放開以後才在另一條執行緒上看磁碟，所以看磁碟卡住時，其他資料夾照常檢查。某一項 2 秒沒有回應（例如在斷線的網路磁碟上）就先跳過，別的照樣比對，它回應以後才再問；重讀全域設定也一樣，2 秒沒有回應就先用之前讀到的。全域設定重讀後指到的地方變了，每個受防護的資料夾馬上檢查自己的部分。
- **全面掃描**：資料夾第一次受防護時、寫入帳號開始時、關閉檢查時、事件遺失時，以及全域設定裡用到的相對 `core.hooksPath` 多了新的值時（和事件要求的掃描一樣，同一個掃描結束後至少隔 5 秒才再做）。走訪不跟隨任何連結（`O_NOFOLLOW_ANY`），進到 git 資料夾裡只看 `modules` 與 `worktrees`，不讀 git 物件；最多 400 萬個資料夾。掃描在自己的執行緒，不會擋住事件處理。

## 什麼算儲存庫

- 任何 `.git` 資料夾（即使還不完整：之後補齊就會被 git 使用）。
- 任何像 git 資料夾的資料夾：有 `HEAD`，並有 `objects` 與 `refs`（或 `commondir`），和 git 的判斷相同：bare 儲存庫、`.git/modules/**` 裡的子模組、`.git/worktrees/*` 裡的連結工作樹。
- `.git` 檔案（`gitdir: …`）與 `.git` symlink：時期中出現或改變的，如果指向共用資料夾以外就移到隔離區；指向資料夾內的，目標照同樣的規則檢查。連結工作樹的 `commondir` 也一樣。使用者自己的（基準裡的，或不可疑的）`.git` 檔或 symlink 指向資料夾外時留下，git 透過它讀的設定以唯讀方式檢查，見〈外部 git 資料夾的設定〉。Windows 上，這些檔案裡 Linux 寫的 `/mnt/cm-host/<磁碟>/…` 先換回 `<磁碟>:\…` 再判斷（見〈Windows：Linux 寫的指標（2026-11-13）〉）。
- 每個 git 資料夾檢查：`config`（連結工作樹用的是主要 git 資料夾裡的那份）、`config.worktree`、`include.path`／`includeIf.*.path` 拉進來而且在這個共用資料夾內的檔案（最多 10 層，條件一律視為成立）、`hooks/`（同樣在主要 git 資料夾裡），以及已核准的 `core.hooksPath` 指向而且在這個共用資料夾內的資料夾（相對路徑從 git 可能執行 hook 的每個位置算起，見〈hook 資料夾的起點〉；全域設定裡相對的 `core.hooksPath` 也算在內）。include 與 `core.hooksPath` 的路徑先和 git 一樣跟著共用資料夾以外的 symlink 走（例如 `~/team` 是指進共用資料夾的 symlink），再看落在哪裡：在這個共用資料夾內的由這個資料夾檢查，在別處的見〈儲存庫自己的設定指到別處〉；寫在共用資料夾裡的路徑照字面算，共用資料夾以它被共用時的路徑認定。相對的 include 和 git 一樣從寫它的檔案被指名的位置算起。
- 使用者的全域設定（`~/.gitconfig`、`$XDG_CONFIG_HOME/git/config`）對每個儲存庫都有效：
  - **防護什麼**：設定檔本身，以及它們和它們 include 的檔案寫的 `include.path`／`includeIf.*.path`（最多 10 層，條件一律視為成立）、`core.hooksPath`、`init.templateDir`（其中的 `hooks/` 與 `config`）。路徑先跟著共用資料夾以外的 symlink 走（例如 dotfiles 工具把 `~/.gitconfig` 連到共用資料夾裡），落在哪個受防護的資料夾裡，就由那個資料夾照它自己的時期與基準防護：設定檔照設定檔的規則撤銷新加的危險設定（不屬於任何 git 資料夾，`core.worktree` 這類看路徑的設定一律算危險），hook 資料夾照〈撤銷〉的 hook 規則。共用資料夾裡使用者自己的 symlink 照〈撤銷〉的連結規則跟著走，跟到的檔案也受防護。
  - **相對的 `core.hooksPath`**（例如 `.githooks`）：git 在每個儲存庫從執行 hook 的位置算起，也就是工作樹頂層；bare 儲存庫與接收推送時是 git 資料夾（見〈hook 資料夾的起點〉）。所以每個受防護資料夾裡的每個 git 資料夾，都把它和自己設定裡的 `core.hooksPath` 一起算，落在這個共用資料夾內的照〈撤銷〉的 hook 規則防護，落在別處的（例如 `../hooks`）見〈儲存庫自己的設定指到別處〉；外部 git 資料夾的設定也一樣。`~user/`、`%(prefix)/` 這類寫法不算相對路徑（見〈已知限制〉）。有資料夾在時期中時，使用者自己的相對值一直算到沒有資料夾在時期中為止，不限個數。算使用者自己的有：寫在共用資料夾以外的全域設定檔裡的（帳號改不到）；共用資料夾裡全域設定檔的基準核准的，經由共用資料夾裡使用者自己的 symlink（基準裡的，或不可疑的；之後的路徑上共用資料夾以外的 symlink 也跟著走）讀到的檔案也算，防護重新啟動後第一次重讀就從紀錄算得出來；還沒有基準、但內容不可疑（時期開始以前就是這樣）的全域設定檔裡現在寫著的。帳號自己放的 symlink、時期裡才改過的內容都不算。時期裡出現過的其他相對值也一起算到沒有資料夾在時期中為止，最多記 64 個，超過以後出現的只在設定裡寫著時算。所以值被暫時改掉時，使用者的資料夾照樣檢查，防護在帳號執行中重新啟動後也一樣（例外見〈已知限制〉）。
  - **怎麼讀**：和 git 一樣跟著 symlink 讀，開檔不會卡在 FIFO；只讀一般檔案，單檔最多 1 MiB、最多 64 個檔案；`core.hooksPath` 與 `init.templateDir` git 只用最後一個值，同一個檔案裡最多算最後 128 個，寫再多也不會拖住檢查。有讀不到的（權限不足、不是一般檔案、超過上限、git 讀不懂）時，之前讀到的路徑繼續受防護。
  - **什麼時候重讀**：每次全面掃描、這些檔案或資料夾有事件時，以及〈監看與掃描〉的每秒比對發現讀過的檔案有變、路徑通往別處時。重讀後用到的相對 `core.hooksPath` 多了新的值，每個受防護的資料夾重新做一次全面掃描；有資料夾在時期中、新的值也記住了時，還會馬上照新的值檢查防護看過的每個 git 資料夾，並重讀外部 git 資料夾的設定，不等全面掃描。
- 防護從不改共用資料夾以外的檔案。在共用資料夾以外只讀使用者的全域設定、使用者自己指向外面的 `.git` 檔讓 git 讀的設定，以及儲存庫自己的設定已核准的 include 帶出的檔案（只讀；路徑上共用資料夾以外的 symlink 和 git 一樣跟著走）；其他指向外面的東西只會被移走，不會被跟隨。

### hook 資料夾的起點（2026-12-17）

- **git 的規則**：git 在工作樹頂層執行 hook，沒有工作樹時在 git 資料夾本身；相對的 `core.hooksPath` 從執行 hook 的位置算起。一個 git 資料夾可能由不同的工作樹使用，所以防護把下列位置都當成起點：
  - 從資料夾結構看得出的位置：`.git` 資料夾的上一層；連結工作樹的資料夾（`.git/worktrees/<名稱>/gitdir` 所指）；其他 git 資料夾則是它本身（bare 儲存庫、子模組的 git 資料夾、另外放的 git 資料夾）；
  - `core.worktree` 指的資料夾，相對路徑從 git 資料夾算起，和 git 相同；git 為子模組寫的就是這個。防護從這個 git 資料夾的設定讀它：`config`（連結工作樹用主要 git 資料夾裡的那份）、`config.worktree`，以及在共用資料夾內被 include 的檔案。這比 git 讀的多（git 不用 include 進來的值，連結工作樹也不用主要設定裡的），只會多防護；
  - 共用資料夾內指向這個 git 資料夾的 `.git` 檔或 `.git` symlink 所在的資料夾：子模組的工作樹（git 資料夾在 `.git/modules/<名稱>`）、同一個共用資料夾裡用 `git init --separate-git-dir` 建立的工作樹（git 不為它寫 `core.worktree`）等。
- **接收推送時**：git 在 git 資料夾裡執行接收端的 hook（`pre-receive`、`update`、`post-receive` 等），相對的 `core.hooksPath` 從 git 資料夾算起（連結工作樹是 `.git/worktrees/<名稱>`），所以 git 資料夾也是起點。算出來是 git 資料夾本身或包住它的資料夾時不算，免得 git 自己的檔案或工作樹頂層的檔案被當成 hook。外部 git 資料夾也一樣，算出來的資料夾在哪個受防護的資料夾裡就由它防護。
- **防護什麼**：每個起點配上每個已核准的 `core.hooksPath`，以及全域設定裡相對的 `core.hooksPath`，落在這個共用資料夾內的資料夾都照〈撤銷〉的 hook 規則防護；落在別處的見〈儲存庫自己的設定指到別處〉。絕對路徑與 `~/` 照寫的算，和起點無關。
- **記住看過的起點**：資料夾受防護期間看過的起點都留著，直到資料夾不再受防護。`.git` 檔被刪、`core.worktree` 被拿掉之後，那裡的 hook 資料夾仍受防護：`git submodule update` 這類指令會把兩者寫回並馬上執行 hook。
- **怎麼讀**：`core.worktree` 只從共用資料夾內的設定檔讀，不跟隨連結；讀不到或讀不懂的檔案略過（這些檔案本身照設定檔的規則檢查）。

### 外部 git 資料夾的設定（2026-12-17）

- **範圍**：使用者自己的 `.git` 檔或 `.git` symlink（基準裡的，或不可疑的）指向這個共用資料夾以外的 git 資料夾：外置的 git 資料夾（`git init --separate-git-dir`、git 資料夾在外面的儲存庫的子模組與工作樹），或另一個共用資料夾裡的連結工作樹資料夾（主要儲存庫與工作樹分開共用時的 `.git/worktrees/<名稱>`）。git 資料夾在共用資料夾裡、它自己的設定指到別處的，見〈儲存庫自己的設定指到別處〉。
- **讀哪些**：git 透過它會讀的設定：那個 git 資料夾的 `config`（連結工作樹讀 `commondir` 指向的主要 git 資料夾裡的那份）、它自己的 `config.worktree`，以及它們以 `include.path`／`includeIf.*.path` 拉進來的檔案（條件一律視為成立，最多 10 層）。
- **怎麼讀**：只讀，從不寫入、移動或刪除這些檔案；讀到 FIFO 也不會卡住；單檔最多 1 MiB，每個 `.git` 檔最多 64 個設定檔。`.git` 檔與 `commondir` 寫的路徑和 git 一樣跟著 symlink 走，到哪個 git 資料夾、主要 git 資料夾，就讀那裡。設定檔、被 include 的檔案、`core.hooksPath` 與 `core.worktree` 的路徑上，共用資料夾以外的 symlink 也和 git 一樣跟著走（例如 dotfiles 工具建立的 `~/.gitconfig-work`，或 macOS 的 `/etc`、`/tmp`）：VM 改不到它們。從路徑進入共用資料夾的那一層起照字面的路徑，不跟隨其中的 symlink，讀取和防護的其他讀取一樣用 `O_NOFOLLOW_ANY`。git 資料夾不存在或不是資料夾時沒有東西可讀，但記下那裡是什麼。
- **防護什麼**：
  - `core.hooksPath` 指向的資料夾。相對路徑從工作樹頂層（`.git` 檔所在的資料夾；設定裡有 `core.worktree` 時，也從它指的資料夾）算起，所以外部 git 資料夾設定裡指向工作樹的 hook 資料夾也受防護；絕對路徑與 `~/` 照寫的算。路徑都先跟著共用資料夾以外的 symlink 走，再看落在哪裡。
  - 被 include 的檔案，以及經過共用資料夾以外的 symlink 落進共用資料夾的設定檔（例如 git 資料夾的 `config` 是指進共用資料夾的 symlink）。
  - 這些路徑落在哪個受防護的資料夾裡（`.git` 檔所在的資料夾，或任何其他可寫的共用資料夾），就由那個資料夾照它自己的時期與基準防護：hook 資料夾照〈撤銷〉的 hook 規則，被 include 的檔案照設定檔的規則撤銷新加的危險設定。
- **讀不到時**：git 會讀的檔案讀不到（例如權限不足）、是共用資料夾裡的連結、超過上限、不是一般檔案、git 讀不懂；include 或 `core.hooksPath` 的路徑無法解析（`~user/`、`%(prefix)/`、沒有值）；include 超過 10 層；或超過 64 個檔案：防護無法確定 git 會用哪些 hook 資料夾。寫入帳號執行中時，這個 `.git` 檔被移到隔離區，不放回任何東西（通知 `git_link_quarantined`），並另外送出 `git_guard_failed`（`path` 是讀不到的檔案，`detail` 是原因）；之前讀到的 hook 資料夾與被 include 的檔案在這次檢查仍照樣防護。沒有寫入帳號時只記錄，帳號開始時的全面掃描會再讀。使用者可以放回：仍讀不到時會再被移走，讀得到之後就留下。
- **什麼時候重讀**：每次檢查這個 `.git` 檔時（全面掃描；它本身，或它帶出的 hook 資料夾、被 include 的檔案有事件時），以及〈監看與掃描〉的每秒比對發現讀過的檔案有變，或 `.git` 檔、`commondir` 寫的路徑，或設定檔與 hook 資料夾路徑上共用資料夾以外的 symlink，現在通往別處時。所以 git 資料夾換成檔案再換回資料夾、換成 symlink 再改指別處，或防護重新啟動時它正好不是資料夾，之後都會重讀。
- **和資料夾裡自己的設定一樣沒有列入**：會執行程式的設定（`core.fsmonitor`、`core.sshCommand`、`filter.*`、`diff.*.textconv` 等）指向工作樹裡的檔案時，那些檔案不受防護（〈已知限制與殘留風險〉的「工作樹裡被 hook 執行的程式碼」）。外面的設定本身不在任何可寫的共用資料夾裡時，VM 寫不到；在的話（例如另外共用的主要儲存庫的 `.git/config`），由那個資料夾照一般規則撤銷新加的危險設定。

### 儲存庫自己的設定指到別處（2026-12-23）

- **範圍**：儲存庫自己的設定（`config`、`config.worktree`，以及在這個共用資料夾內被 include 的檔案）裡已核准的 `include.path`／`includeIf.*.path` 與 `core.hooksPath`，和 git 一樣跟著共用資料夾以外的 symlink 走之後，落在這個共用資料夾以外的：可能在另一個共用資料夾裡，也可能不在任何共用資料夾裡。全域設定裡相對的 `core.hooksPath` 落在這個資料夾以外時也一樣。所有帳號都只能讀取的共用資料夾不受防護，在這裡算共用資料夾以外：VM 改不到。
- **怎麼讀**：落在受防護的資料夾裡的設定檔，先由那個資料夾檢查（撤銷新加的危險設定），再照其中已核准的內容往下跟；共用資料夾以外的檔案只讀，照內容往下跟：VM 改不到它們。最多 10 層、64 個檔案，條件一律視為成立。
- **防護什麼**：被 include 的檔案與 `core.hooksPath` 指向的資料夾落在哪個受防護的資料夾裡，就由那個資料夾照它自己的時期與基準防護：設定檔照設定檔的規則撤銷新加的危險設定，hook 資料夾照〈撤銷〉的 hook 規則。
  - 途中任何一份檔案寫的 `core.hooksPath` 都算；相對路徑從這個儲存庫的 hook 起點算起（工作樹頂層、git 資料夾，見〈hook 資料夾的起點〉）。
  - 繞出去再繞回來的也一樣：在別處的檔案又 include 這個共用資料夾裡的檔案，或把 `core.hooksPath` 指回這裡時，由這個資料夾防護。
  - 被拿走的項目，`folder` 是那個受防護的資料夾，`path` 是其中的路徑，`accounts` 是它的寫入帳號；`repo` 仍是這個儲存庫（工作樹頂層）。
- **登記**：設定指到別處的每個 git 資料夾有一筆登記，和指向外面的 `.git` 檔（見〈外部 git 資料夾的設定〉）記在同一處：它指到別處的 hook 資料夾與設定檔，以及讀過的檔案與路徑。那些去處所在的資料夾掃描時、那些路徑有事件時，都照登記檢查；登記多了新的去處時馬上檢查，不等那個資料夾的下一次掃描。儲存庫的設定不再寫它時，登記就拿掉，那個資料夾不再因此防護那裡。
- **讀不到時**：共用資料夾以外的檔案讀不到（權限不足、git 讀不懂、超過上限）時，不移走任何東西（和〈外部 git 資料夾的設定〉不同，那裡可能移走 `.git` 檔），也不送通知，只記在 debug log；之前讀到的去處照樣防護。
- **什麼時候重讀**：讀過的共用資料夾以外的檔案有變，或路徑改通往別處時，最多約 1 秒後重讀那個 git 資料夾（見〈監看與掃描〉的每秒比對；有資料夾在時期中才比對）。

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
- **連結**：見「什麼算儲存庫」。放在 config 或 hooks 位置的新 symlink 一律移走，並放回使用者的檔案。被 include 的設定檔或 hook 資料夾在共用資料夾裡的上層資料夾換成 symlink 時也一樣：新的或改過的移走（基準裡有使用者的 symlink 就放回）；使用者自己的留下並跟著走：指向資料夾內時檢查它通往的路徑，指到別的共用資料夾裡時由那個資料夾檢查（見〈儲存庫自己的設定指到別處〉）。
- **正在重寫的檔案**：程式原地重寫檔案時會先把它清空再寫。時期中看到空的設定檔，或內容不是指標的 `.git` 檔，不當成使用者的版本，基準照舊：接著寫進來的內容照原本的基準判斷，要撤銷時放回的也是使用者的版本，不是空檔。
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
- 不再受防護的資料夾，紀錄會被刪除；之後重新受防護時重新建立基準（同一次執行中曾有寫入帳號的，時期照舊往回推 1 秒，見〈新共用的資料夾〉）。
- 沒有時期時，走完一次全面掃描後，這次沒有檢查到的路徑（例如整個儲存庫不在了，或不再被任何設定指到）的基準會刪掉；檢查到而內容沒變的設定檔，基準照樣留著。所以共用前就有的設定，即使檔案在帳號開始前一刻被原樣存過（落在時期起點往回推的 1 秒裡），仍是使用者的，不會被撤銷。
- log 只記路徑、鍵名與項目編號，不記檔案內容或設定值。

## 通知與放回

- 通知碼與參數見 `docs/protocol.md`「Git 防護」。每個資料夾最多連續 5 則，之後每 20 秒多 1 則；被壓下的數量以 `git_guard_throttled` 告知。
- `guard.restore` 只在每個被動過的路徑都還是防護留下的樣子時才放回（以雜湊比對），否則回 `guard_file_changed`，什麼都不改。放回的內容同時成為基準，即使帳號仍在執行也不會再被撤銷。
- `cm guard list [--json]`、`cm guard restore <編號>`。

## 測試

- `cargo test -p cm-gitguard`：解析器（含 property test 與對 `/usr/bin/git` 的差異測試）、規則、改寫計畫、檔案操作（不跟隨連結、FIFO、原子取代、路徑裡共用資料夾那一段只差大小寫時照樣算到共用資料夾為止的變更時間）、事件篩選與上限、掃描；端對端（真實 FSEvents、暫存資料夾、獨立的 home）：新增危險設定被撤銷並保存、使用者原有的設定保留且被改的值換回、沒有寫入帳號時的變更成為基準、放回與拒絕放回、資料夾內新建的儲存庫（含 bare）、include 的檔案與讀不懂的檔案、異常結束後重新啟動的檢查、hook 移走與放回、被改的 hook 換回使用者版本、子模組與 bare 儲存庫的 hook、指向外面的 `.git` 檔與 symlink、指向內部的 `.git` 檔、symlink 取代 config 時不寫穿、hook 資料夾（資料夾自己的設定或外部設定指定的）與被 include 的檔案上層換成 symlink 時，symlink 被移走、git 不會執行指過去的 hook、整個搬進來的儲存庫、事件突發的上限；剛用 `--separate-git-dir` 建立或剛 `git worktree add` 就共用給執行中帳號的資料夾保留 `.git` 檔，之後改寫或新種的指標照樣移走、工作樹的 `config.worktree` 照樣撤銷；已受防護、這次執行中曾有寫入帳號、包住有寫入帳號的資料夾、重新啟動前有紀錄、被告知不算新的資料夾，時期照舊往回推 1 秒，沒有寫入帳號的新資料夾不必等；外部 git 資料夾的設定（`check/outside.rs` 的單元測試：從工作樹頂層與 `core.worktree` 算起的 hook 資料夾、連結工作樹的主要設定與 `config.worktree`、include、每一種讀不到的情況、10 層上限、全域設定裡相對的 `core.hooksPath` 從同樣的起點算起，以及 git 資料夾不是資料夾、路徑上的 symlink 改指別處、原本不存在的檔案上層變成 symlink 時都會重讀；共用資料夾以外的 symlink 照 git 的方式跟著走、跟著走後落進共用資料夾的檔案與 hook 資料夾照樣防護；`check/reach.rs` 的單元測試：只跟隨共用資料夾以外的 symlink、迴圈會結束）；端對端：外置 git 資料夾的相對 `core.hooksPath`（含全域設定裡的，以及時期中才改成相對值時不等下一次全面掃描）、主要儲存庫與工作樹分開共用時主要設定裡的相對 `core.hooksPath`、從外面 include 進本資料夾與另一個共用資料夾的檔案（含其中指定的 hook 資料夾；檔案在帳號開始前一刻原樣存過時，共用前就有的設定保留）、讀不到外面的設定（`.git` 檔被移走、放回後再被移走、讀得到後留下）、時期中改了外面的設定、git 資料夾的設定與被 include 的檔案是共用資料夾以外的 symlink 時 `.git` 檔留下、經由共用資料夾以外的 symlink include 進共用資料夾的檔案被撤銷新加的設定，每一種都以真正的 git 證明種在 hook 資料夾裡的 hook 不會執行（先在未受防護時證明它會執行）；通往外部設定的路徑改變之後（工作樹的 git 資料夾換成檔案再換回、換成 symlink 再改指另一個儲存庫或不在任何共用資料夾裡的儲存庫、防護重新啟動時它正好是檔案），種在新設定指定的 hook 資料夾裡的 hook 被移走，git 不會執行；hook 資料夾的起點（`check/bases.rs` 的單元測試：`core.worktree` 從 git 資料夾算起、不跟隨連結的設定檔、接收推送時從 git 資料夾算起）；端對端：子模組的工作樹、同一個共用資料夾裡用 `--separate-git-dir` 建立的工作樹裡的相對 `core.hooksPath`、推送進共用資料夾裡的儲存庫時 git 資料夾裡的 hook 資料夾，以及子模組的 `.git` 檔與 `core.worktree` 都被拿掉之後，種在它工作樹裡的 hook 仍被移走，git 寫回 `.git` 檔後也不會執行，每一種同樣先在未受防護時證明 hook 會執行；全域設定（`global.rs` 的單元測試：設定檔本身與它指到的 hook 資料夾、範本資料夾、被 include 的檔案，相對的 include 從被指名的位置算起，路徑跟著共用資料夾以外的 symlink 走；讀過的檔案有變、原本不存在的出現、symlink 改指別處時要重讀；FIFO 不會卡住，讀不到時保留之前讀到的路徑；相對的 `core.hooksPath` 留給每個儲存庫算，`~user/`、`%(prefix)/` 不算，時期中使用者自己的值不限個數、其他用過的值一直算到時期結束、最多記 64 個；`check/reach.rs`：共用資料夾以被共用時的路徑認定；`engine/work.rs`：全域設定指到的路徑有事件時交給全域檢查）；端對端：全域設定檔是指進共用資料夾的 symlink（撤銷的設定可以放回並留下）、`XDG_CONFIG_HOME` 在共用資料夾裡、經由共用資料夾以外的 symlink 與共用資料夾裡使用者自己的 symlink include 的檔案、經由共用資料夾以外的 symlink 指到的 hook 資料夾與範本資料夾（之後新建的儲存庫）、時期中 symlink 改指另一個檔案；全域設定裡相對的 `core.hooksPath` 指到每個共用儲存庫工作樹頂層的資料夾、接收推送時 git 資料夾裡的資料夾，以及時期中才改成相對值時已經共用的儲存庫（防護看過的不等下一次全面掃描）；全域設定放在共用資料夾裡、相對的 `core.hooksPath` 被暫時改掉一次或連改兩次時，種在時期裡用過的那個資料夾的 hook（含防護在帳號執行中重新啟動、全域設定被寫進許多其他值之後）；儲存庫自己的設定經由共用資料夾以外的 symlink include 的檔案與指到的 hook 資料夾、時期中 symlink 改指別處，每一種都以真正的 git 證明 hook 不會執行（先在未受防護時證明它會執行）；儲存庫自己的設定指到別處（`tests/guard/across.rs`）：另一個共用資料夾裡的 hook 資料夾與被 include 的檔案、經由共用資料夾以外的 symlink 指過去、經由共用資料夾以外的檔案繞回來、兩個資料夾先後受防護的兩種次序、時期中才指到那裡時開始防護、拿掉設定後不再防護、執行中的帳號都不能修改那個儲存庫（例如只能讀取）時照樣防護，每一種同樣先在未受防護時證明 hook 會執行；防護在帳號執行中重新啟動（`tests/guard/global_restart.rs`）：全域設定經由共用資料夾裡使用者自己的 symlink 讀到的檔案，以及還沒有基準的檔案，其中使用者自己的相對 `core.hooksPath` 照樣算，帳號自己寫的值與帳號自己放的 symlink 通往的值不算；每秒比對的單元測試：看磁碟卡住時其他資料夾照常檢查，卡住的那一項先跳過；以真正的 `/usr/bin/git` 證明撤銷後 `git status` 不再執行 fsmonitor、`git commit` 不再執行 hook（同時以未受防護的儲存庫證明攻擊本身有效）。
- `cargo test -p cm-daemon --features fake --test guard`：帳號執行時寫入的設定被撤銷、送出通知（含 `id` 與帳號）、`guard.list`、`guard.restore` 與錯誤碼、帳號停止後的變更成為基準；帳號執行中才共用的資料夾保留原有的 `.git` 檔，之後種的指標被移走並通知。測試的專案資料夾放在系統暫存資料夾：正在執行的 Claude Manager 若也防護著這份原始碼，會先把種在裡面的東西拿走。
- `cargo test -p cm-cli --test guard`：`cm guard list`（含 `--json`）與 `cm guard restore`。

## 已知限制與殘留風險

- **工作樹裡被 hook 執行的程式碼**：hook 常執行工作樹裡的檔案（husky 的 `.husky/<hook>`、`pre-commit` 框架、lint-staged、npm scripts、Makefile，或 symlink 到工作樹的 hook）。VM 改這些檔案和改一般程式碼無法區分，防護不處理。使用者自己的 hook 會照常執行它們。
- **時間差炸彈**：沒有寫入帳號時，Mac 上的 git 寫出的東西都算使用者的。例如 VM 推上一個含「內嵌 bare 儲存庫」（工作樹裡的 `foo/HEAD`、`foo/config`、`foo/hooks/…`）的 commit，使用者在帳號停止時 checkout，它就成為基準。建議使用者在全域設定加 `safe.bareRepository = explicit`。
- **連往 VM 指定的伺服器**：`remote.*.url`、`http.proxy` 等不擋，Mac 上的 `git fetch` 會直接連到 VM 指定的位址，對方看得到 Mac 的真實 IP（繞過帳號的代理伺服器）。
- **PATH 裡的共用資料夾**：使用者的 PATH 若含有共用資料夾裡的路徑（例如 `./node_modules/.bin`），VM 可替換其中的程式；這不只是 git 的問題。
- **共用資料夾裡的 symlink**：`core.worktree` 等在資料夾內的路徑，之後可能被換成指向外面的 symlink；防護只在設定改變時判斷（hook 資料夾與被 include 的檔案除外：它們本身或上層換成 symlink 時，照〈撤銷〉的連結規則處理）。hook 資料夾的起點也照字面的路徑算，不跟著路徑裡的 symlink 走。
- **使用者自己在帳號執行時改設定**：也會被撤銷（決定 3 的取捨）；可在通知或 `cm guard restore` 放回。
- **無法預知的 hook 起點**：設定了 `core.worktree`、而在它指的工作樹之外執行 git 時，不需要工作樹的指令（例如 `git push` 的 pre-push）從當時的目前資料夾找 hook；明確指定 git 資料夾（`--git-dir`、`GIT_DIR`）而沒有 `core.worktree` 時，git 把目前資料夾當成工作樹。這些位置無法預知，防護不處理。接收推送時從 git 資料夾算起的 `core.hooksPath`，算出來是 git 資料夾本身或包住它的資料夾（例如值是 `.`、`..`）時不防護（見〈hook 資料夾的起點〉）。防護重新啟動後只認得當時還在的起點；之前被拿掉的，要等 git 把 `.git` 檔或 `core.worktree` 寫回、防護看到之後才再防護。
- **讀不到外部 git 資料夾的設定時**：寫入帳號執行中，那個工作樹的 `.git` 檔會被移走，工作樹暫時無法使用 git，放回後仍讀不到會再被移走。常見原因是 daemon 沒有讀那個位置的權限（例如 macOS 的檔案與資料夾權限），或設定檔是共用資料夾裡的連結。
- **共用資料夾以外的設定與 symlink 在時期中被改**：外部 git 資料夾的設定、儲存庫自己的設定從共用資料夾以外 include 的檔案或全域設定被改、通往它們的路徑改變（git 資料夾換成檔案或 symlink、路徑上共用資料夾以外的 symlink 改指別處），以及儲存庫自己的設定寫的路徑上共用資料夾以外的 symlink 改指別處時，防護最多約 1 秒後才重讀、重新檢查；所在的磁碟沒有回應時，要等它回應以後（見〈監看與掃描〉）。全域設定裡出現新的相對 `core.hooksPath` 時，防護看過的 git 資料夾和其他全域設定的改變一樣，最多約 1 秒後照新的值檢查；還沒看過的（例如事件遺失時新出現的儲存庫），以及時期中超過 64 個以後出現的其他值，要等全面掃描：同一個掃描結束後至少隔 5 秒才再做，再加上走訪的時間。使用者自己的值與時期中已經記住的值不受影響（見〈什麼算儲存庫〉的全域設定）。
- **防護在帳號執行中重新啟動時**：共用資料夾裡的全域設定檔還沒有基準、內容又是時期裡才改過的，防護不知道使用者原本的值；其中相對的 `core.hooksPath` 不算使用者自己的，只在 64 個的範圍內記住，超過時，照新的值檢查要等全面掃描（見上一項）。
- **不受防護的儲存庫指到共用資料夾**：不在任何受防護資料夾裡的儲存庫（所在的資料夾沒有共用，或所有帳號都只能讀取），自己的設定把 include 或 `core.hooksPath` 指到共用資料夾裡時，防護不知道有它，那裡的檔案與 hook 資料夾不會因此受防護。全域設定與外部 git 資料夾的設定不在此限。
- **讀不到儲存庫自己的設定指到的檔案時**：共用資料夾以外的檔案讀不到（例如權限不足）時，防護不知道它寫了什麼，只照樣防護之前讀到的去處（見〈儲存庫自己的設定指到別處〉）。
- **全域設定的範圍**：防護讀 `~/.gitconfig` 與 `$XDG_CONFIG_HOME/git/config`（daemon 啟動時的 `XDG_CONFIG_HOME`）。系統設定（`/etc/gitconfig`、git 安裝位置的 `etc/gitconfig`），以及用 `GIT_CONFIG_GLOBAL`、`GIT_CONFIG_SYSTEM`、`GIT_CONFIG_COUNT` 等環境變數或 `-c` 給個別 git 指令的設定，防護不讀；全域設定裡相對的 `init.templateDir` 隨 git 執行的位置而變，防護不算；全域設定與儲存庫自己的設定裡防護無法解析的路徑寫法（`~user/`、`%(prefix)/`），防護不知道指到哪裡。這些路徑指到的共用資料夾裡的檔案與資料夾不受防護。
- **讀不到外部設定、而只有別的資料夾有帳號在執行**：`.git` 檔所在的資料夾沒有寫入帳號在執行時，`.git` 檔不會因為讀不到而被移走；那份設定若以絕對路徑把 hook 資料夾指到其他正有帳號在執行的共用資料夾，這段期間那個資料夾不知道要防護它。
- **1 秒寬限**：帳號開始前 1 秒內做的變更，若事件還沒處理就被當成帳號的（帳號已在執行時才共用的新資料夾不往回推，見〈新共用的資料夾〉）。
- **反應時間**：事件約 0.2 秒後送達；撤銷前的這段時間，Mac 上剛好執行的 git 仍可能讀到危險設定。
- **防護無法啟動**時 daemon 照常執行並記錄錯誤，共用儲存庫沒有防護（沒有阻止帳號啟動）。
- **停止時仍有帳號在執行**（正常結束或當掉）：時期留在磁碟上，下次啟動會檢查整個時期內的變更，包括 Claude Manager 沒在執行時使用者自己做的變更；其中的危險設定會被撤銷並通知（可放回）。
- **網路卷宗**：FSEvents 對網路卷宗可能不送事件，這時只剩帳號開始與停止時的全面掃描。
- **沒有回應的網路磁碟**：每秒比對會先跳過它（見〈監看與掃描〉），但檢查某個儲存庫時，它自己的設定或 `.git` 檔指到沒有回應的網路磁碟，那一次檢查仍會等到它回應，這段時間其他資料夾的檢查也跟著等。
- **大小寫敏感的磁碟**：名稱比對不分大小寫，在大小寫敏感的磁碟上會多防護一些不會被 git 使用的路徑。
- **設定裡的路徑寫法和磁碟上的不同**：使用者自己的設定裡，路徑和磁碟上的寫法不一致時（非 ASCII 字母的大小寫、Unicode 的組合與分解寫法、Windows 的 8.3 短名），防護可能判斷它不在共用資料夾裡而不防護。只差 ASCII 大小寫時判斷得出來，但事件的路徑對不上，要等下一次檢查這個儲存庫（例如帳號開始時的全面掃描）才會看到那裡的變更。在 Mac 上用 `git config` 寫入時，git 會先換成組合寫法。

## Windows：Linux 寫的指標（2026-11-13）

- **問題**：Windows 上共用資料夾 `C:\Users\x\repo` 在 Linux 裡是 `/mnt/cm-host/c/Users/x/repo`（Mac 上兩邊路徑相同）。Linux 裡的 `git worktree add` 把絕對路徑寫進工作樹的 `.git` 檔（`gitdir: /mnt/cm-host/c/Users/x/repo/.git/worktrees/<名稱>`）與 `.git/worktrees/<名稱>/gitdir`。防護原本照 Windows 的讀法把它當成目前磁碟根目錄下的 `\mnt\cm-host\…`，判定指向資料夾外而移走 `.git` 檔，所以 Windows 上無法從 Linux 建立工作樹（帳號協作也因此失敗）。
- **現在**：`.git` 檔的 `gitdir:`、`commondir`、連結工作樹的 `gitdir` 檔，內容是絕對的 `/mnt/cm-host/<磁碟>/…` 時，先用和分享資料夾相同的規則換回 `<磁碟>:\…`（`cm_model::windows_host_path`：單一小寫磁碟代號；沒有 `.`、`..`、空的路徑段；沒有控制字元、`\`、`:`；`/mnt/cm-host/<磁碟>` 本身是磁碟根目錄），再照原本的規則判斷：在共用資料夾內就留下，目標照常檢查；其他一切（別的 `/…` Linux 路徑、別的磁碟或資料夾、不合規則的寫法）照舊算指向外面而移走。相對路徑照舊。Mac 不換。
- **為什麼可以留下**：Windows 上的 git 仍把這種指標讀成 `\mnt\cm-host\…`，那裡通常什麼都沒有，git 只會回報不是儲存庫。那個位置若在某個可寫的共用資料夾內，裡面的 git 資料夾本來就受防護；不在的話 VM 寫不到。
- **設定值不換**：`core.worktree`、`submodule.*.gitdir`、`include.path`／`includeIf.*.path`、`core.hooksPath` 由 Windows 上的 git 自己讀，同樣讀成 `\mnt\cm-host\…`，而不是 Linux 指的資料夾。防護要守的是 Windows 上的 git：換算的話，`core.worktree` 會被留下，Windows 上的 git 卻會把資料夾外的 `\mnt\cm-host\…` 當成工作樹；include 與 hook 資料夾則會去防護 Windows 上的 git 根本不讀的位置。所以這些設定照舊以 Windows 的讀法判斷：`/mnt/cm-host/…` 的 `core.worktree`、`submodule.*.gitdir` 仍會被撤銷。git 為子模組寫的 `core.worktree` 是相對路徑，不受影響。
- **限制**：Linux 建立的工作樹，Windows 上的 git 不能直接使用（原因同上）。
- **測試**：`cm-model` 的換算規則在每個平台都測；`cm-gitguard` 的 Windows 單元測試（`path_text`、`repo`、`rules`）與 `tests/windows.rs` 的端對端測試：指向資料夾內的 `.git` 檔與 `commondir` 留下；指向 `C:\Windows`、`/home/…`、別的磁碟，以及 `cc`、大寫磁碟代號、含 `..` 的寫法都被移走。

## 實機確認（2026-10-14）

用真實的 Linux 帳號（release 版 daemon，獨立的 `CM_HOME`）共用一個測試 repo，從 Linux 裡改它。只在 Mac 上、對一個共用資料夾裡的儲存庫自己的設定與 hook 做過；其他情況（外部 git 資料夾、全域設定、指到別的共用資料夾、Windows）由〈測試〉的自動測試涵蓋，那些測試在本機寫檔，沒有經過 VM：

- `git config core.fsmonitor /tmp/x`：Linux 寫入後 2 秒內，Mac 上的 `.git/config` 已不含這個鍵，`cm guard list` 出現第 1 項。Linux 對共用資料夾的寫入確實會觸發 Mac 端的 FSEvents。
- 寫入可執行的 `.git/hooks/post-checkout`（會建立標記檔）：2 秒後 Mac 上的 hook 已移走；在 Mac 上 `git checkout -b` 沒有建立標記檔。
- `cm guard restore 1`：設定原樣放回。
