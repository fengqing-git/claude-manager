import type { Text } from './samples';

// Sample descriptions in the Markdown developers write. The export one also carries HTML and
// a picture from the web, which the page must show as plain words and never load.

export const RADAR_GUIDE: Text = [
  `額度雷達會在側邊欄與總覽頁加上一條小小的額度條，不必逐一打開帳號，也知道每個帳號這個週期還剩多少。

它會依照過去 7 天的用量速度，推算這個週期什麼時候用完；剩下 15% 左右時提醒你一次，門檻也可以改成你習慣的數字。

每週一，它會整理一份各帳號的用量摘要。按下 **請 Claude 分析用量**，就會用你選的帳號請 Claude 看看哪些對話最花額度。

### 你會看到

- 側邊欄每個帳號旁的額度條
- 照目前速度推算的用完時間
- 每週一的用量摘要

有問題或建議，歡迎到 [討論區](https://example.com/quota-radar) 告訴我們。`,
  `Quota Radar adds a small usage bar to the sidebar and the overview, so you know how much each account has left this cycle without opening it.

It estimates when the cycle runs out from the last 7 days of use, and reminds you once at about 15% left. You can change the threshold.

Every Monday it sums up each account’s usage. Press **Ask Claude about usage** to have Claude look at which conversations cost the most, with an account you pick.

### What you get

- A usage bar beside each account in the sidebar
- When usage runs out at the current pace
- A usage summary every Monday

Questions or ideas? Tell us in the [forum](https://example.com/quota-radar).`,
];

export const EXPORT_GUIDE: Text = [
  `把任何一段對話匯出成整齊的 Markdown 或 PDF。程式碼區塊會保留語法標示，圖片會一起打包。

## 支援的格式

1. Markdown：適合放進筆記軟體或 Git
2. PDF：適合寄給同事或列印
3. HTML：單一檔案，雙擊就能打開

匯出時可以選擇要不要包含工具呼叫的細節，例如：

\`\`\`
export --format pdf --with-tools
\`\`\`

<script>alert("這段 HTML 不會執行")</script>

![預覽圖](https://example.com/chat-export/preview.png)

> 提示：匯出的檔案只存在你選的資料夾，不會上傳到任何地方。`,
  `Export any conversation as tidy Markdown or PDF. Code blocks keep their highlighting, and pictures are packed along.

## Formats

1. Markdown, for notes apps or Git
2. PDF, to send to a colleague or print
3. HTML, as one file that opens with a double-click

You can choose whether to include the details of tool calls, for example:

\`\`\`
export --format pdf --with-tools
\`\`\`

<script>alert("This HTML never runs")</script>

![Preview](https://example.com/chat-export/preview.png)

> Exports stay in the folder you pick and are never uploaded.`,
];

export const SNIPPETS_GUIDE: Text = [
  `在對話框輸入 \`/\`，就能從片語庫挑出常用的提示詞，不必每次重打。

片語可以帶參數，例如 \`/review {檔案}\` 會在送出前問你要審查哪個檔案。片語庫存在帳號裡，換台電腦登入也還在。

${Array.from(
  { length: 6 },
  (_, index) =>
    `**範例 ${index + 1}**：把「${['整理會議記錄', '寫測試', '解釋錯誤', '翻成英文', '重構函式', '寫提交訊息'][index]}」存成片語，之後輸入 \`/\` 就能叫出。`,
).join('\n\n')}`,
  `Type \`/\` in the composer to pick a saved prompt instead of typing it again.

Snippets can take parameters: \`/review {file}\` asks which file to review before it sends. Snippets live in the account, so they follow you to another computer.

${Array.from(
  { length: 6 },
  (_, index) =>
    `**Example ${index + 1}**: save “${['Tidy meeting notes', 'Write tests', 'Explain this error', 'Translate to English', 'Refactor this function', 'Write a commit message'][index]}” as a snippet, then call it up with \`/\`.`,
).join('\n\n')}`,
];
