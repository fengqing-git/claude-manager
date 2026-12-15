# 代理協定與 Xray-core

狀態：設計定案，實作中（2026-11-16，分支 `feat/proxy-protocols`，預計 0.1.31）。

帳號的出口代理除了 SOCKS5，還支援 HTTP(S)、Shadowsocks、VMess、VLESS、Trojan、Hysteria 2 與 WireGuard。SOCKS5 照舊由閘道直接連；其他協定交給 App 內附、未經修改的 [Xray-core](https://github.com/XTLS/Xray-core)，在這台電腦上由 daemon 啟動，閘道再經它出去。

## 協定

| 協定 | 走法 | 備註 |
|---|---|---|
| SOCKS5 | 閘道直連（原生） | `socks5://`、`socks://`、`socks5h://`、`host:port[:user:pass]` |
| HTTP、HTTPS | Xray-core | CONNECT 代理 |
| Shadowsocks | Xray-core | AEAD（`aes-128-gcm`、`aes-256-gcm`、`chacha20-ietf-poly1305` 等）與 2022（`2022-blake3-*`） |
| VMess、VLESS、Trojan | Xray-core | 傳輸層 RAW（TCP）、XHTTP、WebSocket、HTTPUpgrade、gRPC、mKCP；安全層 TLS（uTLS 指紋）或 REALITY；VLESS 的 Vision 流控 |
| Hysteria 2 | Xray-core | QUIC（UDP）；salamander 混淆、跳埠 |
| WireGuard | Xray-core | 第三層隧道；名稱在隧道裡解析（見〈保證〉） |

Xray-core 沒有的協定不支援：TUIC、AnyTLS、Snell、ShadowTLS、Hysteria（第 1 版）、SSH、NaiveProxy、Tor。

## 連結怎麼讀

使用者貼上分享連結或一段 Xray outbound JSON，`cm-proxy-link` 解析成：

- **看得到的部分**：協定、節點的 host:port、名稱，以及一段不含機密的簡述 `detail`（例如「REALITY · Vision」「XHTTP · TLS」「QUIC · salamander」）。UUID、密碼、金鑰、short id、帶 token 的路徑一律不進簡述。
- **機密的部分**（`CoreSpec`）：Xray 設定片段 `{"outbounds":[…]}`，入口的 outbound 標成 `proxy`；片段內的串接只能用 `proxySettings` 或 `sockopt.dialerProxy` 指向片段裡的其他 outbound。不能有 freedom、blackhole、dns、loopback 等 outbound，不能綁介面或位址。壓縮後最多 1536 bytes。

讀得懂的連結：`vless://`、`vmess://`（v2rayN 的 base64 JSON 與標準格式）、`trojan://`、`ss://`（SIP002 與舊式 base64）、`hysteria2://`／`hy2://`、`http(s)://`、`socks5://` 等、`wireguard://`，參數依 [XTLS 的分享連結標準](https://github.com/XTLS/Xray-core/discussions/716)。每個參數怎麼對到 Xray 的欄位寫在 `crates/cm-proxy-link`；Xray-core 做不到的參數（例如已移除的 `allowInsecure`）直接拒絕並說明，不默默忽略。

貼上 JSON 時，伺服器照 Xray 的讀法取：直接寫在 `settings` 裡的 `address` 優先，其次是協定自己的清單（VLESS、VMess 是 `vnext`，Trojan、Shadowsocks、HTTP、SOCKS 是 `servers`）；別的協定的清單不算。介面顯示的就是實際連線的伺服器。

XHTTP 的 `downloadSettings` 只能是另一條 XHTTP 連線，`network`（或 `method`）與 `address` 都要寫：Xray-core 一律用 XHTTP 開這條下載連線，寫成別的傳輸、沒寫（等於 RAW）或沒有位址，它在第一次連線時就會結束，所以先拒絕。`security` 只能不寫、留空、`none`、`tls` 或 `reality`。

設定名照 Xray 的讀法比對：它解碼 JSON 時不分大小寫，U+017F 與 U+212A 也算 `s` 與 `k`，底線與連字號則算不同的名稱。`crates/cm-proxy-link/src/names.rs` 先把每一層認得的名稱改成 Xray 的寫法（標頭對照表除外），之後的檢查、簡述與儲存都用改好的這一份；同一個物件裡同一個設定寫了兩次就拒絕。程式要找新的設定時，名稱要加進那份清單；測試會掃過原始碼，確認用到的設定名都在清單裡。

## Xray-core 在哪裡跑、為什麼

```
Linux／帳號瀏覽器／SSH 路線／檢查 ─ 帳號閘道（cm-netstack）─ SOCKS5 ─ 127.0.0.1:<隨機埠> Xray-core ─ 節點
```

- **在主機，不在 Linux 裡**：VM 唯一的出口仍是帳號閘道；Linux 看不到節點的位址與機密。帳號瀏覽器、SSH 路線、代理檢查與出口 IP 查詢用同一個閘道，一份實作。
- **每個代理一個 Xray-core**：以（代理 id、設定的雜湊）為單位，所有用到它的帳號、瀏覽器、SSH 路線與檢查共用，用到才啟動、最後一個使用者放開約 30 秒後停止。代理改了設定就是另一個 Xray-core；舊的等用它的人換過去才停。試連草稿（`proxy.testDraft`）用自己的短命 Xray-core。
- **啟動方式**：程式在 daemon 旁邊（`xray`／`xray.exe`；開發版可用 `CM_PROXY_CORE` 指定）。macOS 用 `spawn_child`、Windows 用 job object，登記在 `ChildRegistry`，daemon 結束時一併結束；環境變數清空；設定只經 stdin 給（`xray run -c stdin:`，讀到 EOF 才開始，所以寫完要關掉 stdin），不出現在命令列或檔案。
- **設定只有一條路**：一個只聽 127.0.0.1 的 SOCKS 入站（`auth: password`，每次啟動隨機的 24 bytes 帳密，`udp: false`）加使用者的節點；沒有路由規則，所有連線都走它。沒有 freedom 或 direct outbound，沒有 `api`、`stats`、`policy`、`dns`，不需要 geoip／geosite 檔，log 全關（`access`、`error` 為 `none`，`loglevel` 為 `none`）。
- **就緒**：寫完設定後約 20–40 ms 入站開始接受連線；5 秒內沒有完成 SOCKS5 握手就回 `proxy_core_failed`（找不到程式也是）。設定錯誤時程式以 23 結束、埠被占用時以 255 結束，各留一行原因。Xray-core 異常結束時，只要還有人用就以 1、2、5、10、30 秒的間隔重啟。
- **健康**：Xray-core 的 SOCKS 入站在連到節點之前就回 CONNECT 成功（REP 0x00），節點或目的地連不上時才把連線關掉。所以閘道對這類代理把「回了成功卻在任何回應前就關閉」當成失敗，探測目標（第一個 DNS resolver:53）這樣失敗就算代理故障，健康度才會變成 Down、背景探測才會啟動；出口檢查把它歸為 `proxy_unreachable`。

## 保證

- **閘道仍是唯一出口**：Xray-core 只接受閘道的連線，只經使用者的節點出去。
- **名稱不在主機上解析**：Linux 與帳號瀏覽器的名稱照舊交給節點（SOCKS5 ATYP 3 進 Xray-core，它原樣送給節點）。主機只解析節點自己的主機名稱。WireGuard 必須自己把名稱變成 IP：Xray-core 用 outbound 的 `remoteDNS`（預設 1.1.1.1 等）經隧道查詢，不經主機的解析器。
- **Xray-core 不在就沒有網路**：沒有任何旁路；Xray-core 停了或重啟中，閘道的新連線一律失敗，健康度顯示 Down。
- **公司管理的隱藏代理不外洩**：位址與機密不進介面、日誌、資料庫、備份與報告；Xray-core 的輸出可能含伺服器、UUID、SNI、金鑰，只分類與計數，從不原樣寫進日誌。即使 log 全關，它啟動時仍會在 stdout 印版本與已棄用功能的警告。

## 已知限制

- **Xray-core 開的 socket**：除了 127.0.0.1 的 SOCKS 入站，Hysteria 2、WireGuard 與 mKCP 各有一個聽在所有介面隨機埠的 UDP socket（QUIC 與 WireGuard 本身的做法，只接受節點的封包）。
- **HTTPS 代理**：本機測試中，伺服器協商成 HTTP/2 時 Xray-core 的 HTTP outbound 連不上 Xray 自己的 HTTP 入站，協商成 HTTP/1.1 時正常。
- **mKCP**：Xray-core 26 把 mKCP 的偽裝標頭與 seed 移到 `finalmask`，舊伺服器可能需要 `mkcp-legacy` 遮罩；只驗證過新版對新版。
- 2026-11-16 在 macOS 以本機迴路驗證過 VLESS（REALITY＋Vision、TLS＋WebSocket、XHTTP＋REALITY、XHTTP＋TLS、gRPC、HTTPUpgrade、mKCP）、VMess（RAW、WebSocket＋TLS）、Trojan、Shadowsocks 2022 與 AEAD、Hysteria 2（有無 salamander）、WireGuard（隧道內 DNS）、SOCKS5 與 HTTPS 上游，並以使用者的真實 VLESS REALITY＋Vision 節點取得預期的出口 IP；Windows 上的執行要另外驗收。

## 機密與資料

- 資料表 `proxies` 多了 `protocol`（預設 `socks5`）與 `detail`（migration 0031）。隱藏代理維持 `protocol='socks5'`、`detail` 為空：協定本身也是資訊。
- `CoreSpec` 存在系統鑰匙圈／認證管理員的 `proxy-core:<uuid>`；SOCKS5 帳密照舊在 `proxy:<uuid>`。隱藏代理的密封資料多一種帶版本的格式，舊格式照樣讀得到，總長不超過 2048 bytes。

## 相容性

- 帳號搬移檔：只有代理不是 SOCKS5 時才用 schema 4（舊 App 會乾淨地拒絕）；SOCKS5 照舊是 2／3。
- 備份：有非 SOCKS5 代理時才寫 version 2；讀取仍接受 version 1。
- 公司的代理：0.1.31 由交付的 `WireAccount.proxyLink` 送來；0.1.32 起改由郵箱清單送（`POST /v1/monitoring/events` 回應的 `proxies`，`proxy` 或 `proxyLink`，見 [monitoring.md](monitoring.md)「公司管理的代理」），App 不再讀交付的那一份。連結一律由 App 端的 `cm-proxy-link` 解析，規則同使用者貼上的連結。
- `PROTOCOL_VERSION` 維持 4，變更都是新增欄位。

## 建置與授權

- **版本**：Xray-core 26.11.9（commit `676eaf6`），Go 1.27.3，`CGO_ENABLED=0`，上游發布用的參數（`-trimpath -buildvcs=false -gcflags=all=-l=4`，`-ldflags "-X github.com/xtls/xray-core/core.build=676eaf6 -s -w -buildid="`），全部釘在 `scripts/xray/xray-lock.json`。建出的 darwin/arm64 與 windows/amd64 程式和 XTLS 在 GitHub 發布的逐位元組相同。
- **建置**：`scripts/xray/build.py build` 下載釘住雜湊的原始碼，取得它編譯的 Go 模組（以 go.sum 驗證），再從原始碼包離線建置兩個平台，兩者都必須和鎖檔的 sha256 一模一樣；同時產生授權資料夾與原始碼包。`just xray` 把程式放到 `target/<profile>/xray`（daemon 旁邊）；`just bundle` 會自動做。Windows 由 `scripts/windows/package.py` 放到 `cm-daemon.exe` 旁邊。
- **升級**：改鎖檔的版本、commit、原始碼雜湊、Go 版本與 `ldflags` 裡的短 commit，確認 `upstream_build` 仍是上游 `.github/workflows/release.yml` 的建置參數，執行 `build.py build --update-lock`，和 XTLS 發布的程式比對雜湊，檢查 `cm-proxy-link` 的欄位對照與設定名的讀法是否仍成立（`CM_PROXY_CORE=<新版程式> cargo test -p cm-proxy-link --test xray_check`），再建一次確認重現。
- **授權**：Mozilla Public License 2.0。Xray-core 是獨立程式，App 只經命令列、stdin 與 socket 和它溝通，不連結、不修改。
- **App 裡的授權檔**：macOS 在 `Contents/Resources/xray-core/licenses/`，Windows 在安裝資料夾的 `xray-core\licenses\`，內容是 MPL 2.0 全文（`LICENSE`）、編進去的 Go 模組授權（`THIRD-PARTY-NOTICES.txt`，其中 `github.com/juju/ratelimit` 是附靜態連結例外的 LGPLv3）與原始碼提供說明（`SOURCE.txt`）。Windows 安裝程式的授權頁在 QEMU 之後列出 Xray-core 的原始碼提供說明與 MPL 全文。
- **原始碼提供**：指向 Xray-core 官方的這個版本（`https://github.com/XTLS/Xray-core/releases/tag/v26.11.9`），並寫明 commit 與原始碼封存的網址和 sha256；`build.py` 自己做的原始碼包只用來確認離線重建結果相同，不對外發布。`release.sh --push` 會先下載上游的原始碼封存比對 sha256，上游不再提供同一份時就停止。
- **發布檢查**：`release.sh` 確認 App 裡的 Xray-core 就是鎖檔那一份（macOS 的程式重新簽過，比對時先把簽章正規化）、授權檔齊全。
