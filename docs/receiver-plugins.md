# 接收端外掛：伺服器下發、帳號 Linux 自動安裝

席位提供者（監控的接收端）可能要求它的員工在 Claude Code 旁邊裝自己的外掛，例如回報用量的 Claude Code 外掛和常駐服務。管理員在後台的接收端上傳外掛包；Linux 裡 Claude Code 登入的 email 綁定在這個接收端的帳號，Claude Manager 會自動在帳號的 Linux 裡以 root 安裝；郵箱停用、移到別的接收端、被刪除，或外掛被刪除時自動移除。監控本身見 `docs/monitoring.md`。

## 使用者的決定（2026-11-15）

- 外掛包可以帶安裝與移除腳本，客戶端在帳號的 Linux 裡以 root 執行。
- 格式：zip，根目錄放 `install.sh`（必要）與 `uninstall.sh`（可選）。
- 放進 0.1.26。

## 外掛包

後台上傳時與客戶端安裝前都以同一套規則檢查，不合格就拒絕：

- zip，最多 16 MiB；最多 1000 個項目；解壓後合計最多 64 MiB。只能用 stored 或 deflate，不能加密。
- 檔案從第一個位元組起就是第一個項目，項目一個緊接一個，最後一個之後緊接中央目錄：前面、中間、後面都不能多出資料。
- 資料描述區（通用旗標第 3 位元，CRC 與大小寫在資料後面）只能用在 deflate 的項目：Finder 的「壓縮」與 `ditto` 就是這樣寫的，可以接受；中央目錄與本機標頭的旗標必須一致，描述區必須重複中央目錄的 CRC 與大小。stored 的項目不能用（沒有中央目錄就分不出資料在哪裡結束）。壓縮方法、項目的排列與資料描述區由伺服器與 daemon 檢查；Linux 的 helper 依中央目錄讀取，只另外拒絕加密。
- 名稱是 UTF-8 相對路徑：不以 `/` 開頭、不含 `..` 這一段、不含 `\` 和 NUL，正規化後不重複。不能有符號連結或其他特殊檔案。
- `install.sh` 在根目錄；或者所有項目都在同一個頂層資料夾裡，`install.sh` 在那個資料夾裡（該資料夾會被拿掉，視為根目錄）。`uninstall.sh` 在同一層，可有可無。
- `__MACOSX`：正規化後的路徑是 `__MACOSX` 或以 `__MACOSX/` 開頭（大小寫相同）的項目，是 Finder 的「壓縮」與 `ditto` 放 AppleDouble 檔的地方。它們照樣受每一條規則檢查（名稱、連結、大小、數量、重複），但找 `install.sh`、`uninstall.sh` 與唯一的頂層資料夾時不算，也永遠不會被解開。其他位置的 `._<名稱>` 是一般檔案，照樣解開。
- 外掛名稱由管理員指定（預設是檔名去掉 `.zip`）：`[a-z0-9][a-z0-9._-]{0,63}`。同一個接收端同名的再上傳一次就是新版本，id 不變。
- 每個接收端最多 8 個外掛，依上傳順序安裝。

給廠商的約定（寫進後台的對接文件）：

- `install.sh` 以 `sh install.sh` 執行，身分 root，工作目錄是解開的外掛包，stdin 是 `/dev/null`，最多 300 秒。它要能重複執行：新版本會直接再執行一次新的 `install.sh`（升級），不會先執行舊的 `uninstall.sh`。
- umask `022`（`install.sh` 與 `uninstall.sh` 都是）：腳本建立的檔案預設是 0644、資料夾 0755，以其他使用者身分執行的服務與 Claude Code 讀得到。不該讓別人讀的檔案要自己 `chmod`。
- 腳本結束後（不論成功、失敗或逾時），它的 process group 裡還在執行的行程都會被結束：先送 SIGTERM，2 秒後還在的送 SIGKILL。要常駐的服務交給 systemd（例如 `systemctl enable --now`），不要在腳本裡用 `&` 或 `nohup` 留在背景。
- 環境變數只有 `PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin`、`HOME=/root`、`LANG=C.UTF-8`，以及 `CM_PLUGIN_ID`、`CM_PLUGIN_NAME`、`CM_PLUGIN_SHA256`、`CM_ACCOUNT_USER`（Claude Code 執行的 Linux 使用者）。
- 結束碼 0 是成功。輸出只保留最後 4 KiB，顯示在 App 與記錄裡，不要印出金鑰。
- 執行時的工作目錄是暫時的資料夾，安裝結束後會改名或刪掉。`install.sh` 要把需要的檔案複製到自己的位置，不要讓服務或設定指向外掛包所在的資料夾。
- 外掛不再列給這個帳號時（郵箱停用、移到別的接收端、被刪除，或外掛被刪除）執行 `uninstall.sh`（有的話，最多 120 秒），之後刪掉解開的檔案。
- 安裝失敗時：之前有成功裝過的版本就留著那個版本，移除時執行它的 `uninstall.sh`；還沒有成功裝過的版本時留著這次的外掛包，移除時照樣執行它的 `uninstall.sh`。所以 `uninstall.sh` 要能收拾只做到一半的安裝（要刪的東西可能不存在）。
- 不要在 `/var/lib/cm/plugins/` 底下掛載任何東西（例如 `mount --bind`）。刪除時不會進入其他掛載點：遇到就停下並回報錯誤，外掛的資料夾與狀態會留著，直到掛載解除後的下一次移除。
- 解開的檔案歸 root：資料夾 0755、檔案 0644，zip 標成可執行的檔案是 0755。

## 伺服器 → 客戶端

`GET /v1/monitoring` 的回答多一個欄位 `plugins`，是伺服器簽章文件（與元件清單相同的信封與金鑰，`api.md` §1.3）的陣列。舊客戶端不認得這個欄位，會略過。

```json
{"v":1,"typ":"monitorPlugin","id":"<uuid>","name":"cm-report","sha256":"<64 hex>","size":253625,"hashes":["<64 hex>"],"issuedAt":"2026-11-15T00:00:00Z"}
```

- `hashes`：列在這個外掛所屬接收端底下、啟用中，而且還沒有綁定使用者或綁定的正是這次請求的使用者的郵箱的雜湊，鹽與 `hashes` 相同（綁定見 `docs/monitoring.md`：第一個被收下回報的使用者）。一個也不剩的文件不列出。所以同一個 email 被別的使用者先綁定時，後來的使用者不會裝外掛。
- 陣列依接收端、再依上傳順序排列。客戶端依序安裝。
- 文件在每次請求時簽發；客戶端用內建的伺服器公鑰驗證，驗不過、內容不合格，或 `issuedAt` 早於 24 小時前、晚於 1 小時後的單筆略過（記一行警告），不影響其他的。只要有一份略過，這次的清單就不移除任何外掛、也不清下載快取（避免時鐘不準時反覆移除又重裝）；合格的照樣安裝。

`GET /v1/monitoring/plugins/{id}`：外掛包原始的 zip 位元組（`application/zip`）。驗證方式與 `/v1/monitoring` 相同（已登入的裝置），有頻率限制。客戶端以簽章文件裡的 `size` 與 `sha256` 核對，不符就丟掉。

## 客戶端

**誰要裝什麼**（daemon 的 `monitoring`；登入的是 Claude Code，或 Claude Code 沒登入時的桌面版，見 `docs/monitoring.md`〈哪些帳號〉）：帳號的 Linux 正在執行，而且帳號是被監控的席位（`docs/monitoring.md`〈哪些帳號〉）時，它要的外掛是 `hashes` 含有它的雜湊的那些。只在這次登入後成功拿到清單時才調整；拿不到清單時什麼都不改。

**什麼時候**：席位開始時（帳號開機、Claude 登入）、每次重新拿到清單時、上次安裝失敗後的下一次清單更新時。帳號第一次開機的安裝（套件、Claude Code）還在進行時先等它結束，免得 `install.sh` 撞上忙碌的 apt。每個席位最多 8 個外掛，依清單順序。

**記得誰裝過**：可能裝了外掛的帳號記在 `<資料>/monitoring/plugin-accounts.json`，所以帳號不再是席位時（即使中間 daemon 重開過）也會移除它的外掛；從沒裝過的帳號不會被詢問。

**下載**：存在 `<資料>/monitor-plugins/<sha256>.zip`（先寫暫存檔、核對大小與 SHA-256 後才改名）。不再被任何外掛用到的檔案在下一次調整時刪掉。送進 Linux 之前在這台電腦上再檢查一次 zip 的規則。

**在 Linux 裡**（`cm-instance` 的 `receiver_plugins`，root 的 helper 經 `sudo -n` 執行）：

- 每個外掛在 `/var/lib/cm/plugins/<id>/`（上層 0700，歸 root）：`files/` 是解開的外掛包，`state.json` 記 `{id, name, sha256, installedSha256, state: installed|failed, exitCode, at, output}`（`sha256` 是最近一次嘗試的版本，`installedSha256` 是 `files/` 裡成功裝好的版本，沒有就是 `null`）。
- 安裝：zip 由 stdin 送進去，再檢查一次，解到 `<id>/.new-<sha256>/`（新建資料夾、不跟隨符號連結），在那裡以 umask 022 執行 `install.sh`（新 process group；腳本結束後，不論成敗都結束整組，逾時也一樣）。成功就換成 `files/`，記 `installed`；失敗時，有裝好過的版本就留著舊的 `files/`，沒有的話把這次失敗的外掛包留成 `files/`，讓之後的移除仍能執行它的 `uninstall.sh`；都記 `failed` 與輸出。
- 同一個 `(id, sha256)` 已經是 `installed` 就不再執行。
- 移除：執行 `files/uninstall.sh`（有的話，`CM_PLUGIN_SHA256` 是 `files/` 裡那個版本），不論結果都刪掉 `<id>/`；失敗只記錄與回報一次。刪除不跨進任何掛載點（比對 `st_dev` 與 mount id），讀不到 mount id 時拒絕刪除，`state.json` 留著讓背景服務仍看得到。
- 目前裝了哪些：helper 的 `status` 印出每個 `state.json`。

**介面**：`InstanceStatus.receiverPlugins`（空的時候不送）：

```json
[{"name":"cm-report","state":"installed"},{"name":"other","state":"failed","detail":"install.sh exited with 1: …"}]
```

`state`：`installing`、`installed`、`failed`、`removing`。App 在帳號的「團隊管理」標示裡列出這些外掛與狀態。

## Rust 介面（cm-instance）

```rust
pub struct PluginPackage { pub id: Uuid, pub name: String, pub sha256: String, pub zip: Bytes }
pub enum PluginState { Installed, Failed }
pub struct InstalledPlugin { pub id: Uuid, pub name: String, pub sha256: String, pub state: PluginState, pub exit_code: Option<i32>, pub output: String }
pub enum InstallOutcome { Installed, Failed { exit_code: Option<i32>, output: String } }
pub enum RemoveOutcome { Removed, UninstallFailed { exit_code: Option<i32>, output: String } }

impl InstanceRuntime {
    pub async fn receiver_plugins(&self) -> Result<Vec<InstalledPlugin>>;
    pub async fn install_receiver_plugin(&self, plugin: &PluginPackage) -> Result<InstallOutcome>;
    pub async fn remove_receiver_plugin(&self, id: Uuid) -> Result<RemoveOutcome>;
}
```

## 安全

- 這等於讓後台能在被監控帳號的 Linux 裡以 root 執行程式；Linux 有權改寫這個帳號可寫的共用資料夾。上傳外掛只限擁有者；把郵箱放進有外掛的接收端（新增、改接收端、重新啟用）也只限擁有者；都記入稽核紀錄。伺服器的簽章金鑰與資料庫等同能在這些帳號裡執行程式，要以同等級保護。
- 只有伺服器簽過、而且 SHA-256 相符的外掛包才會執行；只裝在雜湊相符的帳號裡，其他帳號不受影響，email 也不離開這台電腦。
- zip 在後台、這台電腦、Linux 裡各檢查一次；解壓不跟隨符號連結、不寫出資料夾以外。
- 腳本只在帳號的 Linux 裡執行，從不在這台電腦上執行；有時間上限，輸出有長度上限。
- 帳號的「團隊管理」標示列出裝了哪些外掛，使用者看得到。
- 任何登入的裝置都能下載外掛包，所以外掛包裡不應放秘密；廠商需要的憑證應由外掛自己向廠商申請。

## 完成標準

- 自動測試：後台的上傳檢查（每條規則）、文件簽發與 `hashes`、下載；客戶端的簽章驗證、清單解析、下載與快取、席位該裝什麼、helper 的安裝／升級／移除／逾時／不合格的 zip；App 的標示畫面。
- 實測（Mac 與 Windows，測試帳號）：後台上傳 cm-report（補上 `install.sh`），綁定測試帳號的 email，帳號開機後自動裝好、`systemctl is-active cm-telemetryd` 為 `active`；上傳新版本會升級；郵箱停用或移到別的接收端後移除；沒綁定的帳號什麼都沒裝。
