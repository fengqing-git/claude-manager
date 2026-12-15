# @claude-manager/plugin（預覽）

> **預覽**：TypeScript SDK 還在試用，介面在 1.0 之前可能會改。插件 API 本身（[api/](../../../api)）已經固定，改的只會是這層包裝。

用 TypeScript 寫 Claude Manager 的插件。插件經 [jco](https://github.com/bytecodealliance/jco) 連同 QuickJS 編成 WASI 0.3 的 WebAssembly component，由 App 執行；插件要做的事都透過這個 SDK 呼叫 App，每個介面要清單（`cm-plugin.json`）列出的權限。

這個套件還沒發佈到 npm，先用路徑引用。完整的範例見 [examples/account-activity](../../examples/account-activity)。

## 開始

`package.json`：

```json
{
  "type": "module",
  "dependencies": { "@claude-manager/plugin": "file:…/sdk/ts/plugin" },
  "devDependencies": { "@bytecodealliance/jco": "1.43.0", "typescript": "7.0.2" }
}
```

`src/main.ts`：

```ts
import { accounts, log, notify, plugin } from "@claude-manager/plugin";

export const { lifecycle, uiMessages } = plugin({
  async start(config) {
    const views = await accounts.list();
    log.info(`${views.length} accounts`);
    await notify.send("Hello", `${views.length} accounts`);
  },
});
```

編譯：

```sh
jco componentize src/main.ts --wit node_modules/@claude-manager/plugin/wit -n app \
  --backend qjs --backend-qjs-stub-wasi -o plugin.wasm
```

- 入口要是 `.ts`，jco 才會把 SDK 一起打包進去；入口是 `.js` 時加 `--bundle`。
- `--backend-qjs-stub-wasi` 不能少：App 不給插件檔案系統、網路、亂數這些 WASI 介面。
- jco 的版本要固定，同一版本編出來的才一樣；這個 SDK 用 1.43.0 試過。
- 上架時由商店從原始碼編譯，清單的 `build.typescript.entry` 寫入口檔。

`tsc --noEmit` 檢查型別；`tsconfig.json` 用 `"moduleResolution": "bundler"`，`"lib": ["ES2022"]`，不要加 DOM。

## 插件的一生

| App 做的事 | 插件這邊 |
|---|---|
| 啟動插件 | 呼叫 `start(config)`。`start` 可以一直執行下去，例如持續跟著事件；兩秒內沒回來，App 就當它已經啟動 |
| 頁面送來訊息 | 呼叫 `onMessage(page, message)`，`message` 已經從 JSON 讀好。`start` 還在執行也一樣 |
| 停止插件（關掉、更新、移除） | 呼叫 `stop()`。這時 `clock.sleep` 與事件的 `next()` 立刻回來，`stopping()` 變成 `true`，`start` 要很快自己結束 |
| `start` 丟出錯誤 | 結束插件，把錯誤寫進插件的記錄，稍後重新啟動 |

`config` 是 App 給的啟動設定：`language`（App 現在的介面語言，如 `zh-TW`，通知就用這個語言寫）、`accounts`（掛在哪些帳號上）、`permissions`、`plugin`、`version`、`kind`；之後版本多給的在 `raw`。

掛在帳號上的插件（清單 `kind` 是 `account`）改用 `accountPlugin({ start, tools: [...] })`，匯出 `lifecycle`、`uiMessages` 與 `tools`，編譯時用 `-n account`。

## 呼叫 App

`accounts`、`chats`、`folders`、`proxies` 等對應 [api/](../../../api) 開放的方法，都回 `Promise`。這一層把 WIT 的值整理成好用的樣子：

- **沒有值一律是 `undefined`**，不管 WIT 裡是 `option` 還是巢狀的 `option`。
- **失敗時丟出 `ApiError`**：`code` 是六種之一（`denied`、`not-found`、`invalid`、`rate-limited`、`unavailable`、`internal`），`appCode` 是 App 自己的代碼（各方法的說明會提到，如 `not_https`），`params` 是代碼裡空出來的值（一般的物件），`retryAfterMs` 是 `rate-limited` 時該等多久。
- 欄位名稱是 camelCase；`enum` 是字串，如 `"running"`；`variant` 是 `{ tag, val }`；64 位元整數是 `bigint`；位元組是 `Uint8Array`。型別在 `types` 底下，如 `types.AccountView`。

App 本身有的限制：

| 介面 | 限制 |
|---|---|
| `notify.send(title, body)` | 標題 100 字、內文 1000 字以內；每分鐘 10 則 |
| `storage` | 每個插件都有，不必列在清單。鍵 1–512 位元組，值 1 MiB；檔案路徑最多 8 段，每段 1–100 個 `A-Z a-z 0-9 . _ -`、不以 `.` 開頭，檔案 10 MiB |
| `log` | 每行 8 KiB，每秒 50 行 |
| `http.fetch` | 只用 `https`、只連清單列出的網域（逐字相同，子網域另外列），憑證一律驗證；轉址只跟到清單列出的網域，其他的 3xx 原樣交回。每分鐘 120 次，每次 60 秒、各 10 MiB |
| `ui.post(page, message)` | 把 `message` 以 JSON 送給插件自己的頁面（清單 `ui.placements` 的 `id`），頁面沒開時就丟掉 |

## 時間、記錄與事件

- **時間**：`clock.now()`、`clock.sleep(ms)`；`clock.timestamp(ms)` 與 `clock.parseTimestamp(text)` 在毫秒與 API 的時間字串（如 `2026-12-12T09:30:00Z`）之間轉換。`Date.now()` 與 `new Date()` 也照常可用，SDK 讓它們讀 App 的時鐘。沒有 `setTimeout` 與 `setInterval`，等待用 `clock.sleep`。
- **記錄**：`log.debug`、`log.info`、`log.warn`、`log.error`，寫進使用者在 App 裡看得到的插件記錄。沒有 `console`，原因見下面。
- **事件**：`events.subscribe(["accounts.status"])` 之後用 `for await` 一則則讀；`event.name` 決定 `event.payload` 的型別。迴圈結束有兩種情況：插件要停止了，或是 App 結束了訂閱（插件處理得太慢、跟不上時）。後者要重新訂閱，並重新讀一次目前的狀態，因為中間的事件不會補送。先訂閱再讀狀態，兩者之間的變化就不會漏掉。

```ts
const subscription = await events.subscribe(["accounts.status"]);
for await (const event of subscription) {
  log.info(`${event.payload.account} is now ${event.payload.status.state.tag}`);
}
```

## 要留意的地方

插件跑在 QuickJS 上，沒有 Node.js，也沒有瀏覽器：

| 能用 | 不能用 |
|---|---|
| JavaScript 的語法與內建物件（`Promise`、`Map`、類別的私有欄位等）、`Math.random`、`queueMicrotask`、`btoa`、`atob` | `fetch`（改用 `http.fetch`）、`setTimeout`、`setInterval`（改用 `clock.sleep`） |
| `Date`：SDK 讓 `Date.now()`、`new Date()` 讀 App 的時鐘 | `console`（改用 `log`）、`TextEncoder`、`TextDecoder`、`URL`、`crypto`、`structuredClone` |

- **程式裡寫到 `console`、`setTimeout`、`process`、`Buffer` 這類 Node.js 的全域名稱，jco 會替插件加上 App 不提供的介面，插件就載入不了。** 測試用小主機會指出來（`imports jco:node/…, which the app does not give plugins`）。`tsconfig.json` 不要加 `DOM` 或 `@types/node`，這些名稱就會在型別檢查時被擋下。npm 套件也一樣，用到它們的就不能打包進插件。
- 這時 jco 還會在 `--wit` 指的資料夾裡改寫 `world.wit`、加上 `deps/`。看到 `Jco added generated WIT import` 的警告，把那兩處改回來。
- QuickJS 會匯入 world 裡的每一個介面，不管插件有沒有用到；這不影響權限，沒列在清單的介面呼叫時回 `denied`。

## 畫面

清單的 `ui.placements` 列出插件的頁面（`ui/` 底下的 HTML），App 把它放在側邊欄、設定、協作右欄、工具列或獨立視窗裡。頁面和插件程式之間的橋由 SDK 的頁面端處理：

```js
const app = await CMPlugin.connect();   // 用打包工具時：import { connect } from "@claude-manager/plugin/ui"
app.onMessage((value) => render(value)); // 插件用 ui.post(page, value) 送來的
await app.send({ kind: "refresh" });     // 交給插件的 onMessage(page, message)
```

- **不用打包工具**：把 `cm-plugin-ui.js` 複製到插件的 `ui/`，在頁面自己的腳本前面載入，它在 `window` 上放 `CMPlugin`。要型別檢查的話，`cm-plugin-ui.d.ts` 是它的型別。
- **用打包工具**：從 `@claude-manager/plugin/ui` 匯入；輸出成一般的腳本或 `type="module"` 的腳本都可以。
- `connect()` 收到 App 的回答時，就把 App 的外觀套到 `<html>`：`--cm-` 開頭的顏色、圓角、間距與字型變數，`color-scheme`、`lang`，以及屬性 `data-cm-theme`、`data-cm-reduced-motion`。外觀改了會再套一次，並呼叫 `onAppearance`。寫 CSS 時給變數預設值，例如 `var(--cm-text, #1d1d1f)`，頁面在 App 外打開時也看得清楚。
- 頁面不在 Claude Manager 裡打開時，`connect()` 最多等 5 秒就丟出 `BridgeError`（`not-connected`）；直接用瀏覽器打開會立刻丟出。頁面要說明「請在 Claude Manager 裡打開」。
- `send` 把值轉成 JSON 送出，等插件收下才回來；值轉不成 JSON（例如函式）時丟出 `TypeError`，送不到時丟出 `BridgeError`，`code` 是 `too-large`（超過 1 MiB，不會送出）、`too-often`（每秒超過 30 則）、`not-running`（插件沒在執行）或 `failed`。插件的回答由插件另外用 `ui.post` 送。插件在頁面打開前送的訊息，App 最多替頁面先存 32 則。
- `fitHeight()` 讓 App 跟著頁面內容調整高度，只在 `settings`（80–1200 px）和 `toolbar`（80–560 px）有用。

App 給的變數（只會增加，不會改名）：

| 變數 | 用途 |
|---|---|
| `--cm-background`、`--cm-card`、`--cm-field`、`--cm-control` | 頁面底色；卡片與分組；輸入框；按鈕等控制項 |
| `--cm-separator`、`--cm-border` | 分隔線、外框線 |
| `--cm-text`、`--cm-text-secondary`、`--cm-text-disabled` | 主要、次要、不能用的文字 |
| `--cm-accent`、`--cm-on-accent`、`--cm-link`、`--cm-focus` | 強調色與其上的文字、連結、焦點外框 |
| `--cm-success`、`--cm-warning`、`--cm-danger` | 成功、警告、危險 |
| `--cm-radius-small`、`--cm-radius-medium`、`--cm-radius-large` | 小標籤；按鈕與輸入框；卡片的圓角 |
| `--cm-space` | 間距基準（4 px），其他間距用它的倍數 |
| `--cm-font`、`--cm-font-mono` | 介面字型、等寬字型 |
| `--cm-font-size-small`、`--cm-font-size-body`、`--cm-font-size-large`、`--cm-font-size-title` | 四級字體大小（中文、日文時稍大） |

頁面是不受信任的內容，App 用沙箱和內容安全政策（CSP）把它關起來：

- **不能換頁**：連結、`location`、表單送出、`#錨點` 連結的跳動都會被擋。要切換畫面，在同一頁裡用腳本切換；重新載入由 App 做。
- **不能開子框**：`iframe`、`frame`、`object`、`embed` 會被拿掉，`document.write` 不能用；沒有 WebRTC。
- **不能連網**：`fetch`、`XMLHttpRequest`、WebSocket 都不行；要資料就請插件程式用 `http.fetch` 拿，再用 `ui.post` 送過來。
- **腳本與樣式只能來自插件自己的檔案**：不能寫行內的 `<script>`，也不能用 `eval`；行內樣式可以。圖片可以用 `data:` 與 `blob:`。
- 頁面的網址會帶一次性的 `?cm-frame=…`，不要讀它，也不要拿它組網址；用相對路徑引用 `ui/` 裡的檔案。
- 頁面沒有自己的來源（opaque origin），讀不到 `localStorage`、Cookie；要保存的東西交給插件程式存在 `storage`。

## 測試

[smoke-host](../../smoke-host) 在本機扮演 App，照情境腳本回答方法、送事件，並核對插件發的通知、寫的記錄與儲存的內容，見 [sdk/README.md](../../README.md)。
