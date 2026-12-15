import type { Language } from '@/gen/proto/Language';

type Sentence = Record<Language, string>;

/** What each ability lets a plugin do, as the install panel and the plugin page say it. */
export const SEES: Record<string, Sentence> = {
  'accounts.read': {
    'zh-TW': '讀取你的帳號、狀態、額度與 Claude 說明檔',
    'zh-CN': '读取你的账号、状态、额度与 Claude 说明文件',
    en: 'Read your accounts, their status and usage, and their Claude instructions',
    ja: 'アカウントとその状態、使用量、Claude への指示を読み取る',
  },
  'chat.read': {
    'zh-TW': '讀取你的對話內容、把對話標為已讀',
    'zh-CN': '读取你的对话内容、把对话标为已读',
    en: 'Read your conversations and mark them as read',
    ja: '会話の内容を読み取り、既読にする',
  },
  'crew.read': {
    'zh-TW': '讀取你的協作專案與任務',
    'zh-CN': '读取你的协作项目与任务',
    en: 'Read your collaboration projects and tasks',
    ja: 'コラボレーションのプロジェクトとタスクを読み取る',
  },
};

export const DOES: Record<string, Sentence> = {
  'accounts.control': {
    'zh-TW': '新增、啟動、停止與調整你的帳號',
    'zh-CN': '新增、启动、停止与调整你的账号',
    en: 'Add, start, stop and change your accounts',
    ja: 'アカウントを追加、起動、停止、変更する',
  },
  'chat.send': {
    'zh-TW': '用你的帳號開 Claude 對話並傳訊息、整理對話；它開的對話只能讀你挑的資料夾',
    'zh-CN': '用你的账号开 Claude 对话并发消息、整理对话；它开的对话只能读你挑的文件夹',
    en: 'Use your accounts to open Claude conversations, message them and organize conversations; the ones it opens can only read the folders you pick',
    ja: 'あなたのアカウントで Claude との会話を開いてメッセージを送り、会話を整理する。開いた会話が読めるのは、あなたが選んだフォルダだけ',
  },
  'crew.write': {
    'zh-TW': '管理你的協作：派工、討論、停止任務；能透過協作成員在你的電腦上執行程式',
    'zh-CN': '管理你的协作：派工、讨论、停止任务；能通过协作成员在你的电脑上执行程序',
    en: 'Manage your collaborations: assign work, join discussions and stop tasks; can run programs on your computer through collaboration members',
    ja: 'コラボレーションを管理する：作業の割り当て、話し合い、タスクの停止。メンバーを通じてあなたのコンピュータでプログラムを実行できる',
  },
  proxies: {
    'zh-TW': '管理代理伺服器',
    'zh-CN': '管理代理服务器',
    en: 'Manage your proxies',
    ja: 'プロキシを管理する',
  },
  folders: {
    'zh-TW': '管理共用資料夾',
    'zh-CN': '管理共享文件夹',
    en: 'Manage your shared folders',
    ja: '共有フォルダを管理する',
  },
  mcp: {
    'zh-TW': '移除 MCP 伺服器',
    'zh-CN': '移除 MCP 服务器',
    en: 'Remove MCP servers',
    ja: 'MCP サーバを削除する',
  },
  ssh: {
    'zh-TW': '管理 SSH 伺服器與連接埠',
    'zh-CN': '管理 SSH 服务器与端口',
    en: 'Manage your SSH servers and ports',
    ja: 'SSH サーバーとポートを管理する',
  },
  browser: {
    'zh-TW': '使用帳號的瀏覽器，並設定它能開啟哪些本機連接埠',
    'zh-CN': '使用账号的浏览器，并设置它能打开哪些本机端口',
    en: 'Use your accounts’ browsers and choose which local ports they can open',
    ja: 'アカウントのブラウザを使い、開けるローカルポートを設定する',
  },
  sharePages: {
    'zh-TW': '管理分享連結',
    'zh-CN': '管理分享链接',
    en: 'Manage your share links',
    ja: '共有リンクを管理する',
  },
  settings: {
    'zh-TW': '讀取與修改 App 設定、查看系統狀態與磁碟用量',
    'zh-CN': '读取与修改 App 设置、查看系统状态与磁盘用量',
    en: 'Read and change the app’s settings, and see system status and disk usage',
    ja: 'アプリの設定を読み取り、変更し、システムの状態とディスク使用量を確認する',
  },
  notify: {
    'zh-TW': '傳送通知給你',
    'zh-CN': '向你发送通知',
    en: 'Send you notifications',
    ja: 'あなたに通知を送る',
  },
};

export function connectSentence(host: string): Sentence {
  return {
    'zh-TW': `連線到：${host}`,
    'zh-CN': `连接到：${host}`,
    en: `Connect to ${host}`,
    ja: `${host} に接続する`,
  };
}
