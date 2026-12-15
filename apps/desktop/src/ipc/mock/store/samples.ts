import type { PluginKind, PluginSupport, PublisherTier, StoreCategory } from '../../types';
import { EXPORT_GUIDE, RADAR_GUIDE, SNIPPETS_GUIDE } from './descriptions';
import type { Glyph, Hue } from './images';

/** A developer's text in Traditional Chinese and in English; other languages fall back. */
export type Text = readonly [zh: string, en: string];

export interface SamplePublisher {
  name: Text;
  tier: PublisherTier;
  /** Their picture's colour and drawing. */
  avatar?: readonly [Hue, Glyph];
  website?: string;
  support?: string;
  privacy?: string;
}

export const PUBLISHERS = {
  'cm-team': {
    name: ['Claude Manager 團隊', 'Claude Manager team'],
    tier: 'official',
    avatar: ['graphite', 'sparkle'],
    website: 'https://claude-manager.example.com',
    support: 'https://claude-manager.example.com/support',
    privacy: 'https://claude-manager.example.com/privacy',
  },
  'dock-studio': {
    name: ['碼頭工作室', 'Dock Studio'],
    tier: 'partner',
    avatar: ['blue', 'folder'],
    website: 'https://dock-studio.example.com',
  },
  'bridge-tech': { name: ['鏈橋科技', 'Bridge Tech'], tier: 'partner' },
  'mori-lab': { name: ['Mori Lab', 'Mori Lab'], tier: 'regular' },
  islet: { name: ['小島工坊', 'Islet Works'], tier: 'regular' },
  azhe: { name: ['阿哲', 'A-Zhe'], tier: 'regular' },
  linyu: {
    name: ['林語', 'Lin Yu'],
    tier: 'regular',
    support: 'https://linyu.example.com/help',
  },
  nightowl: { name: ['夜貓工程師', 'Night Owl Dev'], tier: 'regular' },
  quietfield: { name: ['靜原設計', 'Quietfield Design'], tier: 'regular' },
} as const satisfies Record<string, SamplePublisher>;

export type PublisherId = keyof typeof PUBLISHERS;

export interface Sample {
  slug: string;
  name: Text;
  summary: Text;
  by: PublisherId;
  kind: PluginKind;
  categories: readonly StoreCategory[];
  /** Its colour and drawing; no drawing means no icon, so the initial stands in. */
  look: readonly [Hue, Glyph | null, 'light'?];
  installs: number;
  /** Average and count; `null` before anyone rated it. */
  rating: readonly [number, number] | null;
  kilobytes: number;
  version: string;
  /** Days since its newest version came out. */
  age: number;
  shots: number;
  sees?: readonly string[];
  does?: readonly string[];
  hosts?: readonly string[];
  why?: Readonly<Record<string, Text>>;
  maintenance?: true;
  /** What the developer says while it's under maintenance. */
  maintenanceNote?: Text;
  /** What each screenshot shows, in order; `null` for one without. */
  captions?: readonly (Text | null)[];
  /** What changed, by version. */
  notes?: Readonly<Record<string, Text>>;
  support?: PluginSupport;
  minApp?: string;
  description?: Text;
}

export const FEATURED = ['quota-radar', 'team-bridge', 'focus-timer', 'mcp-installer'];

export const SAMPLES: readonly Sample[] = [
  {
    slug: 'quota-radar',
    name: ['額度雷達', 'Quota Radar'],
    summary: [
      '一眼看清每個帳號還剩多少額度，快用完前提醒你。',
      'See how much usage every account has left, with a heads-up before it runs out.',
    ],
    by: 'cm-team',
    kind: 'account',
    categories: ['accounts'],
    look: ['teal', 'radar'],
    installs: 32_000,
    rating: [4.8, 1204],
    kilobytes: 2150,
    version: '1.5.0',
    age: 10,
    shots: 5,
    captions: [
      [
        '每個帳號的額度條排在一起，誰快用完一眼就知道。',
        'Every account’s usage side by side, so the one running low stands out.',
      ],
      [
        '一週的用量走勢，看得出哪幾天用得最兇。',
        'A week of usage, showing which days ran heaviest.',
      ],
      null,
      [
        '自己決定剩多少時提醒，每個帳號可以不一樣。',
        'Choose when to get a heads-up, separately for each account.',
      ],
      [
        '請 Claude 讀你的用量，說說可以怎麼省。',
        'Ask Claude to read your usage and suggest how to save.',
      ],
    ],
    notes: {
      '1.5.0': [
        '新增提醒門檻：每個帳號可以自己決定剩多少時提醒。\n深色模式下的額度條與格線更清楚。\n修正帳號名稱太長時被截斷。',
        'New reminder thresholds: choose for each account when to get a heads-up.\nClearer usage bars and grid lines in dark mode.\nLong account names are no longer cut off.',
      ],
      '1.4.4': [
        '支援 Claude Manager 0.1.56 的帳號狀態，停止中的帳號不再顯示 0%。',
        'Supports account states from Claude Manager 0.1.56; stopped accounts no longer show 0%.',
      ],
      '1.4.2': [
        '新增每週用量摘要與「請 Claude 分析用量」。',
        'Adds a weekly usage summary and “Ask Claude about my usage”.',
      ],
    },
    sees: ['accounts.read', 'chat.read'],
    does: ['chat.send', 'notify'],
    hosts: ['usage.example.com'],
    why: {
      'accounts.read': [
        '用來畫出每個帳號的額度條，並推算什麼時候用完。',
        'To draw each account’s usage bar and estimate when it runs out.',
      ],
      'chat.read': [
        '只看標題與時間，找出最花額度的對話。',
        'Only titles and times, to find the costliest conversations.',
      ],
      'chat.send': [
        '只在你按下「請 Claude 分析用量」時。',
        'Only when you press “Ask Claude about usage”.',
      ],
      notify: [
        '額度快用完時提醒你，每個週期最多一次。',
        'When usage runs low, at most once per cycle.',
      ],
      'usage.example.com': [
        '只傳送額度數字，不含對話內容。',
        'Sends usage numbers only, never conversation text.',
      ],
    },
    description: RADAR_GUIDE,
  },
  {
    slug: 'team-bridge',
    name: ['團隊通知橋', 'Team Bridge'],
    summary: [
      '協作任務完成或等你決定時，傳到 Slack、飛書或 Teams。',
      'Sends crew tasks that finish or wait for you to Slack, Feishu or Teams.',
    ],
    by: 'bridge-tech',
    kind: 'app',
    categories: ['collaboration'],
    look: ['purple', 'bell'],
    installs: 9830,
    rating: [4.6, 412],
    kilobytes: 1420,
    version: '2.0.1',
    age: 6,
    shots: 3,
    sees: ['crew.read'],
    does: ['notify'],
    hosts: ['hooks.slack.com', 'open.feishu.cn'],
    why: {
      'crew.read': ['只讀任務的標題與狀態。', 'Task titles and states only.'],
      'hooks.slack.com': ['把通知送到你設定的 Slack 頻道。', 'Posts to the Slack channel you set.'],
    },
  },
  {
    slug: 'focus-timer',
    name: ['專注計時', 'Focus Timer'],
    summary: [
      '為長任務設一段專注時間，到點提醒你回來看看 Claude 做到哪裡。',
      'Set a focus block for long tasks and get a nudge to check on Claude when it ends.',
    ],
    by: 'mori-lab',
    kind: 'app',
    categories: ['productivity'],
    look: ['orange', 'timer'],
    installs: 8400,
    rating: [4.5, 286],
    kilobytes: 610,
    version: '2.1.0',
    age: 21,
    shots: 3,
    does: ['notify'],
  },
  {
    slug: 'prompt-snippets',
    name: ['提示詞片語庫', 'Prompt Snippets'],
    summary: [
      '把常用提示詞存成片語，在對話框輸入 / 就能叫出。',
      'Save prompts you reuse as snippets and call them up with / in the composer.',
    ],
    by: 'islet',
    kind: 'account',
    categories: ['chat', 'productivity'],
    look: ['pink', 'bubble'],
    installs: 74_000,
    rating: [4.9, 3120],
    kilobytes: 930,
    version: '3.0.2',
    age: 34,
    shots: 3,
    sees: ['chat.read'],
    does: ['chat.send'],
    description: SNIPPETS_GUIDE,
  },
  {
    slug: 'chat-export',
    name: ['對話匯出', 'Chat Export'],
    summary: [
      '把對話整理成 Markdown 或 PDF，保留程式碼區塊與圖片。',
      'Turns conversations into Markdown or PDF, code blocks and images included.',
    ],
    by: 'azhe',
    kind: 'app',
    categories: ['data', 'chat'],
    look: ['orange', 'export'],
    installs: 56_000,
    rating: [4.7, 1890],
    kilobytes: 3840,
    version: '2.3.0',
    age: 3,
    shots: 3,
    notes: {
      '2.3.0': [
        '匯出時可以只挑幾則訊息。\nPDF 的程式碼區塊改用等寬字型，長行會自動換行。',
        'Export just the messages you pick.\nCode blocks in PDFs use a monospaced font and wrap long lines.',
      ],
    },
    sees: ['chat.read'],
    does: ['folders'],
    why: { folders: ['把匯出的檔案存到你選的資料夾。', 'Saves exports to the folder you choose.'] },
    description: EXPORT_GUIDE,
  },
  {
    slug: 'mcp-installer',
    name: ['MCP 一鍵安裝', 'MCP Installer'],
    summary: [
      '從精選清單把 MCP 伺服器一鍵裝進帳號，設定與金鑰都幫你填好。',
      'Adds MCP servers from a curated list to an account in one step, settings filled in.',
    ],
    by: 'cm-team',
    kind: 'account',
    categories: ['developer-tools'],
    look: ['blue', 'plug'],
    installs: 27_000,
    rating: [4.7, 905],
    kilobytes: 1220,
    version: '1.1.3',
    age: 15,
    shots: 3,
    sees: ['accounts.read'],
    does: ['mcp', 'settings'],
    hosts: ['registry.example.com'],
  },
  {
    slug: 'git-commit',
    name: ['Git 提交助手', 'Commit Helper'],
    summary: [
      '依照改動寫好提交訊息，支援 Conventional Commits。',
      'Writes commit messages from your changes, Conventional Commits included.',
    ],
    by: 'dock-studio',
    kind: 'account',
    categories: ['developer-tools'],
    look: ['graphite', 'commit'],
    installs: 18_000,
    rating: [4.4, 602],
    kilobytes: 820,
    version: '0.9.4',
    age: 40,
    shots: 3,
    sees: ['chat.read'],
    does: ['chat.send', 'folders'],
  },
  {
    slug: 'translate-polish',
    name: ['翻譯潤稿', 'Translate & Polish'],
    summary: [
      '在對話中選取文字，一鍵翻譯或潤飾成更自然的說法。',
      'Select text in a conversation to translate it or smooth its wording.',
    ],
    by: 'linyu',
    kind: 'account',
    categories: ['chat'],
    look: ['purple', 'globe'],
    installs: 40_000,
    rating: [4.2, 1330],
    kilobytes: 1100,
    version: '1.8.1',
    age: 60,
    shots: 3,
    sees: ['chat.read'],
    does: ['chat.send'],
    hosts: ['api.translate.example.com'],
    maintenance: true,
    maintenanceNote: [
      '正在修正與新版 Claude CLI 的相容問題，暫停安裝；已安裝的照常運作。',
      'Fixing compatibility with the new Claude CLI. Installs are paused; installed copies keep working.',
    ],
  },
  {
    slug: 'proxy-health',
    name: ['代理健康檢查', 'Proxy Health'],
    summary: [
      '定時測試每個代理的延遲與可用性，異常時自動換到備用。',
      'Tests every proxy on a schedule and switches to a backup when one fails.',
    ],
    by: 'cm-team',
    kind: 'app',
    categories: ['network'],
    look: ['blue', 'pulse'],
    installs: 21_000,
    rating: [4.5, 740],
    kilobytes: 700,
    version: '1.1.0',
    age: 28,
    shots: 3,
    sees: ['accounts.read'],
    does: ['proxies', 'notify'],
  },
  {
    slug: 'review-checklist',
    name: ['程式碼審查清單', 'Review Checklist'],
    summary: [
      '每次請 Claude 審查前，自動附上團隊的檢查清單與風格規範。',
      'Adds your team’s checklist and style rules whenever you ask Claude for a review.',
    ],
    by: 'dock-studio',
    kind: 'account',
    categories: ['developer-tools', 'collaboration'],
    look: ['teal', 'checklist'],
    installs: 15_000,
    rating: [4.7, 520],
    kilobytes: 480,
    version: '1.0.2',
    age: 12,
    shots: 0,
    does: ['chat.send'],
  },
  {
    slug: 'weekly-usage',
    name: ['用量週報', 'Weekly Usage'],
    summary: [
      '每週一整理一份各帳號的用量摘要，看出哪個帳號最忙。',
      'A Monday summary of every account’s usage, so you see which one works hardest.',
    ],
    by: 'cm-team',
    kind: 'app',
    categories: ['accounts', 'data'],
    look: ['green', 'chart'],
    installs: 11_000,
    rating: [4.6, 380],
    kilobytes: 900,
    version: '1.2.1',
    age: 18,
    shots: 3,
    sees: ['accounts.read'],
    does: ['notify'],
  },
  {
    slug: 'day-night',
    name: ['日夜主題', 'Day & Night'],
    summary: [
      '依日出日落自動切換淺色與深色。',
      'Switches between light and dark with sunrise and sunset.',
    ],
    by: 'mori-lab',
    kind: 'app',
    categories: ['appearance'],
    look: ['yellow', 'daynight'],
    installs: 6120,
    rating: [4.3, 190],
    kilobytes: 300,
    version: '1.0.5',
    age: 90,
    shots: 3,
    does: ['settings'],
  },
];
