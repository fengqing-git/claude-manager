# claude-manager-plugin

用 Rust 寫 Claude Manager 的插件。插件編譯成 WASI 0.3 的 WebAssembly component（目標 `wasm32-wasip3`），由 App 執行；插件要做的事都透過這個 crate 呼叫 App，每個介面要清單（`cm-plugin.json`）列出的權限。

這個 crate 還沒發佈到 crates.io，先用路徑引用。完整的範例見 [examples/quota-alerts](../../examples/quota-alerts)。

## 開始

用 [rustup](https://rustup.rs) 安裝插件用的 Rust，cm-plugin 與商店一律用這個版本編譯：

```sh
rustup toolchain install 1.100.1 --target wasm32-wasip3
```

再到插件的資料夾裡執行一次，編輯器和直接執行的 `cargo` 就會用同一個版本：

```sh
rustup override set 1.100.1
```

插件的資料夾裡不要放 `rust-toolchain.toml`（或舊名 `rust-toolchain`）：cm-plugin 編譯時不看它，`cm-plugin check` 會要你刪掉，商店也會退回。要和同事共用設定，就把它放在插件資料夾的上一層。

`Cargo.toml`：

```toml
[lib]
crate-type = ["cdylib"]

[dependencies]
claude-manager-plugin = { path = "…/sdk/rust/claude-manager-plugin" }
```

`src/lib.rs`：

```rust
use claude_manager_plugin::prelude::*;
use claude_manager_plugin::{accounts, notify};

#[plugin::start]
async fn start(config: Config) -> Result<()> {
    let views = accounts::list().await?;
    log::info!("{} accounts", views.len());
    notify::send("Hello".into(), format!("{} accounts", views.len())).await?;
    Ok(())
}
```

編譯：`cargo build --release --target wasm32-wasip3`，產物是 `target/wasm32-wasip3/release/<套件名>.wasm`。上架時由商店從原始碼編譯，清單的 `build.rust.package` 寫套件名。

## 插件的一生

| App 做的事 | 插件這邊 |
|---|---|
| 啟動插件 | 呼叫 `start(config)`。`start` 可以一直執行下去，例如每隔幾分鐘查一次東西；兩秒內沒回來，App 就當它已經啟動 |
| 頁面送來訊息 | 呼叫 `on_message(page, json)`，`start` 還在執行也一樣 |
| 停止插件（關掉、更新、移除） | 呼叫 `stop()`。這時 `clock::sleep` 與 `Subscription::next` 立刻回來，`stopping()` 變成 `true`，`start` 要很快自己結束 |
| `start` 回傳錯誤或當掉 | 結束插件，把錯誤寫進插件的記錄，稍後重新啟動 |

只需要 `start` 時用 `#[plugin::start]`。要處理停止或頁面訊息時，實作 `Plugin` 再匯出：

```rust
struct Activity;

impl Plugin for Activity {
    async fn start(config: Config) -> Result<()> { /* … */ Ok(()) }
    async fn stop() { /* 收尾 */ }
    async fn on_message(page: String, json: String) { /* … */ }
}

claude_manager_plugin::export_app!(Activity);
```

掛在帳號上的插件（清單 `kind` 是 `account`）打開這個 crate 的 feature `account`，另外實作 `Tools`（給 Claude 用的工具），改用 `export_account!`。

`Config` 是 App 給的啟動設定：`language()`（App 現在的介面語言，如 `zh-TW`，通知就用這個語言寫）、`accounts()`（掛在哪些帳號上）、`permissions()`、`plugin()`、`version()`、`kind()`；之後版本多給的用 `get()` 讀。

## 呼叫 App

`accounts`、`chats`、`folders`、`proxies` 等模組對應 [api/](../../../api) 開放的方法，由 WIT 產生，都是 `async`，失敗時回 `ApiError`：

- `code`：六種之一，`Denied`、`NotFound`、`Invalid`、`RateLimited`、`Unavailable`、`Internal`；
- `app_code`：App 自己的代碼，各方法的說明會提到，例如 `not_https`；
- `param(name)`、`retry_after()`：代碼裡空出來的值，以及 `RateLimited` 時該等多久。

插件自己的函式回 `claude_manager_plugin::Result`，`?` 能把任何錯誤轉成它；`Error::api()` 取回原來的 `ApiError`。

App 本身有的限制：

| 介面 | 限制 |
|---|---|
| `notify::send` | 標題 100 字、內文 1000 字以內；每分鐘 10 則 |
| `storage` | 每個插件都有，不必列在清單。鍵 1–512 位元組，值 1 MiB；檔案路徑最多 8 段，每段 1–100 個 `A-Z a-z 0-9 . _ -`、不以 `.` 開頭，檔案 10 MiB |
| `log` | 每行 8 KiB，每秒 50 行 |
| `http::fetch` | 只用 `https`、只連清單列出的網域（逐字相同，子網域另外列），憑證一律驗證；轉址只跟到清單列出的網域，其他的 3xx 原樣交回。每分鐘 120 次，每次 60 秒、各 10 MiB |
| `ui::post_message` | 把 JSON 送給插件自己的頁面（清單 `ui.placements` 的 `id`），頁面沒開時就丟掉 |

## 時間、記錄與事件

- **時間**：`std::time::SystemTime::now()` 與 `std::thread::sleep` 在插件裡不能用。改用 `clock::now_ms()`、`clock::now()`、`clock::sleep(duration)`；`clock::timestamp` 與 `clock::parse_timestamp` 在毫秒與 API 的時間字串（如 `2026-12-12T09:30:00Z`）之間轉換。
- **記錄**：`log::debug!`、`log::info!`、`log::warn!`、`log::error!`，寫進使用者在 App 裡看得到的插件記錄。
- **事件**：`events::subscribe(&[events::ACCOUNTS_STATUS])` 之後用 `next().await` 一則則讀，`payload()` 換成 API 的型別。`next()` 回 `None` 有兩種情況：插件要停止了，或是 App 結束了訂閱（插件處理得太慢、跟不上時）。後者要重新訂閱，並重新讀一次目前的狀態，因為中間的事件不會補送。先訂閱再讀狀態，兩者之間的變化就不會漏掉。

```rust
let mut events = events::subscribe(&[events::ACCOUNTS_STATUS]).await?;
while let Some(event) = events.next().await {
    if let events::Payload::AccountsStatus(change) = event.payload()? {
        log::info!("{} is now {:?}", change.account, change.status.state);
    }
}
```

## 要留意的地方

- **不要用 `std::collections::HashMap` 與 `HashSet` 的預設雜湊**：它要向系統取亂數，會匯入 App 不提供的 `wasi:random`，插件就載入不了。用 `BTreeMap`、`BTreeSet`，或給 `HashMap` 一個固定的雜湊器。
- **`thread_local!` 不在各次呼叫之間共用**：`start`、`stop`、`on_message` 是各自的工作，在 `stop` 設的 thread-local，還在執行的 `start` 看不到。要共用的狀態放在 `static`（`Mutex`、`AtomicBool` 等）。
- 插件能匯入的只有插件 API 與 `wasi:cli`、`wasi:clocks`。`std::fs`、`std::net`、`std::process` 都不能用；檔案用 `storage`，網路用 `http`。

## 測試

[smoke-host](../../smoke-host) 在本機扮演 App，照情境腳本回答方法、送事件，並核對插件發的通知、寫的記錄與儲存的內容，見 [sdk/README.md](../../README.md)。
