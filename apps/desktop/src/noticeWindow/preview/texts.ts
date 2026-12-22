import type { Language } from '@/ipc/types';

// Development only: what Claude, a member and a plugin might have written, in each language.

type Brief =
  | 'ask'
  | 'formats'
  | 'command'
  | 'write'
  | 'plan'
  | 'session'
  | 'merge'
  | 'done'
  | 'signIn'
  | 'quota'
  | 'files'
  | 'hidden';

export interface SampleTexts {
  lab: string;
  lead: string;
  login: string;
  imports: string;
  exports: string;
  speed: string;
  report: string;
  ask: string;
  options: readonly { label: string; description?: string; isRecommended?: boolean }[];
  formats: string;
  pdf: string;
  keepButton: string;
  when: string;
  restore: string;
  done: string;
  plan: string;
  weather: string;
  storm: string;
  rain: string;
  note: string;
  /** On one line, as the daemon words them. */
  briefs: Record<Brief, string>;
}

const zhCN: SampleTexts = {
  lab: '实验室',
  lead: '驾驶员',
  login: '登录页改版',
  imports: '修复导入',
  exports: '导出功能',
  speed: '首页加载速度',
  report: '每周报表',
  ask: '新用户第一次登录，要用哪一种方式？',
  options: [
    { label: '邮箱验证码', description: '不用记密码，收信输入六位数就能进去', isRecommended: true },
    { label: '通行密钥', description: '最安全，但旧手机不支持' },
    { label: '继续用密码' },
  ],
  formats: '导出要先支持哪几种格式？',
  pdf: '排版要多花一天',
  keepButton: '要不要保留旧的导出按钮？',
  when: '什么时候上线？',
  restore: '把测试数据库恢复到昨天的备份，再重跑导入',
  done: '首页现在 0.8 秒打开，原来是 2.4 秒。\n图片改成了按需载入，字体只留用得到的两种。\n要不要把同样的做法用到列表页？',
  plan: '1. 把登录表单拆成两步，先问邮箱\n2. 加上六位验证码，十分钟内有效\n3. 旧的密码登录留在“其他方式”里',
  weather: '天气小帮手',
  storm: '下午有雷阵雨',
  rain: '15:00 到 18:00，出门记得带伞。',
  note: '安装包已经传好，要你在商店后台按一次“提交审核”。',
  briefs: {
    ask: '有问题问你：新用户第一次登录，要用哪一种方式？',
    formats: '有问题问你：导出要先支持哪几种格式？',
    command: '想运行一条命令',
    write: '想改文件',
    plan: '计划写好了，等你审阅',
    session: '想另开一段对话：导出功能',
    merge: '做好了，等你同意合并',
    done: '要不要把同样的做法用到列表页？',
    signIn: '需要重新登录',
    quota: '5 小时额度已用完，20:30 恢复',
    files: '能打开的文件快用完了',
    hidden: '需要你',
  },
};

const zhTW: SampleTexts = {
  lab: '實驗室',
  lead: '駕駛員',
  login: '登入頁改版',
  imports: '修復匯入',
  exports: '匯出功能',
  speed: '首頁載入速度',
  report: '每週報表',
  ask: '新使用者第一次登入，要用哪一種方式？',
  options: [
    { label: '信箱驗證碼', description: '不用記密碼，收信輸入六位數就能進去', isRecommended: true },
    { label: '通行密鑰', description: '最安全，但舊手機不支援' },
    { label: '繼續用密碼' },
  ],
  formats: '匯出要先支援哪幾種格式？',
  pdf: '排版要多花一天',
  keepButton: '要不要保留舊的匯出按鈕？',
  when: '什麼時候上線？',
  restore: '把測試資料庫還原到昨天的備份，再重跑匯入',
  done: '首頁現在 0.8 秒打開，原來是 2.4 秒。\n圖片改成了按需載入，字型只留用得到的兩種。\n要不要把同樣的做法用到列表頁？',
  plan: '1. 把登入表單拆成兩步，先問信箱\n2. 加上六位驗證碼，十分鐘內有效\n3. 舊的密碼登入留在「其他方式」裡',
  weather: '天氣小幫手',
  storm: '下午有雷陣雨',
  rain: '15:00 到 18:00，出門記得帶傘。',
  note: '安裝檔已經傳好，要你在商店後台按一次「送出審核」。',
  briefs: {
    ask: '有問題問你：新使用者第一次登入，要用哪一種方式？',
    formats: '有問題問你：匯出要先支援哪幾種格式？',
    command: '想執行一條指令',
    write: '想改檔案',
    plan: '計畫寫好了，等你審閱',
    session: '想另開一段對話：匯出功能',
    merge: '做好了，等你同意合併',
    done: '要不要把同樣的做法用到列表頁？',
    signIn: '需要重新登入',
    quota: '5 小時額度已用完，20:30 恢復',
    files: '能開的檔案快用完了',
    hidden: '需要你',
  },
};

const ja: SampleTexts = {
  lab: '実験室',
  lead: 'パイロット',
  login: 'ログイン画面の刷新',
  imports: 'インポートの修正',
  exports: '書き出し機能',
  speed: 'トップページの表示速度',
  report: '週次レポート',
  ask: '新しいユーザーの初回ログインには、どの方法を使いますか？',
  options: [
    {
      label: 'メールの認証コード',
      description: 'パスワード不要。届いた 6 桁を入力するだけです',
      isRecommended: true,
    },
    { label: 'パスキー', description: '最も安全ですが、古いスマートフォンでは使えません' },
    { label: 'パスワードのまま' },
  ],
  formats: '書き出しは、まずどの形式に対応しますか？',
  pdf: 'レイアウトにもう 1 日かかります',
  keepButton: '以前の書き出しボタンは残しますか？',
  when: 'いつ公開しますか？',
  restore: 'テスト用データベースを昨日のバックアップに戻し、インポートをやり直します',
  done: 'トップページは 0.8 秒で開くようになりました（以前は 2.4 秒）。\n画像は必要なときに読み込み、フォントは使う 2 種類だけにしました。\n一覧ページにも同じ方法を使いますか？',
  plan: '1. ログインを 2 段階に分け、先にメールを尋ねる\n2. 6 桁の認証コードを追加（有効期限 10 分）\n3. 以前のパスワードは「ほかの方法」に残す',
  weather: 'お天気アシスタント',
  storm: '午後は雷雨です',
  rain: '15:00 から 18:00 まで。傘をお忘れなく。',
  note: 'パッケージのアップロードが済みました。ストアで「審査に提出」を押してください。',
  briefs: {
    ask: '質問があります：新しいユーザーの初回ログインには、どの方法を使いますか？',
    formats: '質問があります：書き出しは、まずどの形式に対応しますか？',
    command: 'コマンドの実行許可を待っています',
    write: 'ファイルの変更許可を待っています',
    plan: 'プランの確認を待っています',
    session: '別の会話を始める許可を待っています：書き出し機能',
    merge: '完成しました。取り込みの承認を待っています',
    done: '一覧ページにも同じ方法を使いますか？',
    signIn: '再サインインが必要です',
    quota: '5 時間の利用枠を使い切りました',
    files: '開けるファイル数が残りわずかです',
    hidden: 'あなたを待っています',
  },
};

const en: SampleTexts = {
  lab: 'Lab',
  lead: 'Pilot',
  login: 'Sign-in page',
  imports: 'Fix the import',
  exports: 'Export',
  speed: 'Home page speed',
  report: 'Weekly report',
  ask: 'How should new people sign in the first time?',
  options: [
    {
      label: 'A code by email',
      description: 'No password to remember: type the six digits from the mail',
      isRecommended: true,
    },
    { label: 'Passkey', description: 'The safest, but older phones can’t use it' },
    { label: 'Keep passwords' },
  ],
  formats: 'Which formats should export support first?',
  pdf: 'The layout takes another day',
  keepButton: 'Keep the old export button?',
  when: 'When should it go live?',
  restore: 'Restores the test database to yesterday’s backup, then runs the import again',
  done: 'The home page opens in 0.8 seconds, down from 2.4.\nPictures load when they are needed, and only two fonts are left.\nDo the same for the list page?',
  plan: '1. Split sign-in in two steps, email first\n2. Add a six-digit code, good for ten minutes\n3. Keep the old password under “Other ways”',
  weather: 'Weather helper',
  storm: 'Thunderstorms this afternoon',
  rain: '3 PM to 6 PM. Take an umbrella.',
  note: 'The package is uploaded. It needs you to press “Submit for review” in the store.',
  briefs: {
    ask: 'has a question: How should new people sign in the first time?',
    formats: 'has a question: Which formats should export support first?',
    command: 'wants to run a command',
    write: 'wants to change files',
    plan: 'has a plan for you to review',
    session: 'wants to start another conversation: Export',
    merge: 'is ready to land, once you agree',
    done: 'Do the same for the list page?',
    signIn: 'needs to sign in again',
    quota: '5-hour limit reached',
    files: 'is almost out of open files',
    hidden: 'needs you',
  },
};

export const TEXTS: Record<Language, SampleTexts> = { 'zh-TW': zhTW, 'zh-CN': zhCN, ja, en };
