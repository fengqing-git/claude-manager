# 帳號瀏覽器的 Linux／主機本機網站

> **團隊瀏覽器開著時不作用**：團隊瀏覽器（`docs/browser.md`）讓帳號改用帳號 Linux 裡的官方 Google Chrome，`localhost` 本來就是帳號自己的 Linux；開關開著時這套本機網站機制不作用，`browser.localServices.*` 回 `invalid_request`，既有規則保留，關掉後照舊生效。沒有團隊瀏覽器的人在 macOS 與 Windows 照舊使用以下內容。

狀態：2026-11-03（美西時間）。**Mac 私有環境的完整 Host 與兩個真正 VZ guest 案例已通過**，使用核心 `16effaa8…`、官方 MCP 1.12.0／32 tools，涵蓋帳號隔離、本機 HTTP／WebSocket、SW／快取／撤權及離線 Vite HMR。先前的錯誤碼、Worker 與 SW 錯誤回覆問題已修正；HMR 最後的失敗是測試頁重複加入 Vite base，修正 fixture 後已實測更新成功。仍未測「舊瀏覽器保持存活時直接切換 VM 世代」競態；Windows 的結果見 [Windows 帳號瀏覽器](browser-windows.md)的「2026-11-04 Windows 對等驗收」。這份結果不代表 Mac 已安裝替換或公開發佈。

## 使用者已確認的範圍

| 瀏覽器網址 | 固定目的地 | 各帳號獨立授權 |
|---|---|---|
| `http://localhost:P`、`http://127.0.0.1:P` | 目前帳號的 Linux loopback | `guest/P` |
| `http://host.cm.localhost:P` | Mac／Windows 的 `127.0.0.1:P` | `host/P` |

只接受 1–65535 的明確單一連接埠，全部帳號合計最多 64 條記錄，初始沒有授權；相同數字的 guest 與 host port 是不同權限。不接受任意目的位址、範圍或萬用字元。

邊界是 Chromium 正規化後的網址與明確 guest／host endpoint：例如 GURL 可能先把 `127.1` 正規化成 `127.0.0.1`，這仍只能到同帳號 Linux，不能宣稱原字串一定被拒絕。其他 `127/8` 目的地、非專用的 `*.localhost`、尾點名稱與 IPv6 literal 沒有新增例外。區網位址不屬於本機網站，由帳號的「區網」開關決定（`docs/browser.md`〈區網〉）。

`https`／`wss`、原始 Host、憑證與 CORS 驗證維持原狀。主機服務須接受 `host.cm.localhost`；HMR 若硬寫 `localhost`，仍會連到 Linux，應由開發伺服器設定主機專用名稱。CM 不改寫 Host 或代為停用服務驗證。

Service Worker／PWA 的範圍是**瀏覽器內**的 manifest、worker、離線與快取測試；不包含 OS 安裝、桌面捷徑或背景自啟，不擴大原本的主機整合權限。

## 已實作的後端

Migration `0013_browser_local_services.sql` 保存 `(instance_id, target, port, enabled)`，包含帳號外鍵、數值／target 約束及數量限制。管理 API 為：

- `browser.localServices.list`：讀取帳號規則，顯示網址由後端衍生。
- `browser.localServices.set`：新增／更新指定規則，`enabled` 必須明確提供。
- `browser.localServices.remove`：刪除指定帳號、target 與 port。

入口包含帳號設定與內建 Chrome DevTools MCP；一般網頁與 VM 普通網路封包不能自行授權。

### Claude 使用本機網站

新增的 MCP 工具為 `list_local_services({})`、`set_local_service({target, port, enabled})`、
`remove_local_service({target, port})`；只接受 `guest`／`host` 與明確單一 port，未知欄位直接拒絕，沒有可切換帳號或任意位址的參數。
連線綁定已啟用內建 Chrome DevTools MCP 的帳號，daemon 每次操作重新檢查此權限。
Claude 可自行管理該帳號的 `guest` 與 `host` 規則；`list_local_services` 只回傳 `{services}`。

2026-11-19 起每個帳號都能控制這台電腦（`docs/host-control.md`），`host` 規則不再等待 `builtin:hostctl`：和 `guest` 規則一樣，存下並開啟就生效。原本的 `hostControlEnabled` 欄位、`host_control_required` 錯誤，以及帳號設定裡「等待開啟『控制這台電腦』」的狀態都已移除。

Linux 開發網站可先 `set_local_service({target: "guest", port: 8765, enabled: true})`，
再 `new_page({url: "http://localhost:8765"})`；主機網站改用 `host.cm.localhost`。
不需要人手逐次開啟 port，但仍維持下述同帳號所有本機連線重連與跨帳號隔離。
管理工具本身不開啟瀏覽器；原有 32 個官方工具保留，合計 35 個。
這組新增工具的 JS／官方 SDK 契約測試與真正 guest／瀏覽器驗收分開記錄，不能沿用下方既有 32 工具的實測結果宣稱新管理工具已驗收。

Linux 通道沿用該帳號驗證過 host key 的 SSH，新增 `tcp_generation()`／`open_tcp_for_generation()`：以同一個 `Arc<Machine>` 比對世代並取得其 SSH client，整段受該 VM 的取消狀態約束。新方法再呼叫 `open_ipv4_loopback()`，把 SSH `direct-tcpip` 目的地固定為 `127.0.0.1`，避免 guest 的 `/etc/hosts` 改變 `localhost`；原本的 `open_tcp()`／PortForward 不變。不啟 VM、不建立對外 listener，也不新增或接管既有 PortForward 設定；主機通道則只有 daemon 的固定 IPv4 loopback TCP。

瀏覽器連線固定當時的 VM 世代。開啟瀏覽器時 Linux 尚未 ready，或之後重新啟動 Linux，舊瀏覽器連線都不追隨新 VM；需要重新開啟帳號瀏覽器。主機服務不依賴 guest SSH。

備份／帳號匯入不攜帶本機授權；還原覆蓋既有帳號時，在同一資料庫交易精準清除其規則，rollback 保留原記錄。刪除、還原與重設另外撤銷受影響帳號的執行中授權，其他帳號不變。

## 政策版本、撤權與取消

使用者已選擇：**規則變更時，同一帳號的所有本機連線一起重連；外網與其他帳號不受影響。** 這包含新增、啟用、停用及刪除，不採可能漏掉來源撤權的單一目的 port 取消方式。

後端在同一狀態鎖內增加正整數 `policy_revision`、取消舊 grants，為仍授權的目的地建立新 grants。`local_connect` 必須帶 socket 建立時捕捉的 revision；daemon 在同一鎖內比對 revision 與取得 lease，舊 socket 不會自動換成新版本。

來源 A 已通過檢查、到目的 B 的連線尚未完成，此時撤 A，即使 B 仍授權，舊 pending 與舊 revision 重試也會在真正 TCP 開啟前取消／拒絕；B 由新 revision 重新連線。刪除／還原相同 UUID 同樣增加 revision，不能重用舊 capability。

核心更新 browser 政策後，平行等待 NetworkService 與所有既有 renderer 確認，包含初始化中及 worker 的程序；新 renderer 讀取最新快照。核心 ACK 上限 4 秒、寫入 5 秒，Rust 單次套用 8 秒、外層 10 秒。錯版本、EOF、逾時或取消會拒絕該通道並停止自己的核心；API 等待舊串流關閉與核心確認才回成功。

已交付的 DOM、Blob 與 JS 值不會被追溯清除。新的導覽、快取／Service Worker 回覆及尚未讀完的本機 body 則必須受目前授權限制，一般外網仍經原帳號代理。

延後操作保留最初 revision，重新啟用不會讓舊回覆復活。共用 ScopedOperation 在其 owner sequence 取消，政策 ACK 等待這些取消完成；快取與 body 的 clone／tee 共用或累加原來的授權，保留使用者自己的 AbortSignal。已 resolve、尚未讀完的 Response 也會取消；本機 body 不走直接取出 raw Blob／FormData 的捷徑。

CacheStorage 的每筆讀取保留 browser 依真正磁碟 entry key 產生的內部欄位，Put 清除 renderer 輸入，欄位不寫入持久格式。空 `url_list` 的 synthetic Response 也不能讓仍授權的 A 網站透過 `matchAll()` 讀到已撤權 B port 的 entry；新的私有 CDP cache 查詢同樣檢查 scope、key、URL 鏈與回覆 revision。

SW fallback 的 `ResourceRequest.cm_local_revision` 只會增加拒絕條件，不會授予能力。local 非空值必須是 1–i32::MAX，並等於 URLLoader 自己捕捉的目前 revision；來源／目的檢查仍獨立執行，普通無值與外網沿用原路徑。

## Chromium 的兩層檢查

一般 `cm-netstack` 對 loopback、UDP／IPv6 的拒絕維持原狀，本機路由不會把一般 IP `connect` 放寬；私有位址與解析到私有位址的名稱只在帳號開啟「區網」時放行（`docs/netstack.md`〈區網存取〉）。

1. **可信任上下文**：只由 CM、真正網址列、私有 CDP，以及明確的 browser 返回／前進／重新整理設定導覽 intent。initiator 為空、外部 OS scheme 或 renderer 發起不算明確授權；資源另外檢查來源、頂層 origin、各個 port 與完整重導鏈，外站不能送進已授權的本機服務。
2. **帳號 broker**：私有 endpoint 固定帳號，`local_check`／`local_connect` 嚴格限制欄位，不接受自填帳號、IP、hostname 或路徑；只選固定 host loopback 或該 VM 的 SSH，不退回 DNS／SOCKS／LAN／其他 VM。

已寫入的來源檢查位置包括：

- navigation throttle、同文件 commit、BFCache／prerender commit 與 trusted IPC metadata。
- NetworkDelegate 在 HTTP cache 前的檢查、HTTP／WS，以及更新時的存活 URLRequest／WebSocket 取消。
- Blink `CanRequest` 在 memory-cache lookup 前的檢查、CacheStorage 與已持有 Cache 物件的讀寫。
- Service Worker 的建立／存取、fetch event 開始與一般、串流、fallback、延後 synthetic 回覆。

managed local authority 保留原有完整 TCP／TLS 路徑與同 authority HTTP/2，停用會丟失原始目的地的 HttpStreamPool 快路與跨 authority IP pooling。local Alt-Svc 不採用；外站 Alt-Svc 先經 GURL 正規化再拒絕指向 local authority 的替代網址。外網路徑不變。

核心必須同時提供經驗證的 manifest `local_services_gate: 1` 與 ready `local_services: 1`，daemon 才接上本機 broker；舊版／未驗證核心即使資料庫有規則也沒有通道。

## 已取得的結果

這些結果分層記錄，不相加宣稱完整實機驗收。

| 驗證 | 已確認的範圍 |
|---|---|
| Store 5 項 | 預設關閉、帳號／target、資料庫限制、reopen／cascade、restore commit／rollback |
| 本機服務後端 17 項 | 真 loopback HTTP 經 broker、WS handshake／frame、取消與 ACK、來源撤權 race、還原世代、其他帳號／外網持續往返 |
| browser Rust subset | 122 passed、7 個需真核心的 ignored 測試未執行 |
| VM 世代 1 項 | fake hypervisor＋真正 SSH TCP；舊世代沒有接觸新 listener、沒有自啟。不是實體 VM 驗收 |
| Python／共用原生政策 | 前一 checkpoint 37 passed、2 skipped；完整凍結後 5 項通過，含該 checkpoint 的 85 個 pinned anchors、真正 C++ Policy 回歸與 20 段測試 JS 編譯，未執行 Chromium hooks |
| production daemon clippy | `--no-default-features --lib -- -D warnings` 通過；既有 vendor 警告另列 |
| Mac production Chromium | 86 PATHS＋31 additions；正式 Mojo 產生、完整 chrome 與四個測試目標編譯通過，122 項原生案例通過，含原有 19 項必要案例及 3 項 Happy Eyeballs V2 路徑案例。這不是瀏覽器／VM 功能驗收 |
| Windows production Chromium | 新 7eee 核心的 GN、production 編譯與四組原生案例均通過：31＋45＋41＋3＝120；0 failure／error／skip／disabled，25 項必要案例全部具名執行。私有核心 790 檔已封裝並核對完整性及 AppContainer 讀取權限，尚未通過瀏覽器／VM／WFP／ETW 實機驗收 |
| Mac 新核心的官方 MCP | 真實 initialize、32 項工具清單、new_page、CDP attach 與實際工具操作成功；完整 Host／guest 案例亦已通過，範圍限私有測試環境 |
| Windows 原生 Rust | 私有測試機實際執行本機服務後端 17 項，全部通過；未使用新 Chromium，也不代表已安裝產品或 WFP／ETW 驗收 |
| 真實瀏覽器與兩個 VZ VM | 最終 Host 24.537 秒、guest 105.677 秒通過；兩個新 VM 的不同 boot ID／nonce、三個 namespace 同 port、SW／快取／撤權、Vite HMR 與公開停啟流程均有直接收據。兩個瀏覽器、兩台 VM 與私有 daemon 正常收尾，未使用強制停止 |

證據在 `target/agent-local-services-20261102/`。完整 raw source freeze 為 `core-source-freeze-20261102T173742Z-complete-4518c8a4/inventory.json`，SHA-256 `4c2e6ae82a774a9b83382441a8b48d766fd3af5bcbabd576a67786ce10cd3e6c`；`final-local-inputs-20261102T173524Z-1ec4c36f/inputs` 可在 checkout 套用後繼續重驗所有 anchors。

新增 ignored 原生 fixture 使用兩個全新 profile、真正私有 CDP／官方 MCP、自己的 loopback HTTP／WS 與受控 public origin；不啟 actor／VM、不讀現有帳號、不連真外站、不呼叫 provider、不使用 OS 輸入。測試 handle、HTTP／RFC6455 支援測試與 Node 22.23.4 的 20 段 JavaScript 編譯已通過，Rust all-features lib＋tests clippy 通過；案例包含 synthetic cache A／B key、私有 CDP cache、新舊 SW synthetic／stream 回覆、真正 HTTP cache 與 CacheStorage 暫停 body／clone／tee。早期完整案例在第一個本機導覽逾時；此失敗與下列歷史紀錄保留，最終通過證據見「最新完整實機驗收」。

Mac 原生案例逐項證據為 `target/verification-20261102/macos-required-native-local-cases.json`；失敗的第二輪實機案例與清理收據保存在 `target/mcp-native-fixtures/real-guest-local-5ed7011cc16345dc84521dd8806f0899.noindex/`。原始失敗紀錄保留，不能以測試程式修正覆蓋為通過。第四輪的 browser／network／storage 採樣與 broker 計數保存在 `target/mcp-native-fixtures/real-guest-local-9b00390042fe4afaa4f420e220a3cf84.noindex/`；鑰匙圈等待鏈的精確來源、採樣與相同簽章識別規則，記錄於 `target/agent-local-services-20261102/keychain-navigation-wait-2c42aa4a2db24a258241d582d4391560/analysis-verified.json`（SHA-256 `fca950a334e1e021e7f1eecff3a4a6816cf4ab1f6767dc44bb5b2b1ba1f34831`）。上述舊紀錄當時尚未確認 securityd 等待原因與實際提示；未變更加密方式或鑰匙圈權限。 後續以明確選用的 180 秒暖機重現同一等待，仍未建立本機 TCP；記錄在 `target/mcp-native-fixtures/real-guest-local-300f7943c51640da87d08636f28e7e9f.noindex/`，兩個自有核心與三條暫時規則均已正常清理。暖機預設關閉、僅供 Mac 測試，正式案例每個命令仍為 15 秒；等待暖機不代表功能已通過。

使用者首次允許 Chromium Safe Storage 後，舊核心的單瀏覽器導覽回覆 `net::ERR_NETWORK_ACCESS_DENIED`。來源查出 Happy Eyeballs V2 的 `TcpConnectJob::Connector` 仍使用只帶 IP 的 socket factory，遺失本機目的地與隔離上下文；現已改用保留目的地及 NetworkAnonymizationKey 的既有 factory，未放寬一般 IP 連線。新增 3 項真正 TcpConnectJob 測試通過，但仍須由瀏覽器的實際 HTTP 回覆驗證修正。

新 Mac 核心 manifest SHA-256 為 `2555d3325c7c860091f02380526c0046217820cb95bfbdb61da83b7eb6822f56`，878 個檔案與簽章均核對；122 項原生逐項證據在 `target/mcp-native-fixtures/mac-v2-core-b1e490a08666417a920082b19ecce7ad.noindex/native-v2-proof.json`。這版的單瀏覽器紀錄在 `target/mcp-native-fixtures/real-guest-local-cbdb82a162894f578da18ddce9c413cc.noindex/`：MCP 與 attach 成功，導覽仍等待 `SecItemCopyMatching`，未送出本機 TCP；核心正常關閉，暫時授權已撤除。系統當時顯示 `IOConsoleLocked=Yes`，需使用者解鎖後再執行單一測試視窗，不能把先前的 Allow 當成新版程序已取得授權。

Windows 私有核心與 117 項原生逐項證據在 `target/verification-20261102/windows-next-76a814799e1c44d391f57d1731b3dfb5/final-summary.json`；此核心尚未含上述 V2 修正，不能作為完成版交付。新的 3 檔最小差異保存在 `target/agent-local-services-20261102/windows-candidate-af855c91f4ee42998071459e45f58280/handoff.json`；經來源、歷史、工具與空間檢查後，已備份並套用至 Windows 私有來源，GN、production 編譯及 120 項原生測試通過；25 項必要案例全部具名執行，4 份原始 XML 已獨立重驗，收據在 `target/verification-20261102/windows-v2-next-975250ba4d4c40d186ac2385f5abce0e/test-xml-accepted.json`。產品、服務、VM 與帳號未變更。

Windows 最終私有核心為 `D:\cmcg-a439552780d64d54\package-local-services-v2-7eeef2b9-975250ba\browser`，790 檔、1,602,191,113 bytes，manifest SHA-256 `bf7850c801b4c069021ff3bb558f924cc444d16606bd06da819463b5e7c37dbb`。完整收據為 `target/verification-20261102/windows-v2-next-975250ba4d4c40d186ac2385f5abce0e/final-summary.json`，345 份證據已重驗；798 個新樹節點的 AppContainer 讀取權限、無額外寫入者與無 reparse 亦已核對。維持原 70 GiB／32＋5 GiB 限制，舊包與備份保留，沒有自有程序或鎖定檔殘留；尚未安裝、發佈或執行瀏覽器功能驗收。

新版私有 Mac App 已完成最外層簽章及 deep／strict 驗證，核心 878 檔與 MCP 385 檔檢查通過；收據在 `target/verification-20261102/mac-v2-signed-app-f867f3ab7f21432e925aa1245664fd59.noindex/receipt.json`。尚未安裝或發佈。該 App 的 MCP manifest 為 `fdf72c5afd1eaefb346fe6c61fe78752ed319a238a43ffc3d5770289c941e655`；先前真實握手使用的 3ce runtime 僅 Node 簽章不同，VM helper 的簽章檔案亦不同，不能把舊測試升格成這份 App 的通過。下一輪 fixture 已改為複製私有 App 內完全相同的 Node、VM helper 與 launcher，再記錄雜湊；實際複製與啟動仍待桌面解鎖。 兩份 Node 與兩份 VM helper 另外在獨立副本移除簽章後，完整 payload 雜湊與大小一致；來源與指標未變，也未執行任何副本，證據在 `target/agent-local-services-20261102/asset-payload-compare-dd8630adb22749e1817d68b08c9210ef/receipt.json`。這仍不取代正式簽章資產的實機驗收。

驗收控制器現在要求指定案例確實執行一項、功能與清理收據一致，逾時後即使 exit 0 也不算通過；所有四種開測入口均在建立 stage 前檢查桌面鎖定。20 項判定回歸通過，最新 controller／資產指紋證據在 `target/verification-20261102/mac-production-asset-controller-29e4fae36a61415c9af32b5c6ec0a768/receipt.json`。Host 測試另外補上第二個瀏覽器建立失敗、panic 與 Node EOF 錯誤的撤權及關閉處理；編譯、Clippy 與 13 項相關回歸通過，收據在 `target/verification-20261102/mac-host-cleanup-tests-40ac0cb30e954601ad96b22b307e6710/receipt.json`。這些是驗收工具檢查，均不計為瀏覽器功能實測通過。

仍須另外驗證：Mac 已安裝產品使用既有帳號的完整操作、Windows 完整瀏覽器／guest／HMR 及 owned ETW／WFP，還有 H2／Alt-Svc 的個別實機覆蓋。Mac 的公開停啟流程會先關閉舊瀏覽器，因此沒有實測讓舊 core 保持存活後直接改變 VM 世代；`open_tcp_for_generation` 的下層競態回歸不能代替該完整瀏覽器案例。

## 最新完整實機驗收

最終收據在 `target/mcp-native-fixtures/real-guest-local-877feafd77024551bba9bfc2f1b3a0d0.noindex/root-final-acceptance.json`，SHA-256 `63b5fd4ea7722cf439c7e34d450e8b05e6b9499ac67b8fb13510ac4d3a5c2185`。它綁定 Host／guest 的原始功能收據、exit 0 與實際執行的唯一 selector；App 測試前後未變，沒有強制停止或操作現有帳號。

- 使用核心 manifest `16effaa813f1d559376a620f2f5a780196872b4ed4959ccc19fc553c95a14935`、MCP manifest `fdf72c5afd1eaefb346fe6c61fe78752ed319a238a43ffc3d5770289c941e655`、helper `5590629650582004d0c8162a47b2bd33d3a83519c9d0a53a9fa7875d14c7866e`，與驗證過的私有 App 資產一致。
- Host 的 14 項功能旗標全部通過：三項 Network 明確拒絕、兩個 parent／child 綁定的真錯誤文件、跨帳號隔離、私有 CDP cache、SW／HTTP cache／CacheStorage／body clone／tee、撤權再授權與另一帳號持續連線。兩張自有頁面 PNG 的雜湊與 nonce 均已核對；兩個 core 正常關閉、三項暫時授權已撤除。
- 兩個真正 VZ guest 與主機服務在同一 port 回傳不同 nonce，Linux 固定 `127.0.0.1` 路由及真正 guest MCP 32 tools 通過；撤權後的舊 SW 回覆及 clone／tee body 持續被拒絕，另一帳號 HTTP／WS 正常。SW unregister 後不再控制頁面，冷啟 SW、真正 HTTP cache hit 與公開 VM 停啟後的新 boot ID／舊 session EOF 均通過。
- 離線 Node 22.23.4／Vite 8.3.1 HMR 實測通過：兩個 guest 使用相同 port，A 的 module 更新一次、頁面 sentinel 保持不變，B 的內容與 sentinel 以及主機服務均不變。先前 fixture 在 script URL 重複加上 base；現改由 Vite 加入一次，沒有以延長逾時或放寬斷言通過。
- guest 原始收據 SHA-256 為 `90a6a8ce9960cb6c08303e2f5fb2da43d7f09e9a8cb3af7ebe6704e5af95fe93`，兩個瀏覽器及兩台 VM 正常停止、私有 daemon joined，測試磁碟保留。使用 `Program::Shell`，未宣稱 Claude provision 完成，也未呼叫模型服務。舊瀏覽器跨 VM 世代競態及已安裝產品的既有帳號完整操作仍在上述待驗範圍。

## Mac 本機替換與啟動核對

依使用者既有授權，確認兩個帳號均停止且沒有工作階段後，正常退出原 App 與 daemon，備份離線資料庫及十份歷史 migration 備份，再以 exclusive rename 替換 `/Applications/Claude Manager.app`。舊 App 與全部資料備份保留在 `/Applications/.cm-mac-update-257ae4d0d8774d56a6fbd0812fd829f8.noindex/backup/`；未刪除 VM 或帳號資料，未發佈或更新 Windows。

- 新 App 的 1,298 個 regular files、5 個 symlink 與私有 production proof 逐項相同，deep／strict 簽章通過。獨立核對收據為 `target/agent-local-services-20261103/installed-mac-independent-3b5c386569274e38a22b0fca17b81cfe/receipt.json`，SHA-256 `78df2c008cddf3a989a5970a43e05c2b5a7294820ebe70aa7482696a0ddc8a60`。
- 以精確安裝路徑啟動後，App／daemon 的 PID 與實際執行檔指紋符合交付資源。資料庫正常由 12 升至 13，`quick_check` 通過，新增的 `pre-v13` 與離線備份具有相同帳號及分享設定；兩個帳號識別、分享設定與三個既有 instance 目錄均保留。
- 安裝驗證收據為上述 staging 的 `installed-verification.json`，SHA-256 `5835e012f3c8df465374bd3e37e2cf88951710f8963bd0a44fde8bd90b551aca`。這項驗證涵蓋交付資源、程序啟動與資料保留；未以使用者既有帳號新增工作或開啟瀏覽器，不能取代上節的隔離 fixture 功能驗收。

## 保留的失敗歷史與修正

- 單瀏覽器 `real-guest-local-39fffe4931b64181af41820d5b1f0ed8.noindex` 已通過：MCP initialize／32 tools／new_page，主機實際 HTTP nonce、3 次 local_host／local_connect 成功、正常關閉與撤權；使用真正私包內的 fdf MCP 與 559 VM helper。這只證明暖機與基本路由。
- 完整平行案例 `real-guest-local-0526cb09ab334cdba3d861e93a929acc.noindex` 未通過。Host B 未授權導覽回傳 ERR_ABORTED，零本機 TCP；後續 66559d56 診斷取得同 loader 的 Network.loadingFailed=ERR_NETWORK_ACCESS_DENIED，再收到 Page.navigate=ERR_ABORTED，符合錯誤文件被二次 Stop 的來源路徑。保留嚴格斷言，不接受任意 abort 作為權限通過。
- Guest 已使用兩個不同 boot ID／nonce 的 VZ VM，完成 localhost、IPv4、host、基本 fetch 與 WS；A guest 撤權時 renderer 76134（parent 75902）在 Worker thread 經 CmLocalBodyAccess::Abort→ToScriptStateForMainWorld→MainWorld 觸發 DCHECK。兩 VM 均正常停止、daemon joined，但 A browser.close 回 internal，因此完整 cleanup 仍列失敗。
- 修正僅讓 Worker／Worklet 使用自己的 ScriptState，以及讓精確 NETWORK_ACCESS_DENIED 且 browser 計算的 origin 為 opaque 的錯誤文件保留既有錯誤碼；不改 port grants、renderer local authority 或取消 ACK。舊 Mac 122／Windows 120 原生測試屬修正前核心，須重新建置及實測，不能沿用為這兩項修正的通過證據。
- Mac 修正後核心的 manifest SHA-256 為 `c8a138824aeb04b0fc35dedfdc26363bb671ff0a7fa0e754eb72bde8e9db2793`；四組 29＋46＋44＋3 項原生測試全部實際執行通過，私有 App 保留相同 fdf MCP 與 559 VM helper。完整來源、XML、逐檔與簽章收據在 `target/agent-local-services-20261103/mac-worker-nav-build-74bf333016904a3ab8252a35ea1bbaba/final-summary.json`，SHA-256 `329dff4f512ebe748f48a905163d4f4942ec576275667034d0ab280805703771`。
- 新核心單瀏覽器暖機在 `real-guest-local-8c2a19b688a243d1bd5ca77d829deee1.noindex` 已完成 MCP initialize、32 tools 與 attach，但首個本機導覽再次等待 `SecItemCopyMatching`，180 秒逾時；核心已正常關閉、暫時授權已撤除，不能算網站通過。下一次暖機成功後，完整測試會沿用同一 App 路徑與檔案，只新增隔離的設定、輸出與 VM 資料目錄。
- 外站發起的 fetch、image、iframe、form、WebSocket 驗收改為逐一匹配自身 URL／request ID 與明確政策錯誤，WebSocket 另須關閉事件；逾時、截斷及沒有新 TCP 都不能單獨算拒絕。10 項事件比對測試與原有 4 項 driver 測試、編譯及 Clippy 已通過，來源與結果在 `target/verification-20261103/mac-explicit-denials-tests-ee02563e38064a9e9d6a2a26436deab2/receipt.json`；外層判定 25 項通過，但真實瀏覽器尚待重跑。
- Windows 已將相同兩檔修正套用至私有來源 `4c653cb31492750131823e4f872506cb8854606eb717ec843cbbde2c800bc062`，完整編譯與 31＋45＋41＋3 共 120 項原生測試通過。四份 XML 已獨立核對實際執行狀態、完整案例名稱與零失敗，收據在 `target/verification-20261103/windows-runtime-next-833394a2e94544a3a0ddd457d21aa9e7/root-independent-xml-review.json`；這版尚未打包、安裝或進行 Windows 瀏覽器實測。
- 使用者再次確認鑰匙圈後，c8a1 的 `real-guest-local-874eaf763221425eb39ffae4b5d87c01.noindex` 單瀏覽器暖機於 25.154 秒通過，實際主機 HTTP、MCP、正常關閉與撤權均成立。後續 `ca3657c1640346308ef8c0cf2e98c604` 沿用同一 App，1296 個 regular files、5 個 symlinks 與簽章經實測後核對未變。
- 該次 Guest 已通過原先的 worker 撤權崩潰點，但在重新啟用後釋放舊 SW 回覆時出現另一個 renderer 崩潰。四個 CM 錯誤回覆入口重新建立 `FetchAPIResponse` 時漏設非 nullable 的 `status_text`，並非 nullable `cm_cache_request_url` 問題；最小修正僅補空字串，已納入最終 `16effaa8…` 核心。當時兩台 VM、瀏覽器與 daemon 均正常清理，HMR／世代切換尚未執行；這份失敗紀錄保留，不作為後續通過證據。
- Host 的 fetch／image 實際由 Blink 在送出網路前阻擋，CDP 回傳空 `errorText`、`blockedReason=other`、`canceled=false`。驗收只對匹配自有 URL／request ID／resource type 的這兩種請求接受該明確阻擋格式，其他錯誤與逾時不放寬。早期 iframe／form 缺少 Network 事件時仍列失敗；最終改用真實 child frame 的 `chrome-error://chromewebdata/`、精確 `unreachableUrl`、parent／session／loader 與導覽原因作獨立證據，沒有虛構 Network request ID。

## 主機安裝與測試能力的界線

既有 `host` MCP 已實作 `run`、背景工作、App 啟停、截圖、介面結構與滑鼠鍵盤；VM 的 `cm-mcp connect builtin:hostctl` 經 SSH／daemon，以主機登入使用者身分執行。它提供使用者權限下建置、安裝軟體與操作 App 的必要能力，不會自行取得管理員權限。

主機控制每個帳號都有（2026-11-19 起），授權範圍不只共用資料夾。Windows UAC／較高權限視窗，以及 Mac 螢幕錄製、輔助使用與安全輸入仍受系統限制；目前歷史收據不足以宣告兩平台「Claude 安裝任意軟體 → 啟動 → UI 操作 → 結果斷言」完整通過，本機網站功能也不擴大此權限。
