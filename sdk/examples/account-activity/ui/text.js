// @ts-check
// What the page says, in the languages of the app.

/** @typedef {"running" | "stopped" | "failed" | "starting" | "stopping" | "deleting" | "added" | "removed"} What */

/** Why an account could not start, of the reasons the plugin and its page have words for. */
/** @typedef {"proxy" | "disk" | "virtualization" | "linux"} Cause */

/**
 * One change, as the plugin posts it. A failure has a cause, or else the app's own words.
 * @typedef {{ at: number, account: string, name: string, what: What, cause?: Cause, detail?: string }} Entry
 */

/**
 * @typedef {object} PageText
 * @property {string} title
 * @property {string} subtitle
 * @property {string} live
 * @property {string} paused
 * @property {string} show
 * @property {string} all
 * @property {string} failed
 * @property {Record<What, string>} change Each with `{name}` where the account's name goes.
 * @property {Record<Cause, string>} causes
 * @property {string} today
 * @property {string} yesterday
 * @property {string} justNow
 * @property {string} loading
 * @property {string} emptyTitle
 * @property {string} emptyBody
 * @property {string} noFailures
 * @property {string} notRunningTitle
 * @property {string} notRunningBody
 * @property {string} retry
 * @property {string} outsideTitle
 * @property {string} outsideBody
 */

/** @type {{ "zh-TW": PageText, "zh-CN": PageText, en: PageText, ja: PageText }} */
const TEXTS = {
  "zh-TW": {
    title: "帳號動態",
    subtitle: "最近的變化，從新到舊",
    live: "即時",
    paused: "已暫停",
    show: "顯示",
    all: "全部",
    failed: "無法啟動",
    change: {
      running: "{name}已開始執行",
      stopped: "{name}已停止",
      failed: "{name}無法啟動",
      starting: "{name}正在啟動",
      stopping: "{name}正在停止",
      deleting: "{name}正在刪除",
      added: "新增了{name}",
      removed: "刪除了{name}",
    },
    causes: {
      proxy: "連不上代理伺服器",
      disk: "磁碟空間不足",
      virtualization: "這台電腦無法使用虛擬化",
      linux: "Linux 沒有啟動",
    },
    today: "今天",
    yesterday: "昨天",
    justNow: "剛剛",
    loading: "載入中…",
    emptyTitle: "還沒有動靜",
    emptyBody: "帳號開始執行、停止或無法啟動時，會即時出現在這裡。",
    noFailures: "最近沒有帳號無法啟動。",
    notRunningTitle: "「帳號動態」沒有在執行",
    notRunningBody: "在 Claude Manager 的插件設定裡打開它，再試一次。",
    retry: "再試一次",
    outsideTitle: "請在 Claude Manager 裡開啟",
    outsideBody: "這一頁是「帳號動態」插件的畫面，要從 Claude Manager 的側邊欄開啟。",
  },
  "zh-CN": {
    title: "账号动态",
    subtitle: "最近的变化，从新到旧",
    live: "实时",
    paused: "已暂停",
    show: "显示",
    all: "全部",
    failed: "无法启动",
    change: {
      running: "{name}已开始运行",
      stopped: "{name}已停止",
      failed: "{name}无法启动",
      starting: "{name}正在启动",
      stopping: "{name}正在停止",
      deleting: "{name}正在删除",
      added: "添加了{name}",
      removed: "删除了{name}",
    },
    causes: {
      proxy: "连不上代理服务器",
      disk: "磁盘空间不足",
      virtualization: "这台电脑无法使用虚拟化",
      linux: "Linux 没有启动",
    },
    today: "今天",
    yesterday: "昨天",
    justNow: "刚刚",
    loading: "加载中…",
    emptyTitle: "还没有动静",
    emptyBody: "账号开始运行、停止或无法启动时，会实时出现在这里。",
    noFailures: "最近没有账号无法启动。",
    notRunningTitle: "“账号动态”没有在运行",
    notRunningBody: "在 Claude Manager 的插件设置里打开它，再试一次。",
    retry: "再试一次",
    outsideTitle: "请在 Claude Manager 里打开",
    outsideBody: "这一页是“账号动态”插件的画面，要从 Claude Manager 的侧边栏打开。",
  },
  en: {
    title: "Account activity",
    subtitle: "Latest changes, newest first",
    live: "Live",
    paused: "Paused",
    show: "Show",
    all: "All",
    failed: "Couldn’t start",
    change: {
      running: "{name} started running",
      stopped: "{name} stopped",
      failed: "{name} couldn’t start",
      starting: "{name} is starting",
      stopping: "{name} is stopping",
      deleting: "{name} is being deleted",
      added: "{name} was added",
      removed: "{name} was removed",
    },
    causes: {
      proxy: "Its proxy can’t be reached",
      disk: "There isn’t enough disk space",
      virtualization: "Virtualization isn’t available on this computer",
      linux: "Linux didn’t start",
    },
    today: "Today",
    yesterday: "Yesterday",
    justNow: "Just now",
    loading: "Loading…",
    emptyTitle: "Nothing yet",
    emptyBody: "When an account starts, stops or can’t start, it shows up here right away.",
    noFailures: "No account has failed to start lately.",
    notRunningTitle: "Account activity isn’t running",
    notRunningBody: "Turn it on in Claude Manager’s plugin settings, then try again.",
    retry: "Try again",
    outsideTitle: "Open this in Claude Manager",
    outsideBody: "This page belongs to the Account activity plugin. Open it from the sidebar of Claude Manager.",
  },
  ja: {
    title: "アカウントの動き",
    subtitle: "最近の変化（新しい順）",
    live: "ライブ",
    paused: "一時停止中",
    show: "表示",
    all: "すべて",
    failed: "起動できなかった",
    change: {
      running: "{name}が実行中になりました",
      stopped: "{name}が停止しました",
      failed: "{name}を起動できませんでした",
      starting: "{name}を起動しています",
      stopping: "{name}を停止しています",
      deleting: "{name}を削除しています",
      added: "{name}が追加されました",
      removed: "{name}が削除されました",
    },
    causes: {
      proxy: "プロキシに接続できません",
      disk: "ディスクの空きが足りません",
      virtualization: "このコンピュータでは仮想化を使えません",
      linux: "Linux が起動しませんでした",
    },
    today: "今日",
    yesterday: "昨日",
    justNow: "たった今",
    loading: "読み込み中…",
    emptyTitle: "まだ何もありません",
    emptyBody: "アカウントが起動・停止したときや起動できなかったときに、ここにすぐ表示されます。",
    noFailures: "最近、起動できなかったアカウントはありません。",
    notRunningTitle: "「アカウントの動き」が実行されていません",
    notRunningBody: "Claude Manager のプラグイン設定でオンにしてから、もう一度お試しください。",
    retry: "再試行",
    outsideTitle: "Claude Manager で開いてください",
    outsideBody: "このページは「アカウントの動き」プラグインの画面です。Claude Manager のサイドバーから開いてください。",
  },
};

/**
 * The page's words for a language tag such as `zh-TW` or `en-US`.
 * @param {string} locale
 * @returns {PageText}
 */
function textFor(locale) {
  const tag = locale.toLowerCase();
  if (tag.startsWith("zh")) {
    return /^zh-(cn|sg|hans)/.test(tag) ? TEXTS["zh-CN"] : TEXTS["zh-TW"];
  }
  return tag.startsWith("ja") ? TEXTS.ja : TEXTS.en;
}
