# 插件 API

插件能用的方法、事件與型別。這個資料夾（本檔與 `baseline.json` 除外）與 [wit/plugin/](../wit/plugin) 都由 `crates/cm-api-gen` 從 daemon 的方法表產生，不要手改。哪些方法開放、要什麼能力，寫在 `crates/cm-proto`，規則見 [docs/plugins.md](../docs/plugins.md)。

| 檔案 | 內容 |
|---|---|
| `api.json` | 開放的方法與事件，以及它們用到的型別。SDK 與 API 參考都從它產生，插件主機照它在 WIT 的值與 JSON 之間換算 |
| `api-table.md` | 每個方法與事件的分級，含不開放的，給人核對 |
| `../wit/plugin/` | WIT 套件 `claude-manager:plugin@1.0.0`，插件對著它編譯 |
| `baseline.json` | 已經公開的 `api.json`，見〈已公開的只增不減〉 |

## 重新產生

```sh
just gen        # 只有型別改了才需要
just api-gen
just api-check  # 產出過期就失敗
```

- 開放了什麼，要和 `crates/cm-proto/tests/fixtures/plugin_api.txt` 逐項一致；說明裡也只能提插件用得到的方法與事件。`cargo test -p cm-api-gen` 檢查這兩件事。
- `crates/cm-api-gen/overrides.toml`：程式碼裡讀不出來、要由人指定的名稱。對不上任何型別的條目會讓 `api-gen` 失敗。
- `crates/cm-api-gen/wit-static/`：手寫的 WIT，即插件主機自己提供的介面（`events`、`http`、`storage`、`ui`、`log`、`notify`、`clock`）、插件要實作的介面（`lifecycle`、`ui-messages`、`tools`），以及 world `app` 與 `account`。

WIT 以 wasm-tools 1.264.0 核對：

```sh
cargo install wasm-tools --version 1.264.0 --locked --root <資料夾>
<資料夾>/bin/wasm-tools component wit wit/plugin
```

## `api.json` 的格式

`schema` 是格式的版本，`package` 是對應的 WIT 套件。之後的版本可能多出新的鍵，讀的人要略過不認得的。

### 方法

`interfaces` 的每一項對應一個同名的 WIT interface，`functions` 是裡面的函式：

| 鍵 | 內容 |
|---|---|
| `api` | 公開名稱，例如 `accounts.list` |
| `wit` | WIT 裡的函式名稱 |
| `method` | daemon 內部的方法名稱 |
| `scope` | 需要的能力 |
| `access` | `read` 或 `write` |
| `rate` | 頻率群組：`chat.send`、`accounts.control`、`write`、`read` |
| `params` | 參數的型別；`null` 表示沒有參數，否則 WIT 函式有一個叫 `params` 的參數 |
| `result` | 成功時的回傳型別；`null` 表示沒有內容 |
| `docs` | 英文說明 |

每個函式都是 `async func`，回傳 `result<T, api-error>`。`api-error` 的 `code` 固定是那六種；`docs` 裡寫的錯誤代碼（例如 `proxy_in_use`）在 `app-code`，`reason`、`field` 之類的細節在 `params`。

### 事件

`events` 的每一項有 `api`（公開名稱，插件訂閱與收到的都是它）、`event`（daemon 內部的名稱）、`scope`（收聽需要的能力）、`payload`（內容的型別，`null` 表示沒有內容）與 `docs`。WIT 裡所有事件共用一個 record，內容放在 `json`，是 `payload` 這個型別的 JSON 文字。

### 型別

`types` 以公開名稱列出每個型別，也就是 WIT interface `types` 的內容。欄位與列舉的每一項都有 `name`（WIT 的名稱）與 `wire`（JSON 裡的名稱）。

| 寫法 | WIT | JSON |
|---|---|---|
| `"bool"`、`"u32"`、`"f64"` 等 | 同名 | 布林值或數字 |
| `"string"` | `string` | 字串 |
| `"json"` | `string`，內容是 JSON 文字 | 任何 JSON 值 |
| `{"list": T}` | `list<T>` | 陣列 |
| `{"option": T}` | `option<T>` | 沒有值時是 `null`；欄位標了 `"optional": true` 就改成省略這個鍵 |
| `{"map": T}` | `list<tuple<string, T>>` | 物件，鍵由資料決定 |
| `{"ref": "名稱"}` | 同名的型別 | 照 `types` 裡的定義 |

| 定義 | WIT | JSON |
|---|---|---|
| `alias` | `type` | 和它指的型別一樣 |
| `record` | `record` | 物件，鍵是各欄位的 `wire` |
| `enum` | `enum` | 字串，即該項的 `wire` |
| `variant` | `variant` | 依 `tag` 與 `content`，見下表 |

| `tag` | `content` | 有內容的項 | 沒有內容的項 |
|---|---|---|---|
| `"kind"` | 無 | `{"kind": "項的 wire", …內容的欄位}` | `{"kind": "項的 wire"}` |
| `"kind"` | `"value"` | `{"kind": "項的 wire", "value": 內容}` | `{"kind": "項的 wire"}` |
| 無 | 無 | `{"項的 wire": 內容}` | `"項的 wire"` |

從 JSON 讀進來時，`null` 與缺少的鍵都是 `none`，不認得的鍵略過。`optional` 的鍵省略時，意思是沒有值或預設值，照該欄位的 `docs`。

### 之後的版本多了東西時

App 幾乎每次更新都會多出欄位與列舉的值，插件卻是對著當時的 WIT 編譯的。插件主機因此照插件自己帶的型別換算，依名稱對應：

- 插件的 record 沒有的欄位不給它。
- 會出現在回傳值或事件裡的 `enum` 與 `variant` 都有 `unknown` 這一項。插件的型別沒有的值一律換成它，不會讓整個呼叫失敗。所以已公開的這種型別可以加值；沒有 `unknown` 的不能加，`cargo test -p cm-api-gen` 會拿 `baseline.json` 比對。
- `api.json` 裡沒有 `wire` 的 `unknown` 只給插件看，JSON 裡不會出現；插件拿它當參數送出時回 `invalid`。有 `wire` 的是 daemon 自己的值，照常換算。
- 一個 `enum` 只當參數用時沒有這一項，由插件決定要送什麼。

### WIT 裡的名稱

- 全部小寫，字與字之間用 `-`；和 WIT 保留字相同的前面加 `%`，例如 `%list`，那不是名稱的一部分。
- 型別若和同一個 interface 裡的函式同名，在那個 interface 裡改叫 `<名稱>-type`；`api.json` 仍寫原名。
- 方法名稱的第一段若就是 interface 的名稱則省略：`accounts.list` 是 `accounts` 裡的 `list`，`instructions.get` 是 `accounts` 裡的 `instructions-get`。

## 已公開的只增不減

插件對著公開的 API 編譯，裝了就不再重編，所以已經公開的東西不能拿掉或改掉。`baseline.json` 是已經公開的 `api.json`，`cargo test -p cm-api-gen` 拿現在的 API 和它比，不合就失敗：

- 方法還在，所在的 interface、WIT 名稱、能力、讀寫、頻率群組、參數與回傳型別都不變。
- 事件還在，能力與內容的型別不變。
- 型別還在，種類不變；record 的每個欄位、`enum` 與 `variant` 的每一項都還在，名稱、JSON 名稱與型別不變，`variant` 的 JSON 寫法也不變。
- 會出現在參數裡的 record 新加的欄位要可省略，舊插件送出的呼叫才不會被拒。

說明與 daemon 內部的名稱（`method`、`event`）可以改。之後新增的不受影響，直到它也公開。

更新基準：

- 每次發布：`cp api/api.json api/baseline.json`，和發布的版本一起提交。新的基準只會比舊的多，測試先要通過。
- 第一版發布之前，還可以為了改名或改型別更新基準：照常改好、`just api-gen`，再用同一行指令更新，並在提交說明裡寫明原因。
- 第一版發布之後，基準只照上一條在發布時更新：已經公開的不再改。
