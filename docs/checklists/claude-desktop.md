# 桌面版實機檢查清單

在拋棄式帳號或使用者同意的測試帳號上，親手走一遍桌面版。自動化的部分（`e2e desktop`、`e2e desktop-install`、各 crate 的測試）見 `docs/claude-desktop.md`；這份只列需要人眼與真實輸入法、真實登入的項目。

## 準備

- Mac：開發版或測試版 App，帳號的 Linux 能開機、代理可用。
- 登入方式三選一：Claude 帳號（email 加驗證碼）、Claude API 帳號（登入畫面的「Use your Claude API (Console) account」，自己貼上 API 密鑰）、第三方接入（☰ → Help → Troubleshooting → Enable Developer Mode，再 ☰ → Developer → Configure Third-Party Inference…）。密鑰一律由使用者自己貼上。

## 1. 開啟與安裝

- [ ] 總覽按「桌面版」：帳號沒在跑時先顯示「正在啟動沙箱…」，第一次顯示「正在安裝桌面版 · 已下載 …」，之後「正在開啟桌面版…」，最後出現 Claude 視窗。
- [ ] 再按一次只把視窗帶到前面，不會開第二個。
- [ ] 關掉視窗後再按，視窗回來，登入狀態還在。
- [ ] 停止帳號：桌面版視窗跟著關閉，總覽沒有殘留狀態。

## 2. 外觀（Mac）

- [ ] 上方的薄頂列和 Claude 的頂端同色（淺色、深色各看一次），紅綠燈在頂列裡，沒有擋到 Claude 左上角的選單按鈕。
- [ ] Claude 自己的最小化、最大化、關閉按鈕沒有出現。
- [ ] 拖頂列可以移動視窗；點兩下頂列放大或還原。
- [ ] 拉視窗邊緣縮放，內容跟著重排，沒有殘影或錯位。
- [ ] 在 Retina 與一般螢幕之間拖動視窗，字都清楚。

## 2.1 Dock 與工作列

- [ ] Mac：開桌面版後 Dock 多一個「Claude」圖示（Claude 自己的圖示，右下角是這個帳號的頭像徽章），和 Claude Manager 的圖示分開；開第二個帳號的桌面版再多一個，徽章不同。
- [ ] Mac：第一次安裝期間 Dock 圖示是替代圖示加徽章，Claude Desktop 開起來後換成 Claude 的圖示；再開一次一開始就是 Claude 的圖示。
- [ ] Mac：⌘Tab、選單列 App 名稱、Dock 選單（只列這個帳號的視窗）都是「Claude」；Claude Manager 的 Dock 選單不再列桌面版視窗。
- [ ] Mac：Dock 選單的「結束」或選單列「結束 Claude」只關掉這個帳號的桌面版，總覽的狀態跟著消失；Claude Manager 不受影響。
- [ ] Mac：安裝期間待在 Claude Manager，第一個視窗出現時直接到前面；切到別的 App 時只在 Dock 跳動。再按「桌面版」把小程式帶到前面。
- [ ] Mac：結束 Claude Manager（讓帳號繼續執行）後桌面版照用；再開 Claude Manager，總覽仍顯示它在執行，按「桌面版」帶到前面。選擇停止所有帳號時桌面版跟著關。
- [ ] Mac：改帳號名稱、顏色或照片，Dock 徽章跟著變。
- [ ] Windows：每個帳號的桌面版在工作列是自己的一組，圖示是 Claude 加帳號徽章（100%、150% 縮放各看一次），和 Claude Manager 分開；Alt+Tab 的小圖示也是。
- [ ] Windows：工作列右鍵看到「Claude · 帳號名稱」；釘選後關掉桌面版，點釘選的圖示會開那個帳號的桌面版（Claude Manager 沒在執行時也會先啟動它）。

## 3. 輸入

- [ ] 英文打字、Backspace、方向鍵、⌘A／⌘C／⌘X／⌘V、⌘Z 都正常。
- [ ] 注音（或拼音）輸入：選字窗出現在游標旁，組字中的字有底線，選字後正確送出；Enter 在組字中只確認選字，不會送出訊息。
- [ ] ⌘W 關視窗、⌘M 縮到 Dock、⌘Q 結束桌面版（不會結束 Claude Manager）。
- [ ] 觸控板捲動速度與 Mac 原生程式接近；滑鼠滾輪一格一格捲。
- [ ] 右鍵選單、下拉選單出現在正確位置，點外面會關閉。

## 4. 剪貼簿與連結

- [ ] 在 Mac 複製文字，到桌面版 ⌘V 貼上。
- [ ] 在桌面版複製文字，到 Mac 其他程式貼上（「從 Linux 拷貝」開著時）；關掉該偏好後不會寫入。
- [ ] 點 Claude 裡的網頁連結：在該帳號自己的瀏覽器開啟，不是 Mac 的預設瀏覽器。
- [ ] Code 分頁回覆裡共用資料夾的檔案連結，按右鍵 →「在檔案管理器中顯示」（Show in File Manager）：Finder 打開並選取那個檔案（檔名有中文、空格也一樣），沒有出現 Linux 的「Open With…」視窗；「打開方式」用 Mac 的預設 App 打開。
- [ ] 共用資料夾以外的檔案（例如 ☰ › Help › Troubleshooting › Show Logs in File Manager，zip 存在 Linux 家目錄）：什麼都不打開，也沒有 Linux 視窗。

## 5. 功能

- [ ] 送一則對話，回覆串流顯示順暢。
- [ ] Claude Code 分頁選了資料夾（見下方〈5.1 選資料夾〉）之後能執行一個小任務。
- [ ] 選檔對話框（上傳附件）能打開並選到共用資料夾裡的檔案。
- [ ] 桌面版開著時，總覽帳號列下方出現「桌面版左側清單只列它自己開的對話…」的說明與選單路徑；按 × 關掉後，其他帳號開桌面版也不再出現，重開 App 仍不出現。
- [ ] 公司管理過的帳號（Mock：開發選單「讓 Work 終端機的 Claude Code 登出公司席位」）開桌面版：帳號列出現琥珀色提醒「…終端機裡的 Claude Code 沒有登入公司帳號…」與「打開終端機」，按下開出 Claude 分頁；按 ✕ 後這個帳號不再出現，其他帳號不受影響；終端機登入席位後提醒消失；從未當過席位的帳號不出現。
- [ ] 照說明在桌面版選 ☰ › Help › Troubleshooting › Import Claude Code CLI Sessions…：跳出「Import N Claude Code sessions?」，確認後終端機與 App 裡在共用資料夾的對話出現在左側清單，打開能續聊。
- [ ] 在桌面版 Code 分頁開始一段對話：App 的對話列表與終端機 `/resume` 看得到它。
- [ ] 桌面版開著時，在帳號設定 › 沙箱把任務引擎從「硬體加速」改成「沙箱隔離」再改回來：桌面版 Code 分頁裡請 Claude 跑一次編譯（例如共用資料夾裡的 `cargo build`），選硬體加速時被引導改用 `host` 工具、選沙箱隔離時在 Linux 裡跑；聊天輸入框下方的選擇跟著變。

## 5.1 選資料夾（我們的選擇器，`docs/claude-desktop.md`〈選資料夾〉）

- [ ] Code 分頁選專案資料夾（或任何要資料夾的地方）：不再出現 Linux 的「Select folder」GTK 視窗，而是從桌面版視窗頂端落下我們的選擇器，後面的 Claude 畫面變暗；Mac 的頂列仍可拖動視窗。
- [ ] 預設在「本機電腦」：看得到個人資料夾、桌面、文件、下載項目與外接硬碟，點進資料夾、上一層、麵包屑都正常；Mac 第一次進桌面、文件、下載時系統會問一次權限（之前共用過就不問）。
- [ ] 選一個還沒共用的資料夾：按鈕寫「共用並選擇」、旁邊說明會共用給這個帳號；按下後 Claude 收到資料夾、Code 分頁能在裡面工作，App 的共用資料夾清單多了它，帳號沒有重開。
- [ ] 選一個已共用的資料夾（或「共用資料夾」頁的項目）：按鈕寫「選擇」，不重複共用。
- [ ] 選在別的共用資料夾裡面（共用給別的帳號）的資料夾：選擇器說明並提供「改為共用「外層資料夾」」；選包含共用資料夾的資料夾：提供「取代並共用」。
- [ ] 「新增資料夾」：輸入名稱後出現並被選取；不合法的名稱（含 `:` 或 `/`）有說明。
- [ ] 「用 Finder 選擇…」（Windows：「用檔案總管選擇…」）打開系統的選擇視窗，選完回到我們的選擇器並選取該資料夾。
- [ ] 「Linux」頁：從 Linux 家目錄開始，可點進資料夾並選擇，Claude 收到的是 Linux 路徑。
- [ ] 取消、Esc、點變暗的背景：選擇器關閉，Claude 視為取消，**不會**跳出「The file picker may not have opened / Restart Claude」。
- [ ] 鍵盤：方向鍵移動、Enter 選擇或進入、⌘↑（Windows Alt+↑）上一層、Tab 在側欄與清單間移動；VoiceOver（Windows：朗讀程式）讀得出地點、資料夾與共用說明。
- [ ] 選擇器開著時打字、捲動、貼上都不會進到後面的 Claude；關掉後游標回到 Claude。
- [ ] 選擇器開著時關掉那個 Claude 視窗：選擇器消失，Claude 視為取消；重新整理頁面（開發版）後選擇器仍在。
- [ ] 附加檔案（迴紋針）與另存新檔仍是 Linux 的 GTK 視窗（這一輪不接手）。
- [ ] 深色模式、小視窗（約 640×480）下版面不擠壞；Windows 125%、150% 縮放下清楚。

## 6. 資源

- [ ] 閒置時活動監視器裡 Claude Manager 與沙箱的 CPU 接近 0。
- [ ] 開著桌面版時記錄 Linux 用掉的記憶體；4 GB 上限下同時跑 Claude Code 是否吃緊。

## 7. Windows（測試電腦）

- [ ] 同 1、3、4、5；外觀改看無邊框視窗：Claude 自己的最小化、最大化、關閉按鈕可用，拖動頂端可移動、Snap 版面正常。
- [ ] 「在檔案管理器中顯示」：檔案總管打開並選取那個檔案（檔名有中文、空格也一樣）。
- [ ] 125%、150% 縮放下的清晰度（目前只做整數倍率，預期會略糊）。

## 8. 協作（從桌面版派工）

規則與判斷見 `docs/delegation.md`〈從桌面版派工〉。用擁有者同意的測試帳號。

**準備**：Main 開協作、清單裡有一個協作帳號（例如 Demo1）；一個測試 git 儲存庫共用給 Main；開 Main 的桌面版並登入，Code 分頁選這個儲存庫。另開一個終端機看 daemon log（`~/Library/Logs`）。

- [ ] 請 Claude 列出它的工具：有 `mcp__plugin_cm-desktop_team__*`；呼叫 `helpers` 不跳權限卡片。
- [ ] 新對話裡問 Claude「Claude Manager 的協作消息怎麼回來」：它知道工具名稱、不會有 `[Collaboration update]`、消息隨下一次呼叫帶回（`SessionStart` 指導有進去；沒有時記下 `/hooks` 看到什麼）。
- [ ] 在 Main 的終端機看 Code 分頁那個 Claude Code：`cat ~/.claude/sessions/*.json`（有沒有登記、`entrypoint`）、`ps -o pid,ppid,args -u "$USER"`（執行檔路徑、父程序是不是 `claude-desktop`）、`pwd` 對照 Code 分頁的工作資料夾（worktree 模式時要在共用資料夾內）。
- [ ] 請 Claude 用 `create_tasks` 派一個小任務給 Demo1：log 有 `a task's conversation is known … is_desktop=true`；協作頁出現任務，「派工」寫「Main 桌面版 → Demo1」，標題、狀態、進度、即時過程正常。
- [ ] 任務完成待驗收：協作頁列在「需要你處理」，寫「等桌面版的對話驗收」；log 有 `background review of a conversation waits … InDesktop`，沒有背景接續。通知卡片按「在桌面版開啟」把桌面版帶到前面。
- [ ] 在桌面版請 Claude「看一下任務」：它的回答提到任務完成與報告（`taskUpdates`）；協作頁的通知卡片消失；Claude 合併、測試後 `accept` 或 `send_back`，協作頁的狀態跟著變；送回時 Demo1 在同一段對話接著做。
- [ ] Demo1 傳話給主帳號（任務文字請它用 `message_main_account`）、問主帳號問題（`ask` 給 main）：桌面版下一次呼叫帶回，`answer` 之後 Demo1 接著做。
- [ ] 再派一個任務，完成前 ⌘Q 關掉桌面版：完成後約半分鐘 daemon 在背景接續那段對話並驗收（log `a background review started`）。再打開桌面版、打開那段對話：記下是否看得到背景驗收的那幾輪，續聊是否正常。
- [ ] 背景驗收進行中打開桌面版：log 有 `a background review hands its conversation to Claude Desktop, which opened`，那一輪停下；打開那段對話續聊正常（沒有兩個程式同時寫）。
- [ ] Code 分頁開著那段對話時，在 App 的歷史對話接續它：「使用中」的對話框寫「Main 的桌面版」，選分岔。
- [ ] 桌面版關著時在 App 的聊天檢視打開那段對話：派工的呼叫顯示成任務卡。
