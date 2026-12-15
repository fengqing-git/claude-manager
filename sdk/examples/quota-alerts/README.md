# 額度提醒（Rust 範例）

每 5 分鐘讀一次各帳號的 Claude Code 用量；5 小時額度或每週額度用到 80%、95% 時發系統通知，同一個額度週期裡每個門檻只通知一次。第一次執行時，先發一則通知說明它開始運作，以及目前用得最多的額度。

| 檔案 | 內容 |
|---|---|
| `src/lib.rs` | `start` 的迴圈：讀用量、決定要不要通知、睡 5 分鐘 |
| `src/alerts.rs` | 每個帳號、每種額度已經通知到哪個門檻，存在插件的 `storage`，重新啟動也記得 |
| `src/text.rs` | 通知與記錄的文字：繁體中文、简体中文、English、日本語 |
| `cm-plugin.json` | 清單：只要 `accounts.read` 與 `notify` |
| `Cargo.toml`、`Cargo.lock` | 插件自成一個 workspace，有自己的 lockfile 與 release 設定（體積優先、`panic = "abort"`） |
| `docs/`、`assets/icon.svg` | 商店頁的長介紹與圖示 |
| `smoke.json` | 測試用小主機的情境：第一次執行、重新啟動、新的額度週期與刪掉的帳號、還沒有帳號 |

## 編譯與測試

在倉庫根目錄：

```sh
just sdk-build   # 用 cm-plugin 編譯成 target/sdk/quota-alerts/plugin.wasm
just sdk-smoke   # 在測試用小主機上跑 smoke.json 的每一輪
just sdk-pack    # 打包成商店收的 zip，放在 target/sdk/packages
```

## 可以參考的地方

- `#[plugin::start]` 加在一個 `async fn` 上，就是整個插件。
- 迴圈用 `while !stopping()`，並且用 `clock::sleep` 等待：App 停止插件時，`sleep` 立刻回來，`start` 隨即結束。
- 通知用啟動設定的語言寫（`config.language()`）。
- 呼叫失敗時不讓插件結束：`RateLimited` 照 `retry_after()` 等一下再試，其他的寫進記錄，下一輪再讀。
- 對照表用 `BTreeMap` 而不是 `HashMap`，原因見 [SDK 說明](../../rust/claude-manager-plugin/README.md#要留意的地方)。
