# 跨帳號接續對話

Claude Code 用 `--resume` 接續一段另一個帳號開始的對話時，會在終端機問「This session belongs to another account」，沒人回答就停在那裡。這份文件說明 App 什麼時候替使用者回答、什麼時候交給使用者。協作接手時登入不同怎麼辦見 `docs/crew.md`；判斷「是誰的對話」兩邊用同一套規則（`chat::session_owner`）。

**這一版不替使用者回答**（`cross_account::ANSWERS` 為 `false`），因為還沒在兩個真的 claude.ai 帳號之間試過：runner 只認出這個問題、在 App 說明，按鍵一律留給使用者；設定頁不列「跨帳號接續對話」；daemon 不設 `session_consent`，所以協作接手時登入不同一律開新對話。`crossAccount.setConsent` 與偏好照樣在。下面「同意」與按鍵的部分是打開以後的做法。

## Claude Code 的問題

對話記錄裡的 `session-owner` 行（`accountUuid`、`organizationUuid`）記著是誰的；用 API key 時 `accountUuid` 是 `ANTHROPIC_API_KEY`、沒有 `organizationUuid`，哪一把都一樣，所以 key 換 key 不問，key 與登入之間會問（2.1.353 實測）。現在登入的帳號不同時（2.1.330 實測）：

- 第一屏：`Started as`、`Logged in as` 兩列（2.1.353 是 `Using`），選項 `Exit Claude Code`、`Change login`、`Copy to <帳號> and continue`，游標在第一個。名字太長時標籤與選項開頭單獨一列、名字接在下面幾列，名字最多 80 字元（之後是 `…`）。
- 選了複製，第二屏問 `Copy this session to <帳號>?`，選項 `Continue`、`Go Back`；開頭半秒不收按鍵，那時沒有游標，之後游標在 `Go Back`。
- 選 `Continue`：整段對話另存成新的 session id，擁有者是現在的帳號；原來的記錄不動。插件在新 session 的 `SessionStart`（`fork`）重新 `hello`，runner 之後就續接新的 id。
- 2.1.353 可能多一個 `Continue, and don't ask again for <帳號>`。App 從不選它：那是 Claude Code 自己記住的，使用者在 App 收回同意也撤不掉。
- 2.1.353 兩屏的頁尾都是小寫（`enter to confirm · esc to exit`）。有一邊是 API key 時，兩列帳號與選項之間多一段怎麼回去的話（`To go back, exit, … then resume.`），沒有 `Change login`；key 寫成 `API key (ANTHROPIC_API_KEY)`，叫不出原來帳號的名字時 `Started as` 只寫 `another account`，App 當作沒寫名字。

## 同意

- 偏好 `crossAccountConsents`：每個組織一筆 `{organization, agreedAt}`。只由 `crossAccount.setConsent` 改：只收 `gui`，從別台電腦放進來的連線一律拒絕；重複同意保留第一次的時間，收回就刪掉，立刻生效（runner 每按一次 Enter 前都再看一次）。
- 插件讀不到：`prefs.*` 裡清空，帳號狀態裡各登入的 `organization` 拿掉。
- 各登入屬於哪個組織：`cm_instance` 讀登入資料夾 `.claude.json` 的 `organizationUuid` 與 `organizationName`（名字最多 200 字元），放在 `InstanceStatus.engines` 的 `cli`、`desktop` 的 `organization`。
- 設定頁「跨帳號接續對話」（這一版不列出）依組織列出帳號；只有一個帳號的組織沒有開關（已同意的除外，好讓人關掉）。打開前確認，確認框寫明：整段對話（包括 Claude 讀過的檔案）會交給接手的帳號，這個組織的管理員可能看得到；隨時可以關。關掉不必確認。

## runner 怎麼回答

`chat/runner/account_switch.rs`，只看 `--resume` 啟動的對話，直到它第一次開始一輪。協作的領隊、成員與手機接手時，`chat::session_owner::judge` 判定 `Crossing::Agreed` 的就是用 `--resume` 接續、會出現這個問題的情形，三處都由這裡回答。

1. 畫面安靜 300 ms 後讀最下面 40 列（`cm_chat_screen::account_dialog`）。只認上面兩屏的確切樣子：每個選項都要認得，只能有一個 `Copy to`，它指向的帳號要和畫面說的現在帳號一樣，第二屏的說明要一字不差（換行不算），對話框下面不能有別的字；帳號與選項之間只認 2.1.353 怎麼回去的那一段，最多 8 列。2.1.330 與 2.1.353 的樣子都認得（頁尾不分大小寫；2.1.353 的實錄沒留下空白列，所以有沒有空白列都認），但只有和 2.1.330 實錄一模一樣的（`is_recorded`，頁尾也是大寫開頭）才會按鍵。認不出，但標題 `This session belongs to another account` 下面 8 列內有 `Started as`、再下面沒有輸入框或另一個對話框的橫線時，照樣說明（`unknown`）。只有標題不算：對話裡談到這個問題、或整個貼進來時不會誤報；還沒畫完的，等它再輸出、安靜下來後再看。
2. 認出第一屏就問 daemon（`cross_account::standing`）：兩邊同一個組織、而且使用者同意過這個組織，才是 `Agreed`。
3. 只有 `Agreed` 才按鍵：移到 `Copy to … and continue`，看到游標在那裡才按 Enter；第二屏等到它收按鍵，移到 `Continue`，看到游標在那裡才按 Enter；對話框消失就算完成。
4. 任何一步對不上：畫面不認得、選項變了、指向的帳號變了、逾時（問 daemon 10 秒、按鍵生效 3 秒、第二屏收按鍵 5 秒），就停下，不再按任何鍵。

沒有替使用者回答時，對話的 `ChatDesktop.accountDialog` 帶 `startedAs`、`signedInAs`（畫面上寫的名字）與原因：`notAgreed`（同一個組織、還沒同意；帶 `organization` 給設定頁）、`otherOrganization`、`stopped`、`unknown`。App 在對話上方用一兩句話說明發生了什麼（畫面寫了兩個名字就寫出來）、終端機裡各選項會怎樣，並提供「到終端機看」與「新開對話並附摘要」（同一個帳號與資料夾開新對話，訊息框預先填好這段對話的摘要，不自動送出）。使用者在終端機裡自己選，對話框消失，說明就收起來。

## 已知限制

- 畫面與按鍵只在 2.1.330 實際跑過（假登入、本機假 API）；2.1.353 只錄到一邊是 API key 的兩屏，兩個 claude.ai 帳號之間的樣子是從它的字串推的；都只說明、不按鍵。
- 對話框是靠 `Started as` 這幾個字認的：以後的版本改了這個說法，App 就不會說明，要跟著改。
- 記錄讀不到（例如只在帳號的 Linux 裡、Linux 沒在跑）就算不知道，不自動回答。
