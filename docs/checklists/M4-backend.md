# M4 實機檢查清單（登入走代理：daemon 端）

確認 daemon 這一側的登入流程：Claude Code 要求開啟登入頁面時產生 `login.requested`、App 不在時嘗試開啟 App、登入視窗用的 relay 只經該帳號的代理連外、授權後的 `localhost` 回呼能送進 Linux、登入後顯示 email。App 的登入視窗（M5）完成後，再加上視窗端的檢查。

**不要真的登入。** 這份清單只用到登入頁面本身；授權碼與回呼用假的網址驗證。

## 準備

沿用 `docs/checklists/M2.md` 第 10 節的環境（`e2e.env`、`dev_socks`、帳號 `Work` 已啟動、`claude1` 在共用資料夾裡能執行）。另外建置事件與 relay 的小工具：

```sh
cargo build -p cm-client --example probe
PROBE=$CARGO_TARGET_DIR/debug/examples/probe
```

- [ ] `$PROBE events > events.jsonl &` 在背景記錄所有事件（第一行是 `snapshot`，`system.runtime` 為 `real`）。
  - 它以 CLI 身分訂閱，所以登入要求出現時 daemon 會試著開 App（第 1 節第 3 項）。不想開任何 App 時改用 `$PROBE events --as-app`，daemon 會把它當成 App 視窗。

## 1. 登入要求

在真正的終端機（PTY）中：

```sh
cd "$E2E/demo"
cm claude Work
```

1. 首次執行先完成 Claude Code 的引導畫面（主題選擇），然後輸入 `/login` 並按 Enter；出現登入方式時選預設的那一個。
2. 不要在瀏覽器裡完成登入；確認後按 Esc、Ctrl+C 離開。

- [ ] `events.jsonl` 出現 `login.requested`：`instance` 是 Work，`url` 以 `https://claude.com/` 或 `https://claude.ai/` 開頭。
- [ ] 終端機畫面上沒有 OSC 7701 的殘留字元；Claude Code 照常印出可複製的網址。
- [ ] 沒有 App 視窗訂閱事件時，daemon log 出現 `opened the app for a sign-in`（App 未安裝時是 `could not open the app for a sign-in`，屬正常）。
- [ ] 離開 `claude` 後出現 `login.finished`，`outcome` 為 `expired`；`system.snapshot` 的 `logins` 變回空的。
- [ ] daemon log 裡的登入相關行只有主機與路徑：`grep -E '[?&](code|state)=' "$CM_HOME"/logs/daemon.*.log` 沒有輸出（`code=proxy_timeout` 這類錯誤碼欄位不算）。

## 2. relay

```sh
$PROBE relay Work 60 &      # 印出 socks5://127.0.0.1:<port>，60 秒後釋放
curl -sS -o /dev/null -w '%{http_code}\n' --socks5-hostname 127.0.0.1:<port> https://claude.ai/
```

- [ ] relay 只綁在 127.0.0.1（`lsof -nP -iTCP:<port> -sTCP:LISTEN`）。
- [ ] `curl` 拿到 HTTP 狀態碼（例如 200 或 403），`dev-socks.log` 出現 `claude.ai:443` 的 CONNECT（名稱交給代理）。
- [ ] 同一時間 Mac 沒有對 `claude.ai` 做 DNS 查詢：relay 只把名稱交給代理（可用 `sudo tcpdump -i any -n port 53` 選做確認）。
- [ ] `curl --socks5-hostname … http://claude.ai:22/` 之類的非網頁連接埠被拒（SOCKS 錯誤碼 2）。
- [ ] 60 秒後印出 `released`，同一個連接埠再也連不上；`probe` 程式提早結束（Ctrl+C）時也一樣。

## 3. 回呼與登入狀態

回呼只能在真的登入時完整驗證（需要你操作）。自動化測試已涵蓋：只接受 `http://localhost|127.0.0.1:<port>/…` 的 GET、9 KiB 上限、送達後 `login.finished`（`completed`）、讀取 `~/.claude.json` 的 `oauthAccount.emailAddress` 成為 `signedInAs`、log 裡沒有 code／state／email（`cargo test -p cm-daemon --features fake --test login --test login_logs`）。

真的登入時（M5 的登入視窗完成後）：

- [ ] 視窗內看到的出口 IP 等於 `cm proxy test <代理>`。
- [ ] 授權完成後 `login.callback` 回應 `status` 小於 400，Claude Code 顯示登入成功，`cm list` 的「登入帳號」欄出現 email。
- [ ] 第二個帳號登入另一個 email，兩者互不影響。

## 自動化測試

```sh
cargo test -p cm-daemon --features fake --test login --test login_logs --test real_runtime
cargo test -p cm-instance --test lifecycle
```

- [ ] 全部通過。

## 2026-10-14 實測（daemon＋真 VM＋dev_socks）

環境同 `docs/checklists/M2.md` 第 10 節（Claude Code 2.1.299）。沒有實際登入。`cm claude Work` 由腳本在 PTY 中執行：等畫面出現後輸入 `/login`，引導畫面都按 Enter 選預設；事件由 `$PROBE events --as-app` 記錄，所以沒有開 App。

| 項目 | 結果 |
|---|---|
| `login.requested` | 開始執行 `cm claude Work` 後 25.3 秒出現（含腳本等待的 12 秒）；`url` 為 `https://claude.com/cai/oauth/authorize?…` |
| 終端機畫面 | 沒有 OSC 7701 的殘留字元 |
| 離開 `claude` | 工作階段結束 5 秒後出現 `login.finished`（`expired`） |
| daemon log | 只有 `address=claude.com/cai/oauth/authorize`；`grep -E '[?&](code\|state)='` 與 email 都沒有結果 |
| relay | 綁在 `127.0.0.1`（`cm-daemon`）；經 relay 抓 `https://claude.ai/` 得到 HTTP 403（Cloudflare 對 curl 的頁面），0.61 秒；`dev-socks.log` 有 `CONNECT claude.ai:443`（名稱交給代理）；連接埠 22 被拒（SOCKS 錯誤碼 2）；40 秒後印出 `released`，連接埠關閉 |
| 開 App | 沒有 App 視窗訂閱時會開 App、有時不開：由自動化測試 `the_app_is_opened_only_while_no_app_window_listens` 確認（測試只記錄要求，不會真的開 App） |
| 回呼與 `signedInAs` | 只有自動化測試（需要真的登入才能實測） |
