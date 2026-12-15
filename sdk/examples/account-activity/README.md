# 帳號動態（TypeScript 範例，預覽）

帳號開始執行、停止或無法啟動時發系統通知；側邊欄的「帳號動態」頁即時列出最近 50 則變化，可以只看無法啟動的。TypeScript SDK 還是預覽版，見 [SDK 說明](../../ts/plugin/README.md)。

| 檔案 | 內容 |
|---|---|
| `src/main.ts` | 插件程式：訂閱帳號的事件、判斷變化、寫記錄、通知、送給頁面 |
| `src/history.ts` | 最近 50 則變化，存在插件的 `storage`，重新啟動也記得 |
| `src/text.ts` | 通知與記錄的文字：繁體中文、简体中文、English、日本語 |
| `ui/index.html`、`ui/style.css`、`ui/text.js`、`ui/app.js` | 側邊欄的頁面，不用打包工具 |
| `ui/cm-plugin-ui.js` | SDK 的頁面端，由 `just sdk-gen` 從 SDK 複製過來，不要手改 |
| `types/page.d.ts`、`tsconfig.ui.json` | 讓頁面的 JavaScript 也做型別檢查 |
| `cm-plugin.json` | 清單：`accounts.read`、`notify`、`ui`，以及側邊欄的頁面 `activity` |
| `docs/`、`assets/icon.svg` | 商店頁的長介紹與圖示 |
| `smoke.json` | 測試用小主機的情境 |

## 編譯與測試

在倉庫根目錄：

```sh
just sdk-typecheck   # 插件程式與頁面的型別
just sdk-build       # 用 cm-plugin 編譯成 target/sdk/account-activity/plugin.wasm
just sdk-smoke       # 在測試用小主機上跑 smoke.json 的每一輪
just sdk-pack        # 打包成商店收的 zip，放在 target/sdk/packages
```

## 插件程式和頁面怎麼說話

1. 頁面接上 App 之後送 `{ "kind": "hello" }`；插件回 `{ "kind": "entries", "entries": [...] }`，新的在前。
2. 之後每有一則變化，插件送 `{ "kind": "entry", "entry": {...} }`。頁面沒開時這則就丟了，下次打開再由 `hello` 補齊。
3. 一則變化是 `{ at, account, name, what, cause?, detail? }`；`what` 是 `running`、`stopped`、`failed`、`starting`、`stopping`、`deleting`、`added`、`removed`。頁面用 `at`、`account`、`what` 認出重複的，同一則只顯示一次。
4. 無法啟動的原因存成代碼 `cause`（`proxy`、`disk`、`virtualization`、`linux`），由頁面用它當下的語言說出來；App 換了語言，舊的變化也跟著換。沒有對應代碼的，`detail` 放 App 給的原文。

## 可以參考的地方

- 先訂閱事件，再讀帳號清單，兩者之間的變化就不會漏掉。事件流結束（插件處理得太慢、跟不上）時，重新訂閱並重讀清單。
- 通知只發給開始執行、停止、無法啟動這三種；其他的只寫記錄、送給頁面。
- 頁面照 App 的外觀顯示：`--cm-` 變數、深淺色、語言、減少動態；在 App 外打開時說明要在 Claude Manager 裡開。
- 「全部」與「無法啟動」在同一頁裡用腳本切換，不換頁，因為 App 不讓頁面換頁。
- 新的變化進來時，頁面用 `aria-live` 讀給螢幕閱讀器。
