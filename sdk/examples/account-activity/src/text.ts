import type { types } from "@claude-manager/plugin";
import type { Cause, Entry } from "./history";

type Language = "zh-TW" | "zh-CN" | "en" | "ja";

const NAMES: Record<Language, string> = {
  "zh-TW": "帳號動態",
  "zh-CN": "账号动态",
  en: "Account activity",
  ja: "アカウントの動き",
};

const CHANGES: Record<Language, Record<Entry["what"], string>> = {
  "zh-TW": {
    running: "{name}已開始執行",
    stopped: "{name}已停止",
    failed: "{name}無法啟動：{reason}",
    starting: "{name}正在啟動",
    stopping: "{name}正在停止",
    deleting: "{name}正在刪除",
    added: "新增了帳號{name}",
    removed: "刪除了帳號{name}",
  },
  "zh-CN": {
    running: "{name}已开始运行",
    stopped: "{name}已停止",
    failed: "{name}无法启动：{reason}",
    starting: "{name}正在启动",
    stopping: "{name}正在停止",
    deleting: "{name}正在删除",
    added: "添加了账号{name}",
    removed: "删除了账号{name}",
  },
  en: {
    running: "{name} is running",
    stopped: "{name} has stopped",
    failed: "{name} couldn’t start: {reason}",
    starting: "{name} is starting",
    stopping: "{name} is stopping",
    deleting: "{name} is being deleted",
    added: "{name} was added",
    removed: "{name} was removed",
  },
  ja: {
    running: "{name}が実行中になりました",
    stopped: "{name}が停止しました",
    failed: "{name}を起動できませんでした：{reason}",
    starting: "{name}を起動しています",
    stopping: "{name}を停止しています",
    deleting: "{name}を削除しています",
    added: "{name}が追加されました",
    removed: "{name}が削除されました",
  },
};

const REASONS: Record<Language, Record<Cause, string>> = {
  "zh-TW": { proxy: "連不上代理伺服器", disk: "磁碟空間不足", virtualization: "這台電腦無法使用虛擬化", linux: "Linux 沒有啟動" },
  "zh-CN": { proxy: "连不上代理服务器", disk: "磁盘空间不足", virtualization: "这台电脑无法使用虚拟化", linux: "Linux 没有启动" },
  en: {
    proxy: "its proxy can’t be reached",
    disk: "there isn’t enough disk space",
    virtualization: "virtualization isn’t available on this computer",
    linux: "Linux didn’t start",
  },
  ja: {
    proxy: "プロキシに接続できません",
    disk: "ディスクの空きが足りません",
    virtualization: "このコンピュータでは仮想化を使えません",
    linux: "Linux が起動しませんでした",
  },
};

const STARTED: Record<Language, string> = {
  "zh-TW": "開始留意帳號的變化。",
  "zh-CN": "开始留意账号的变化。",
  en: "Following the accounts.",
  ja: "アカウントの動きを見ています。",
};

/** What the plugin says, in the language the app showed when it started. */
export class Text {
  readonly #language: Language;

  constructor(language: string) {
    this.#language = language in NAMES ? (language as Language) : language.startsWith("zh") ? "zh-TW" : "en";
  }

  /** The plugin's name, as the title of its notifications. */
  get name(): string {
    return NAMES[this.#language];
  }

  get started(): string {
    return STARTED[this.#language];
  }

  change(entry: Entry): string {
    const reason = entry.cause === undefined ? (entry.detail ?? "") : REASONS[this.#language][entry.cause];
    return CHANGES[this.#language][entry.what].replace("{name}", entry.name).replace("{reason}", reason);
  }
}

/** Why an account could not start: a cause for the commonest reasons, else the app's own words. */
export function reasonOf(failure: types.Failure): { cause: Cause } | { detail: string } {
  switch (failure.code) {
    case "proxy-unreachable":
    case "proxy-timeout":
    case "proxy-rejected":
    case "proxy-auth-failed":
    case "proxy-core-failed":
      return { cause: "proxy" };
    case "not-enough-disk":
      return { cause: "disk" };
    case "virtualization-unavailable":
      return { cause: "virtualization" };
    case "vm-start-failed":
    case "vm-crashed":
    case "guest-unreachable":
      return { cause: "linux" };
    default:
      return { detail: failure.message };
  }
}
