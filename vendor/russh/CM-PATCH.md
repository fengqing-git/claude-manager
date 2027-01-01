# russh 0.65.0 with per-channel flow control

這是 crates.io 上的 [russh 0.65.0](https://crates.io/crates/russh/0.65.0)（Apache-2.0），由根目錄 `Cargo.toml` 的 `[patch.crates-io]` 取代原版。所有改動的地方都標了 `Claude Manager patch (CM-PATCH.md)`。

## 為什麼要改

原版 client 收到 channel 資料時，先補滿那個 channel 的視窗，再 `await` 送進 channel 的 bounded queue。只要有一個 channel 的資料沒人讀（例如輸出接到不捲動的 `less`），queue 一滿，整個 session loop 就停在那裡：其他 channel 的資料、視窗調整、keepalive 全部跟著停。Claude Manager 一個帳號的終端機都在同一條 SSH 連線上（MCP 連線另有幾條，每條最多 192 個），等於整個帳號卡住。

上游的立場是「應用程式必須一直讀」（[#730](https://github.com/Eugeny/russh/pull/730) 已被拒絕），但連到應用程式之外的讀取端（終端機、App、MCP 程式、連接埠轉送的 TCP 用戶端）時做不到。

## 改了什麼

- **視窗依讀取量重開**：收到資料只扣視窗（`Encrypted::take_window`），不再立刻補回；應用程式從 channel 取走資料時才依取走的量補回（`Encrypted::reopen_window`），讓視窗加上還沒讀的量不超過 `Config::window_size`，至少能補回八分之一時才送 `CHANNEL_WINDOW_ADJUST`（原本是一半，單一 channel 的速度因此最多只有每個來回半個視窗；2026-11-16 為了 SSH 伺服器的傳輸改成八分之一）。
- **送給應用程式永不等待**：queue 滿時訊息排進那個 channel 自己的 backlog（`client/inbound.rs`）。
  - 兩則非資料訊息之間的 data 與 extended data 併成一段（data 受視窗限制；送出時每塊最多 64 KiB），所以對方怎麼切封包，backlog 都只有幾筆。同一段裡 data 先於 extended data 送出（兩者本來就是不同的串流）；與 `Eof`、`ExitStatus`、`Close` 等訊息的先後不變。長度 0 的資料不排入。
  - 非資料訊息每個 channel 最多排 64 則、每段的 extended data 最多 4 種，超過視為攻擊並以 `Error::Inconsistent` 結束連線。
  - `Close` 排在 backlog 之後送達，送完才移除 channel；`Close` 之後對方再送的東西一律丟棄。
  - 連線結束時（斷線、逾時、錯誤），還在 backlog 的訊息交給一個 task 以 `send().await` 送完，應用程式照樣收到尾端的輸出與結束碼（原版在送進 queue 前不會再讀，所以也不會遺失）。
- **讀取通知**：`ChannelReadHalf` 帶著 `TakenNotifier`，每取走一則訊息（`wait`、`poll_wait`／`ChannelRx`）就以 unbounded channel 告訴 session 取走多少位元組；session loop 每輪最多處理 256 則，送出 backlog 並重開視窗。取走 `Open`（`wait_channel_confirmation`）與 `ChannelReadHalf` 被丟棄時也會通知。
- **對方超出視窗**：client 收到超過剩餘視窗的資料時記錄錯誤並以 `Error::Inconsistent` 結束連線（原版會默默收下），否則不讀的 channel 會讓記憶體無上限地成長。
- **應用程式不讀了**：`ChannelReadHalf` 被丟棄或 queue 已關閉時，backlog 與尚未讀取的量一起捨棄，視窗照常重開（和原版一樣丟掉資料、讓 channel 繼續流動）。
- **我方先關閉的 channel**：原版收到 server 回覆的 `CHANNEL_CLOSE` 時，因為 channel 已不在 `enc.channels` 而直接忽略，讀取端永遠等不到 `Close`，channel 也一直留在表裡；現在照樣送出 `Close` 並移除。
- `Handler::adjust_window` 改在讀取通知讓視窗重開時呼叫（應用程式已不讀、資料直接捨棄的路徑不呼叫）。
- server 端行為不變（`TakenNotifier` 為 `None`）。
- 為了能執行，修正兩個上游未跟著 API 改的測試（`tests/test_window_adjust.rs`、`tests/auth_signer_failure.rs` 的 `auth_publickey` 參數）與 `channels/mod.rs` 測試裡的 `Channel::new` 參數。

## 升級 russh 時

1. 用新版的原始碼（`~/.cargo/registry/src/*/russh-<版本>/`，刪掉 `Cargo.lock`）取代這個資料夾，重新套用上面的改動；改動點可以搜尋 `Claude Manager patch`，或和原版 0.65.0 做 `diff -r`。
2. 先確認上游是否已提供同等的 per-channel 流量控制；有的話就移除這份 patch。
3. 執行：
   - `cargo test --manifest-path vendor/russh/Cargo.toml --target-dir target/russh-vendor --no-default-features --features aws-lc-rs --lib --tests`（測完刪掉產生的 `vendor/russh/Cargo.lock`）。0.65.0 原版的 `test_server_cert` 本來就有一項失敗，與這份 patch 無關。
   - `cargo test -p cm-guest --test server`：`a_session_nobody_reads_does_not_hold_up_the_others`、`bulk_traffic_both_ways_does_not_stall_the_connection`。
   - 實機：`docs/checklists/M2.md` 第 5 節的 `$E2E flow`。

建置時 russh 在我們的 feature 組合下有兩個上游原有的警告（`pkcs5.rs` 的 `sec`、`MAXIMUM_DECOMPRESSED_PACKET_LEN`），刻意不改。
