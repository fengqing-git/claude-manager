# 網路閘道（cm-netstack）

每個帳號有一個 `NetStack`。VM 的網卡把 Ethernet frame 交給它，它就是 guest 唯一的對外出口，而且只會連到該帳號指定的代理：單獨的 SOCKS5 代理直接連，其他協定與經前置節點的 SOCKS5 經這台電腦上該代理的 Xray-core（見 [proxies.md](proxies.md)）。唯一的例外是使用者逐帳號開啟的〈區網存取〉：開啟後，Linux 送往私有位址的連線改由這台電腦直接發出，其他一切照舊經過代理。

主機與區網存取 VM 服務使用另外的[服務連接埠規則](service-ports.md)，由主機經 SSH 管理通道轉接至 guest localhost。這不是路由或橋接，不改變以下 guest 對外連線限制。

## 保證

- **唯一出口**：對外只有 SOCKS5 client 連到設定的代理。代理不是 SOCKS5，或是 SOCKS5 要先經過前置節點時，它連的是 127.0.0.1 上該代理的 Xray-core（每次啟動隨機帳密），Xray-core 只經使用者的節點出去、沒有旁路，停了就沒有出口。唯一在 Mac 上解析的名稱是代理（或節點）本身的主機名稱。帳號開啟區網存取時，另有 `LanConnector` 從這台電腦連到 guest 指定的私有位址（見〈區網存取〉）；關閉時（預設）這條路完全不用。
- **沒有代理就沒有出口**：沒有設定代理（`NetConfig::without_proxy()`、`clear_proxy()`）時閘道根本沒有 SOCKS5 client，新連線立刻失敗、DNS 回 SERVFAIL，什麼都不連。沒有「佔位」代理。區網存取不靠代理，開啟時不受代理有無與健康度影響，但也只到私有位址。
- **DNS 不在 Mac 上解析**：guest 的查詢由閘道接手，經代理用 TCP 問上游 resolver。經 Xray-core 時名稱原樣交給節點；WireGuard 的名稱由 Xray-core 經隧道裡的 DNS 解析。
- **先連上再回應**：代理的 CONNECT 成功之前，guest 收不到 SYN-ACK；失敗時立刻收到 RST 或 ICMP，不會空等。
- **一律封鎖**：IPv6、區網與保留位址、DNS 以外的 UDP、TCP／UDP／ICMP 以外的協定。區網存取開啟時，私有位址的 TCP、UDP 與 ping 例外；loopback、link-local、保留位址與 IPv6 照樣封鎖。
- **代理故障只影響新連線**：既有連線照常運作，閘道也不會因為代理而停掉任何東西。
- **資源有上限**：所有佇列、緩衝區、表格都有固定上限，見〈上限〉。

## 資料路徑

```
guest virtio-net ⇄ VZ ⇄ AF_UNIX SOCK_DGRAM（一個 datagram 一個 frame）⇄ FrameLink pumps ⇄ LinkRunner
  LinkRunner = 分類器 → 自己處理 ARP／ICMP／UDP（DNS、NTP），或交給 smoltcp（只有 TCP）
  smoltcp TCP socket ⇄ SmolTcpStream ⇄ flow task ⇄ SOCKS5 TCP ⇄ 代理
Windows 的 Linux VM 網卡 ⇄ QEMU stream netdev（loopback TCP，u32 BE 長度＋frame）⇄ FrameLink::length_prefixed ⇄ LinkRunner
區網存取（開啟時）：smoltcp TCP socket ⇄ flow task ⇄ 這台電腦的 TCP；UDP 與 ping 由 LinkRunner 直接交給這台電腦的 socket
```

macOS 與 Windows 共用同一個 `LinkRunner`，區網存取的行為相同；只有 ping 的送法不同（見〈區網存取〉）。

- `NetStack`（每個帳號一個）：代理 client、健康度、DNS proxy 與快取、上限、統計、事件。
- `LinkRunner`（每張網卡一個）：各自的 smoltcp `Interface`、socket 與 flow 表。

## 元件

### Frame link

| 建構方式 | 用途 | 細節 |
|---|---|---|
| `FrameLink::unix_datagram(fd, mtu)` | VM 網卡（VZ） | SO_SNDBUF 1 MiB、SO_RCVBUF 4 MiB（Apple 要求 rcvbuf ≥ 2× sndbuf）。 |
| `FrameLink::length_prefixed(io, mtu)` | Windows 的 Linux VM 網卡（QEMU stream netdev） | 4 byte big-endian 長度，最大 `mtu + 14`。長度超出範圍代表對方已失去分框，直接結束 link。 |
| `FrameLink::memory_pair(mtu)` | 測試 | 需要 `test-util` feature。 |

- 每張網卡有一個讀取 task 和一個寫入 task，各接一個 1024 frame 的佇列。佇列滿時讀取 task 停下來，壓力自然傳回 guest。
- **macOS 的 ENOBUFS**：對方 buffer 滿時，datagram socket 會立刻回 ENOBUFS（非阻塞也一樣），kqueue 也不會通知可寫。寫入 task 保留這個 frame，以 50 µs 起、倍增到 2 ms 為止的間隔重送，成功就重設。tokio 計時器的精度是 1 ms，所以實際間隔是 1–2 ms。重送次數記在 `tx_enobufs_retries`。
- 收到超過 `mtu + 14` 的 datagram（包含被截斷的）一律丟棄並記在 `rx_truncated`。
- kqueue 不會通知 datagram socket 的對方已關閉，所以要到下一次送出時才會發現；VM 的生命週期由 cm-vm 管理，停機時會 detach。

### LinkRunner 與分類規則

每個 frame 先經過分類器，再決定交給誰。smoltcp 開了 `any_ip`，這時它會回應任何位址的 ARP（包括 guest 的重複位址偵測），所以 ARP、ICMP、UDP 都由我們自己處理，smoltcp 只處理 TCP 和 ARP reply。

| Frame | 處理 |
|---|---|
| EtherType 不是 IPv4／ARP（含 IPv6） | 丟棄並計數（`ipv6_dropped`／`other_dropped`） |
| 詢問本地位址（閘道或額外位址）的 ARP request | 用閘道 MAC 回答 |
| 其他 ARP request（重複位址偵測、gratuitous） | 不理會 |
| ARP reply | 交給 smoltcp（更新鄰居表） |
| IPv4 分段、標頭錯誤、來源不是本網段的 guest 位址 | 丟棄並計數 |
| 目的地是廣播或群播 | 安靜丟棄，不回 ICMP |
| 任何目的地的 UDP 53 | DNS proxy；回覆的來源是原本的目的地 IP:53（區網存取開啟時也一樣，不送到區網的 DNS） |
| 本地位址的 UDP 123 | SNTP |
| 區網存取開啟時，私有位址的其他 UDP | 這台電腦的 UDP socket（見〈區網存取〉） |
| 其他 UDP | ICMP 3/3（每張網卡每秒 100 個，最多累積 200 個） |
| 送到本地位址的 ICMP echo | 回 echo reply |
| 區網存取開啟時，送到私有位址的 ICMP echo | 這台電腦代發 ping，對方有回才回 echo reply |
| 其他 ICMP | 丟棄 |
| 送到本地位址 53 埠的 TCP | 閘道自己的 DNS over TCP |
| 送到本地位址其他埠的 TCP | 交給 smoltcp，回 RST |
| 區網存取開啟時，私有位址 53 埠的 TCP | 閘道自己的 DNS over TCP |
| 區網存取開啟時，私有位址其他埠的 TCP | SYN → 這台電腦直接連線（見〈區網存取〉）；其他 → 交給 smoltcp |
| 送到封鎖目的地的 TCP | SYN → ICMP 3/13；其他 → 丟棄 |
| 新 4-tuple 的 SYN（無 ACK） | 沒有代理 → 立刻 ICMP 3/0（`NoProxy`）；代理 Down／AuthFailed → 立刻 ICMP 3/0；超過連線上限 → RST；其他 → 建立 flow |
| 正在等代理的 flow 收到 RST | 取消這次連線（smoltcp 原本會讓 socket 回到 LISTEN） |
| 其他 TCP | 交給 smoltcp（找對應的 socket，找不到就回 RST） |
| 其他 IP 協定 | ICMP 3/2（同 3/3 的速率上限） |

runner 是事件驅動的：只有在收到 frame、flow task 讀寫、smoltcp 計時器到期、代理變更或 detach 時才會醒來，不會空轉。每次最多處理 64 個 frame 就讓出執行權。smoltcp 的時間取自 `tokio::time::Instant`，所以測試可以暫停時間。

### TCP 連線

1. **收到 SYN**：建立 socket（接收 64 KiB、傳送 128 KiB），暫停 SYN-ACK（`pause_synack`），關閉 Nagle，逾時 120 秒、keep-alive 60 秒，然後只用這一個 frame 讓 smoltcp 處理 SYN。如果 socket 沒有進入 SynReceived 就立刻移除，所以不會有殘留的 listener 搶走別的連線的 SYN。
2. **等代理**：暫停中的 socket 放在另一個 socket 集合，不參與輪詢。原因是 smoltcp 0.14 會把暫停中的 socket 當成「隨時要送東西」，放在一起輪詢會讓 runner 空轉到 CONNECT 結束。等待期間 guest 重送的 SYN 一律丟棄。
3. **CONNECT**：flow task 經代理連線（同時最多 256 個，其餘排隊）。成功就把 socket 移回輪詢集合、解除暫停，SYN-ACK 才送出；失敗依下表回應。
4. **轉送**：`copy_bidirectional_with_sizes` 雙向各 16 KiB。只有在前一塊資料送出去之後才會再讀，所以慢的一方只會卡住自己這條連線。
5. **結束**：兩邊都正常關閉就送 FIN；任一邊出錯就對 guest 送 RST，並用 SO_LINGER 0 關掉代理連線。
6. **回收**：task 結束且 socket 完全關閉後移除（每 100 ms 檢查一次）。TIME-WAIT 由 smoltcp 處理；同一組 port 在 TIME-WAIT 期間又收到新 SYN 時，舊的直接讓位。150 秒還關不掉的連線強制移除。

smoltcp 的逾時是從「最後收到的封包」起算，沒有 keep-alive 的閒置連線兩分鐘後就會被中斷，所以一定要開 keep-alive。guest 會回應探測，連線就一直有效；guest 消失（例如重開機）就不再回應，連線在約兩分鐘後關閉。

| 代理的結果 | guest 看到 | 健康度 |
|---|---|---|
| CONNECT 成功 | SYN-ACK | 成功 |
| REP 0x05（拒絕連線） | RST → ECONNREFUSED | 無影響 |
| REP 0x02（規則不允許） | ICMP 3/13 | 無影響 |
| REP 0x03（網路無法到達） | ICMP 3/0 | 無影響 |
| REP 0x01／0x04／0x06、CONNECT 回覆逾時（15 秒）、送出 CONNECT 後連線中斷 | ICMP 3/1 | 無影響（目的地慢不算代理故障） |
| 連不上代理或逾時（5 秒）、握手失敗或逾時（5 秒）、協定錯誤、REP 0x07／0x08／未定義 | ICMP 3/0 | 代理故障 |
| 帳密被拒、沒有可用的認證方式 | ICMP 3/0 | AuthFailed |

ICMP 一律從閘道 IP 送出，內容是 guest 原本 SYN 的 IP 標頭加 8 byte。

### SOCKS5 client

- 依 RFC 1928／1929；只提出設定的那一種認證方式（有帳密用 0x02，沒有用 0x00）。
- 完整讀完長度不固定的 BND.ADDR，再開始轉送資料。
- 代理主機名稱用 Mac 的解析器解析，結果快取 60 秒；這是唯一在 Mac 上做的名稱解析。經 Xray-core 的代理位址是 127.0.0.1，節點的主機名稱由 Xray-core 解析。
- **代理有多個位址時交錯嘗試**（做法同 RFC 8305）：一個位址 250 ms 還沒連上就同時試下一個，失敗就立刻試下一個；先連上的用，其餘放棄，全部失敗才回錯誤。完成過 SOCKS5 握手的位址會記住，下次先試它，等 1 秒沒連上才試別的，所以平常一條連線只有一條到代理；它握手失敗就不再優先，只是連得上不算數。
- 連到代理的 socket：TCP_NODELAY；keep-alive 閒置 60 秒、間隔 15 秒、4 次。
- `connect` 只接受 IPv4 目的地（guest 的資料路徑與 `look_up`）。`connect_domain` 用 ATYP 3 把名稱交給代理解析，給 Mac 端的出口 IP 查詢使用。
- 密碼存在 `Zeroizing<String>`，`Debug` 不會印出密碼；送出用的認證封包也會在用完後清除。

### DNS

- **攔截**：任何目的地的 UDP 53，以及本地位址的 TCP 53（guest 收到截斷回覆後會改用 TCP）。
- **在本地回答，不往外送**：
  - AAAA → NOERROR、沒有答案（guest 沒有 IPv6 路由），附上 guest 的問題與 OPT。
  - `local.`、`internal.`、`home.arpa.`、`lan.` 以及 RFC 1918、169.254/16、127/8 的反查區 → NXDOMAIN。
- **檢查**：用 hickory-proto 解析；問題數不是 1 → FORMERR；opcode 不是 QUERY → NOTIMP。
- **原樣轉送**：上游回覆只修改 ID、問題的大小寫（保留 guest 的 0x20 寫法）和 TTL，其他位元組不變，所以所有記錄類型和 EDNS 選項都能通過。
- **上游**：先問 8.8.8.8:53，再問 1.1.1.1:53（可用 `DnsConfig` 修改），經代理用 TCP 連到 IP，用我們自己的 ID pipeline 送出（RFC 7766）。
- **上游連線**：需要時才開，閒置 1.5 秒就關，一條最多問 64 個問題，問滿就開新的，舊的答完就關（原因見〈設計取捨〉）。連線在使用中斷掉時，等在上面的查詢一起改用同一條新連線，各重試一次；當初開這條連線的那個查詢不重試，直接問下一個 resolver。
- **逾時**：第一個 resolver 失敗，或 2.5 秒沒有回答，就同時問下一個；前一個不放棄，先到的答案算數。全部失敗，或 10 秒內都沒有答案，才回 SERVFAIL。
- **沒有回應的連線**：有問題在等，卻連續 5 秒什麼都沒回答，就當這條連線壞了，關掉重連。還沒答過任何問題的新連線等 10 秒：Clash、Xray-core 這類代理一收到 CONNECT 就回成功，之後才連到節點，第一個答案要多等好幾趟來回。
- **合併**：相同的查詢（同一個快取 key）同時進來時，只問上游一次。
- **代理 Down 或 AuthFailed**：快取裡有的照常回答，其餘立刻回 SERVFAIL，不會去連代理。
- **沒有代理**：上游沒有任何 resolver，需要上游的查詢立刻回 SERVFAIL；快取在拿掉代理時已清空，也不會再填入。本地答案（AAAA、區網名稱）照常。
- **快取**：LRU 4096 筆；key = 小寫名稱、類型、class、RD、DO、CD。
  - 帶 RD=0 的查詢只拿得到 resolver 手上已有的答案（常常是空的），所以 RD 也是 key 的一部分，不會冒充一般查詢的答案。
  - 帶任何 EDNS option（client subnet、cookie、padding…）或 EDNS 版本不是 0 的查詢，答案可能只適用於那一個查詢：不查快取、不寫快取，也不和相同的問題合併。
  - 正向答案的 TTL = 答案中最小的 TTL，限制在 0–86400 秒。
  - 否定答案（NXDOMAIN 或沒有資料）的 TTL = min(SOA TTL, SOA minimum)，限制在 5–300 秒；沒有 SOA 時用 60 秒。
  - SERVFAIL 和其他錯誤不快取；命中時 TTL 扣掉已經過的時間。
  - 換代理或換 resolver 時清空。
- **從 Mac 查一個名稱**（`look_up`）：得到帳號會得到的位址。經代理用 TCP 問同樣的兩個 resolver（第一個失敗或 2.5 秒沒有回答就同時問第二個，共 10 秒），只問 IPv4，不快取，也不需要 `NetStack`；名稱不在 Mac 上解析。給問 `claude.ai` 看到的出口用（[instance.md](instance.md)〈出口 IP〉）。
- **UDP 大小**：回覆超過 guest 的 EDNS 大小（沒有 EDNS 時為 512）時，只回問題並設 TC=1。另外也不超過一個 frame 能裝的大小（MTU − 28），因為閘道不做 IP 分段。
- **主機名稱標示**：記住每個 IP 最近一次被解析時的名稱（LRU 4096 筆），讓介面能顯示連線的目的地名稱。
- **統計**：查詢數、快取命中、SERVFAIL 數、上游延遲 p50／p95（最近 512 筆）。

### 時間（SNTP）

本地位址的 UDP 123 用 Mac 時鐘回答 SNTPv4 mode 4：stratum 3、refid = 閘道 IP、LI = 0、precision −20、root dispersion 1 ms，originate 欄位帶回 client 的傳送時間。

### 目的地政策

閘道自己的服務（DNS、NTP、ping）在檢查政策之前就處理掉。之後一律封鎖：

| 範圍 | 說明 |
|---|---|
| 0.0.0.0/8、127.0.0.0/8 | 本機、未指定 |
| 10.0.0.0/8、172.16.0.0/12、192.168.0.0/16 | 私有網路（包含 10.0.2.2，所以碰不到 Mac） |
| 100.64.0.0/10、169.254.0.0/16 | CGNAT、link-local（包含雲端 metadata 位址） |
| 192.0.0.0/24、192.0.2.0/24、192.88.99.0/24、198.18.0.0/15、198.51.100.0/24、203.0.113.0/24 | 保留、文件、測試用 |
| 224.0.0.0/4、240.0.0.0/4（含 255.255.255.255） | 群播、保留 |
| TCP 目的地 port 0 | 無效 |

不做依 port 的規則。帳號開啟區網存取時，10.0.0.0/8、100.64.0.0/10、172.16.0.0/12、192.168.0.0/16 改走〈區網存取〉，其餘照表封鎖。

### 區網存取

使用者在帳號設定的「連線 → 區網」逐帳號開啟（`instance.update` 的 `lanAccess`，預設關閉；`NetStack::set_lan_access`）。開啟後，guest 用原本的區網 IP 直接連線，閘道把允許的目的地交給這台電腦連，對方看到的是這台電腦的 IP。上網、DNS 照舊只經過代理。

**哪些位址**：10.0.0.0/8、100.64.0.0/10（Tailscale 等）、172.16.0.0/12、192.168.0.0/16，包含這台電腦自己在這些網段的 IP（使用者決定），所以也連得到這台電腦上監聽區網介面的服務，包括其他帳號開在區網 IP 的服務連接埠。永遠不含：網卡自己的網段（10.98.0.0/24）、loopback、link-local（含雲端 metadata）、群播、廣播、保留位址、IPv6，以及 port 0。TCP 53 與任何 UDP 53 仍由閘道自己的 DNS 回答，查詢不會經區網送出。

| 協定 | 做法 |
|---|---|
| TCP | 與代理相同，先連上再回 SYN-ACK：`LanConnector::tcp` 在 10 秒內連上才放行，`TCP_NODELAY`。區網連線的 smoltcp 緩衝為接收、傳送各 1 MiB，轉送一次 256 KiB，讓快速的區網跑得滿；不設頻寬上限 |
| UDP | 每組（guest 埠, 目的地）一個 connect 過的 UDP socket，雙向 60 秒沒有資料就關閉。回覆超過一個 frame（MTU − 28）時丟棄，閘道不做分段 |
| ping | macOS 用不需權限的 ICMP datagram socket（`SOCK_DGRAM`／`IPPROTO_ICMP`），識別碼與序號隨機，只認來源、識別碼、序號與資料都相符的回覆；Windows 用 `IcmpSendEcho`。3 秒內有回覆才回給 guest |

| 這台電腦連線的結果 | guest 看到 |
|---|---|
| 成功 | SYN-ACK |
| 拒絕連線 | RST → ECONNREFUSED |
| 網路無法到達 | ICMP 3/0 |
| 被防火牆擋下（EACCES／EPERM） | ICMP 3/13 |
| 主機無法到達、10 秒逾時、其他錯誤 | ICMP 3/1 |

區網的結果不影響代理健康度。

**上限**（每個帳號）：新的區網連線（TCP、UDP、ping 合計）每秒 100 個、最多累積 500 個，超過的 TCP 回 RST、UDP 回 ICMP 3/13，記為 `LanRateLimit`；同時 256 條 TCP（與帳號的 1024 條共用）、進行中的連線 128 個（其餘排隊）、256 個 UDP 流、64 個等回覆的 ping。只限制開新連線的速度，已建立的連線不限速。

**開關**：每次切換都有新的 generation。關閉時，該帳號所有區網 TCP 連線立刻對 guest 送 RST、UDP socket 關閉、還在等的 ping 不再回覆；新的 SYN 回 ICMP 3/13。換代理（`set_proxy`）只重設經代理的連線，區網連線不受影響。

**計數**：區網的位元組另計在 `lan_bytes_up`／`lan_bytes_down`，不算進 `traffic()`（那是經代理與外界交換的流量）；另有 `lan_tcp_total`、`lan_udp_total`、`lan_pings`、`lan_udp_dropped`。

**實測**（2026-11-14，Apple M5 Pro，release，MTU 1500，`cm-instance` 的 `e2e lan`，對這台電腦自己的區網 IP 各傳 2 GiB）：下載約 3.4–3.5 Gbps、上傳約 3.8–3.9 Gbps，閘道所在程序 CPU 約 125%；同一個 build 經本機測試代理是 3.2／3.1 Gbps。瓶頸是閘道逐個 frame 的處理，不是緩衝：緩衝改成 256 KiB 時下載不變、上傳少約 15%。要接近 10 Gbps 需要加大 VM 與閘道之間的 MTU 或多核心的資料路徑，尚未實作。

**macOS 的區域網路權限**：macOS 15 起，連到區網的程式可能需要使用者在「系統設定 → 隱私權與安全性 → 區域網路」允許 Claude Manager；沒有允許時連線會失敗（guest 看到 ICMP 3/1）。

### 代理健康度

```
Unknown ──成功──▶ Healthy ──代理故障──▶ Degraded ──連續 3 次代理故障──▶ Down
   ▲               ▲  ◀─────成功────────────┘                           │
   └─ set_proxy()  └──────────────── 探測成功 ◀──────────────────────────┘
帳密被拒／沒有可用的認證方式 ──▶ AuthFailed（直到 set_proxy() 或探測成功）
```

- 只有 `is_proxy_fault()` 為真的結果才算代理故障；目的地的問題（拒絕、無法到達、太慢）不算。DNS 上游的連線也會計入。
- **經 Xray-core 的代理**：Xray-core 的 SOCKS 入站在連到節點之前就回 CONNECT 成功（REP 0x00，約 1 ms），節點或目的地連不上時才把連線關掉，照上表看不出代理故障。所以這類代理把**探測目標（第一個 resolver:53）回了成功卻在送出資料前、或沒有任何回應就關閉（我們最多等 10 秒）**也算代理故障，健康度才會走到 Down、背景探測才會啟動；Xray-core 停止或重啟中時連 127.0.0.1 被拒，本來就算代理故障。節點完全沒有回應時，每條連線等滿 10 秒才算一次，所以約 30 秒才走到 Down。
- Unknown／Healthy／Degraded：新連線照常嘗試。Down／AuthFailed：新連線立刻回 ICMP 3/0，DNS 回 SERVFAIL。
- **既有連線永遠不受健康度影響**，閘道也不會因此停掉任何東西。
- **背景探測**：只在 Down／AuthFailed 時進行。對第一個 resolver:53 做一次 SOCKS 握手加 CONNECT，間隔 1、2、5、10、30 秒，之後維持 30 秒。只要代理有回應 CONNECT（即使是拒絕）就算恢復；經 Xray-core 的代理則要等到 resolver 回答一個問題，最多等 10 秒，和 guest 的查詢一樣久。
- `set_proxy()` 會重設所有連線（對 guest 送 RST）、清空 DNS 快取、健康度回到 Unknown。舊代理的結果一律忽略。
- `clear_proxy()` 一樣重設連線、清空 DNS 快取、健康度回到 Unknown，之後沒有任何出口（見〈保證〉），直到下一次 `set_proxy()`。沒有代理時不記錄健康度、也不探測；`probe()` 立刻回錯誤（`ProxyIo`，`NotConnected`），不連任何地方。

### 統計與事件

- `stats()` 隨時讀取（atomic 計數器）：上下行位元組（TCP 內容，以及向 resolver 查詢的 DNS 訊息）、連線數（目前／累計）、各原因的連線失敗數、DNS 查詢／命中／失敗與延遲、UDP 封鎖數、IPv6 與其他丟棄數、送出的 ICMP、frame 進出數、ENOBUFS 重送、超長 frame、因佇列滿而丟棄的 frame。
- `traffic()`：帳號與外界交換的位元組數 `Traffic {up, down}`，所有網卡加總，只讀四個 atomic，背景服務每秒讀一次換算成 `instance.traffic`（`docs/protocol.md`）。
  - 計入：TCP 內容（guest 寫進 socket、從代理寫回 guest 的資料），以及 DNS proxy 經代理送給 resolver 的查詢與收到的回答。計數就在原本轉送資料的地方加總，不另外配置記憶體或上鎖。
  - 不計入：IP／TCP 標頭、SOCKS5 握手、重送；閘道自己回答的 DNS 快取、ICMP、SNTP；被封鎖或丟棄的封包；區網存取直接交換的資料（另計，見〈區網存取〉）。
- `health()` 是 `watch`；`events()` 是 `broadcast`：`Health`、`Rejected`、`LinkDown`。
- `Rejected` 事件同一組（目的地, 原因）每 10 秒最多一次；`recent_rejections()` 保留最近 100 筆完整紀錄。
- `flows()` 列出每條連線：所在網卡、來源 port、目的地、主機名稱、狀態、位元組數、存在時間。

### 關閉

- `LinkHandle::detach()`：runner 停止，該網卡的 flow task 全部中止（代理連線隨之關閉），讀寫 task 結束，link 關閉。直接丟掉 `LinkHandle` 也會 detach，只是不等待。
- `NetStack::shutdown()`：detach 所有網卡、停止探測、關閉 DNS 上游連線。之後 `attach` 會回 `AttachError::ShutDown`。沒有「排空」模式。

## 上限

| 項目 | 上限 |
|---|---|
| 每個帳號的連線數 | 1024（超過的 SYN 回 RST） |
| 同時進行的 CONNECT | 256（其餘排隊） |
| 每條連線的緩衝區 | smoltcp 接收 64 KiB＋傳送 128 KiB＋轉送 2 × 16 KiB |
| 每張網卡的 frame 佇列 | 進出各 1024 |
| 同時解析中的 DNS 查詢 | 256（超過的回 SERVFAIL） |
| DNS 快取／主機名稱表 | 各 4096 筆 |
| 每條 resolver 連線 | 64 個問題，問滿就開新的，舊的答完就關 |
| ICMP 3/3、3/2 | 每張網卡每秒 100 個，最多累積 200 個 |
| `Rejected` 節流表／紀錄 | 1024 組／100 筆 |
| 新的區網連線 | 每秒 100 個，最多累積 500 個 |
| 區網 TCP／進行中的區網連線 | 256 條／128 個（其餘排隊） |
| 區網 UDP 流／等回覆的 ping | 256 個／64 個 |
| 每條區網 TCP 連線的緩衝區 | smoltcp 接收 1 MiB＋傳送 1 MiB＋轉送 2 × 256 KiB |

連線數、CONNECT 與 DNS 的上限可用 `NetConfig::limits` 調整。

## 失敗時的行為

| 情況 | guest 看到 | 其他 |
|---|---|---|
| 代理掛掉（連不上） | 新連線 ICMP 3/0；連續 3 次後立刻失敗，DNS 回 SERVFAIL（快取除外） | 既有連線不受影響；背景探測，恢復後自動回到 Healthy |
| 代理帳密錯誤 | 新連線 ICMP 3/0 | 健康度 AuthFailed，不再用錯的帳密去連 |
| 目的地拒絕或無法到達 | RST 或 ICMP（見上表） | 不影響健康度 |
| 目的地很慢 | 15 秒後 ICMP 3/1 | 不影響健康度，也不影響其他連線 |
| 代理很慢，DNS 要先重新連線 | 答案晚到；10 秒內都沒有才是 SERVFAIL | 同時問第二個 resolver，先到的算數 |
| guest 不讀資料 | — | 只卡住這條連線；閘道停止從上游讀取 |
| 傳送佇列滿 | 延後送出 | smoltcp 自動延後，佇列有空位時繼續 |
| guest 消失但 link 還在 | — | keep-alive 沒有回應，約兩分鐘後關閉連線 |
| link 斷掉 | — | 發出 `LinkDown`，該網卡的連線全部關閉 |

## 公開 API

```rust
let stack = NetStack::new(NetConfig::new(proxy));           // 需要在 Tokio runtime 內呼叫
let idle = NetStack::new(NetConfig::without_proxy());       // 沒有出口，直到 set_proxy
let link = stack.attach(LinkSpec::vm("vm", gw_mac), FrameLink::unix_datagram(fd, 1500)?)?;
stack.set_proxy(other_proxy);
stack.clear_proxy();              // 拿掉代理：連線重設、DNS 清空，之後什麼都不連
let has_proxy = stack.has_proxy();
stack.set_lan_access(true);       // 區網存取；關閉時重設所有區網連線
let lan = stack.lan_access();
stack.set_dns(DnsConfig::default());
stack.reset_dns();                // 主機睡醒後：關閉池中的 resolver 連線、清空快取，resolver 不變
let health = stack.health();      // watch::Receiver<ProxyHealth>
let events = stack.events();      // broadcast::Receiver<NetEvent>
let stats = stack.stats();        // NetStats
let traffic = stack.traffic();    // Traffic {up, down}：與外界交換的位元組數
let flows = stack.flows();        // Vec<FlowInfo>
let rtt = stack.probe().await?;   // Duration，結果也會更新健康度
link.detach().await;
stack.shutdown().await;

let addresses = cm_netstack::look_up(&proxy, "example.com").await?;  // Vec<Ipv4Addr>：經代理查，不需要 NetStack
```

預設位址：

- VM 網卡：`LinkSpec::vm`，閘道 10.98.0.1/24，guest 靜態設定為 10.98.0.2。

## 設計取捨

- **暫停中的 socket 不參與輪詢**：smoltcp 0.14 對暫停 SYN-ACK 的 socket 一律回報「現在就要送」，放在輪詢集合裡會讓 runner 在 CONNECT 期間空轉，所以另外放一個集合，只用來接收它的 SYN。
- **smoltcp 只設定閘道位址**：額外位址只存在分類器裡。`any_ip` 已經會接收任何位址，而 smoltcp 預設最多只能設定 2 個位址。
- **keep-alive 60 秒**：沒有它，閒置超過 120 秒的連線會被 smoltcp 的逾時中斷（見〈TCP 連線〉）。
- **DNS 寧可晚一點回答，不早回失敗**：guest 的 systemd-resolved 收到 SERVFAIL 會立刻重問，再失敗就把失敗記住 10 秒，這段時間重新整理網頁也沒用；答案晚到則照常使用。總共 10 秒是因為一般程式的解析器最少等這麼久（glibc 每次 5 秒、試 2 次），Chrome 等得更久。
- **DNS 上游連線不長留**：resolver 會自己斷線，8.8.8.8 是閒置 2 秒或答滿 64 個問題，1.1.1.1 是閒置 10 秒（沒有官方數字，2026-12-22 在一條線路上實測）。斷線的消息經代理回來還會更晚（Xray-core 約 3 秒），這段時間送出的問題不會有回答，要等到問第二個 resolver 才救得回來。所以我們搶在它之前關掉。來回超過 0.5 秒的線路仍會剩下一小段來不及的時間，那時慢幾秒，但不會失敗。
- **代理位址不依序等待**：代理填 `localhost` 時，Windows 先給 `::1`，代理軟體多半只聽 127.0.0.1，而 Windows 連沒人聽的本機埠約 2 秒才報錯（2026-12-22 在 Windows 11 測試機上量到 2.02–2.06 秒）；依序嘗試會讓每條連線都慢 2 秒。
- **CONNECT 回覆階段的連線中斷不算代理故障**：有些代理在目的地連不上時直接關閉連線，算成故障會讓目的地的問題拖垮整個代理。
- **CONNECT 上限採排隊**：超過 256 個時排隊等候，而不是拒絕；guest 只會覺得連線比較慢。
- **`attach` 回傳 `Result`**：網卡設定不合法（例如群播 MAC、MTU 與 link 不符）時回錯誤，而不是讓 smoltcp panic。

## 測試

```
just test                                   # 全部
cargo test -p cm-netstack --all-features    # 只跑這個 crate
```

- **單元測試**（`src/` 各模組底部）：分類規則、封包產生、SOCKS5 編碼（RFC 範例、每種 REP／ATYP／BND）、代理位址的交錯嘗試（`src/race.rs`、`src/socks5/tests.rs`：第一個位址 2 秒才拒絕、記住連上過的、遠方代理不會每次多開一條）、DNS 訊息與快取 TTL、本地答案、SNTP、目的地政策、健康度狀態機、速率限制、事件節流、link 傳輸（含 ENOBUFS 重送）。解析外部輸入的地方都用 proptest 餵任意位元組。
- **端對端測試**（`tests/gateway/`）：假的 guest 是另一個 smoltcp stack，加上手工組的 frame；代理是本機 127.0.0.1 上的假 SOCKS5 server，可以逐一目的地設定行為（echo、吸收、送出大量資料、DNS、REP 錯誤、卡住、閘門、握手中斷、拒絕帳密），並記錄每一個 CONNECT。涵蓋：
  - CONNECT 成功前沒有 SYN-ACK；各種 REP 對應正確的 RST／ICMP 並附上原始標頭；CONNECT 回覆 15 秒逾時回 ICMP 3/1。
  - 封鎖的目的地回 ICMP 3/13，代理完全沒收到請求；非 DNS 的 UDP 回 ICMP 3/3 且有速率限制；IPv6 丟棄並計數；只回答閘道的 ARP，不回應探測。
  - DNS 快取（RD=0 的答案不會給 RD=1 的查詢、帶 client subnet 的查詢不進快取）、合併、失敗切換（被拒與逾時）、全部逾時回 SERVFAIL、截斷後改用 TCP、代理 Down 時快取照常回答、連線池重試與第二條連線、閒置關閉。
  - 從 Mac 查名稱（`tests/gateway/lookup.rs`）：經代理問第一個 resolver、它失敗時第二個頂上、分得出是代理還是名稱的問題。
  - 慢代理與會斷線的 resolver（`tests/gateway/dns_upstream.rs`）：第一個答案 7 秒才到、CONNECT 4 秒才成功、一頁 8 個新名稱同時查、停頓後與問滿 64 個之後不會問到已斷的連線、斷線時只重開一條、連線無聲壞掉時及時換新。
  - 一條卡住的 CONNECT 不影響另外 50 條；連續 3 次代理故障進入 Down，既有連線持續傳輸，探測後恢復；`set_proxy` 重設所有連線；guest 不讀時上游也停止讀取。
  - 閒置連線撐過 120 秒逾時、guest 消失後連線被回收、經 datagram socket 與 stream 的完整 TCP、shutdown 後代理端沒有任何殘留連線。
  - 沒有代理（`tests/gateway/no_proxy.rs`）：新連線立刻 ICMP 3/0、DNS 回 SERVFAIL、`probe()` 失敗，假代理一次連線都沒收到；`clear_proxy()` 重設既有連線、清空快取、之後什麼都不連，`set_proxy()` 後恢復。
  - 2000 個隨機損壞的 frame 之後，閘道照常運作。
  - 區網存取（`tests/gateway/lan.rs`，以 `set_lan_connector` 換成假的區網：區網位址對到本機的 echo server，並記錄每次撥號）：關閉時私有位址回 ICMP 3/13、完全沒撥號；開啟後 TCP、UDP、ping 由這台電腦送出，代理一次都沒收到，位元組另計、`traffic()` 為 0；3 MiB 大量傳輸內容不變；公網照舊走代理；loopback、link-local、網卡網段、保留位址與 port 0 從不撥號；拒絕與無法到達回 RST／ICMP 3/1；關閉時只重設區網連線、換代理時區網連線不受影響；區網的 DNS（TCP 與 UDP）仍由閘道回答；一次湧入 700 個新連線時約 500 個之後被 `LanRateLimit` 擋下。
  - 真正的 socket（`src/lan/connector.rs`）：這台電腦的 TCP、UDP 撥號，以及不需權限的 ping（ping 127.0.0.1）。
- 測試都在本機進行，不連外網。需要計時的部分會在只剩計時器的時候才暫停 tokio 時間，因為暫停時間下真實 I/O 可能被提前觸發的計時器搶先。

## 已知限制

- 閘道不重組也不產生 IP 分段：guest 的分段封包直接丟棄，UDP 回覆不超過一個 frame。
- 經代理時不支援 TCP 以外的上游協定；QUIC 等 UDP 流量會收到 ICMP 3/3，應用程式通常會改用 TCP。區網存取開啟時，私有位址的 UDP 與 ping 可以通，但廣播、群播（mDNS、SSDP）仍不支援。
- macOS 的 datagram socket 無法得知對方已關閉，要到下次送出才會發現（見〈Frame link〉）。
