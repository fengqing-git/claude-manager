# 插件 SDK

用 Rust 或 TypeScript 寫 Claude Manager 的插件。插件是一個 WebAssembly component（WASI 0.3），對著 [wit/plugin](../wit/plugin) 的 world 編譯：`app` 是一般的插件，`account` 是掛在帳號上、多了給 Claude 用的工具的插件。能呼叫的方法、事件與型別見 [api/](../api)。

| 資料夾 | 內容 |
|---|---|
| `rust/claude-manager-plugin` | Rust SDK，見[說明](rust/claude-manager-plugin/README.md) |
| `ts/plugin` | TypeScript SDK（預覽），見[說明](ts/plugin/README.md)；也有插件頁面用的部分（`@claude-manager/plugin/ui`，以及不用打包工具的 `cm-plugin-ui.js`），Rust 寫的插件也能用 |
| `examples/quota-alerts` | 範例「額度提醒」，Rust，見[說明](examples/quota-alerts/README.md) |
| `examples/account-activity` | 範例「帳號動態」，TypeScript，有側邊欄頁面，見[說明](examples/account-activity/README.md) |
| `smoke-host` | 測試用的小主機，見下面 |
| `scripts/gen.py` | 從 `api/api.json` 與 `wit/plugin` 產生兩個 SDK 的 WIT 副本、各介面的包裝、事件內容的型別與換算表 |

插件的名稱除了 `name`，還可以用 `names` 依語言寫（`zh-TW`、`zh-CN`、`en`、`ja`），App 照目前的語言顯示，見 [docs/plugins.md](../docs/plugins.md)〈名稱〉；兩個範例都寫了四種語言：「額度提醒／额度提醒／Quota Alerts／利用枠アラート」與「帳號動態／账号动态／Account Activity／アカウントの動き」。

插件用 `cm-plugin`（`crates/cm-plugin-cli`）檢查、編譯、打包，見 [docs/plugins.md](../docs/plugins.md)〈用 cm-plugin 檢查、編譯、打包〉。範例和每個插件一樣自成一體：Rust 範例有自己的 workspace、`Cargo.lock` 與 release 設定，不屬於 `sdk/` 的 workspace。SDK 還沒發佈到 crates.io 與 npm，範例用路徑引用它們，所以 cm-plugin 要加 `--sdk sdk`（下面的指令都加了）。

## 指令

| 指令 | 做什麼 |
|---|---|
| `just sdk-gen` | 重新產生 SDK 裡從 API 來的檔案，以及 `cm-plugin-ui.js`（連同範例裡的副本）。`just api-gen` 會一併跑，`just api-check` 會檢查 API 來的那些是不是最新的 |
| `just sdk-typecheck` | 檢查 TypeScript SDK、範例與頁面的型別 |
| `just sdk-build` | 用 cm-plugin 編譯兩個範例，放在 `target/sdk/<範例>/plugin.wasm` |
| `just sdk-smoke` | 在測試用小主機上跑範例的情境 |
| `just sdk-pack` | 用 cm-plugin 檢查、編譯並打包兩個範例，放在 `target/sdk/packages` |

工具鏈：Rust 由 `sdk/rust-toolchain.toml` 固定（1.100.1，目標 `wasm32-wasip3`）；TypeScript 要 Node.js，jco 與 TypeScript 的版本由各自的 `package-lock.json` 固定。cm-plugin 編譯插件時用的版本寫在 `crates/cm-plugin-cli/src/toolchain.rs`，和這裡的一致（有測試核對）。

`sdk/rust-toolchain.toml` 管的是 SDK 和放在 `sdk/` 底下的範例。插件自己的資料夾裡不要放這個檔案：cm-plugin 會擋下，商店也會退回。想讓編輯器用同一個版本，做法見 [Rust SDK 的說明](rust/claude-manager-plugin/README.md#開始)。

## 測試用小主機

`smoke-host` 照插件通道的規則扮演 App：權限、通知與儲存的限制、事件、啟動設定都跟 App 一樣，daemon 的方法則由範例旁的情境腳本 `smoke.json` 回答。時鐘只在插件睡眠時前進，所以幾小時的情境一眨眼就跑完。

1. 先檢查 component 的 world：只能匯入插件 API 與 `wasi:cli`、`wasi:clocks`，匯出要對得上種類。
2. 照情境一次次啟動插件：每次可以換語言、預先放好儲存的內容、改寫某些方法的回答，也可以模擬頁面送來的訊息。
3. 在情境指定的時候停止插件：插件睡過了指定的時間、發了幾則通知，或是一陣子什麼都沒呼叫。停止後 `start` 要在一秒內自己結束。
4. 核對通知、記錄、儲存與送給頁面的訊息。

它只給清單列出的權限，加上人人都有的 `storage`；清單少列了權限，情境就會失敗。

```sh
smoke-host --api api/api.json --manifest <cm-plugin.json> --scenario <smoke.json> <plugin.wasm>
```

情境的寫法見 `smoke-host/src/scenario.rs` 開頭的說明。
