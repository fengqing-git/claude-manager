// Sample tasks for the mock daemon, one or more in every state, and the reports behind them.
import type {
  AgentOptions,
  DetectedHostAgent,
  HostAgent,
  HostAgentKind,
  TeamJob,
  TeamJobReport,
} from '../types';
import { HOME, ids } from './fixtures';
import { catalogCli } from './teamCatalog';
import { SAMPLE_CONVERSATIONS } from './teamNoticeSamples';
import { teamIds } from './teams/samples';

const MINUTE = 60_000;

export const REPORT = [
  '## 做了什麼',
  '登入表單送出前先檢查 email 格式與密碼長度，錯誤訊息顯示在欄位下方。',
  '',
  '## 改了哪些檔',
  '- `src/login/validate.ts`',
  '- `src/login/LoginForm.tsx`',
  '- `src/login/LoginForm.test.tsx`',
  '',
  '## 驗證',
  '`pnpm test login`：12 passed。',
  '',
  '## 未完成',
  '密碼強度提示還沒做，需要設計確認文案。',
].join('\n');

function worktree(account: string, id: string): string {
  return `${HOME}/Developer/app/.claude/worktrees/cm-${account}-${id}`;
}

/** Work hands tasks to Personal and Research; Client A hands tasks to Work and Research. */
export function sampleJobs(now: number): TeamJob[] {
  return numbered(unnumberedJobs(now));
}

/** Gives every task its number by age per main account, as the daemon does. */
export function numbered(jobs: TeamJob[]): TeamJob[] {
  const byAge = [...jobs].sort((first, second) => first.createdAt.localeCompare(second.createdAt));
  const counts = new Map<string, number>();
  for (const job of byAge) {
    const next = (counts.get(job.leader) ?? 0) + 1;
    counts.set(job.leader, next);
    job.number = next;
  }
  return jobs;
}

function unnumberedJobs(now: number): TeamJob[] {
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  const job = (
    id: string,
    leader: string,
    helper: string,
    account: string,
    patch: Partial<TeamJob> & Pick<TeamJob, 'title' | 'state' | 'createdAt' | 'updatedAt'>,
  ): TeamJob => ({
    id,
    leader,
    // Numbered by age per main account in `numbered`.
    number: 0,
    priority: 'normal',
    rank: Date.parse(patch.createdAt) * 1024,
    folder: `${HOME}/Developer/app`,
    // An agent's task names the agent instead of an account.
    ...(helper.startsWith('agent:') ? { agent: helper.slice(6) } : { helper }),
    helperName: NAMES[helper] ?? helper,
    branch: `cm/${account}/${id}`,
    worktree: worktree(account, id),
    session: `0192f7a0-0005-7000-8000-${id.padEnd(12, '0')}`,
    runStartedAt: patch.createdAt,
    runEndedAt: ['starting', 'working', 'pausing'].includes(patch.state)
      ? undefined
      : patch.updatedAt,
    ...patch,
  });
  return [
    job('tn2w5', ids.clientA, ids.research, 'research', {
      title: '整理客戶 A 的部署腳本',
      state: 'starting',
      session: undefined,
      createdAt: at(0.2),
      updatedAt: at(0.2),
    }),
    job('t7k2a', ids.work, ids.personal, 'personal', {
      title: '修正登入頁的表單驗證',
      state: 'working',
      model: 'claude-sonnet-5-5',
      effort: 'high',
      step: 'Edit src/login/validate.ts',
      changedFiles: 2,
      conversation: SAMPLE_CONVERSATIONS.signIn,
      createdAt: at(4),
      updatedAt: at(0.1),
    }),
    job('tf4l1', ids.clientA, ids.work, 'work', {
      title: '更新客戶 A 的 API 金鑰輪替',
      state: 'failed',
      model: 'claude-opus-5-5',
      effort: 'high',
      note: 'Work 的 Claude Code 沒有登入。請開啟 Work 登入 Claude，再按「再試一次」，任務會接著做，不必重新派工。',
      noteKind: 'signed_out',
      createdAt: at(18),
      updatedAt: at(17),
    }),
    job('t3q9b', ids.work, ids.research, 'research', {
      title: '整理 API 文件',
      state: 'done',
      model: 'claude-opus-5-5',
      effort: 'xhigh',
      summary: '把 `docs/api.md` 依資源重新分段，補上三個缺少的錯誤碼說明。',
      changedFiles: 3,
      conversation: SAMPLE_CONVERSATIONS.docs,
      createdAt: at(40),
      updatedAt: at(22),
    }),
    job('t9m4c', ids.work, ids.personal, 'personal', {
      title: '升級圖表套件',
      state: 'paused',
      model: 'claude-sonnet-5-5',
      effort: 'medium',
      note: '暫停時正在執行 pnpm build，這一步沒有做完；它在這台電腦上開的背景工作也已停止。',
      noteKind: 'paused',
      createdAt: at(130),
      updatedAt: at(118),
    }),
    job('tc8x2', ids.work, ids.research, 'research', {
      title: '試做深色模式的配色',
      state: 'cancelled',
      model: 'claude-sonnet-5-5',
      effort: 'low',
      changedFiles: 1,
      cleaned: true,
      conversation: SAMPLE_CONVERSATIONS.darkMode,
      createdAt: at(300),
      runEndedAt: at(296),
      updatedAt: at(290),
    }),
    job('ta1x7', ids.work, 'agent:a1cx', 'codex', {
      title: '把 API 客戶端改成自動重試',
      state: 'working',
      model: 'gpt-5.5-codex',
      step: 'Bash pnpm vitest run src/api',
      changedFiles: 4,
      conversation: SAMPLE_CONVERSATIONS.signIn,
      createdAt: at(6),
      updatedAt: at(0.1),
    }),
    job('ta2d4', ids.clientA, 'agent:a1cx', 'codex', {
      title: '補齊部署腳本的錯誤訊息',
      state: 'done',
      // Codex does not report its model; only the effort it was given is known.
      effort: 'high',
      session: '0199a7c2-5f1e-7c3a-9d2b-4e6f8a1b2c3d',
      summary: '部署腳本的每個失敗步驟都附上原因與下一步建議。',
      changedFiles: 2,
      conversation: SAMPLE_CONVERSATIONS.signIn,
      createdAt: at(70),
      updatedAt: at(52),
    }),
    job('tl0ng', ids.work, ids.research, 'research', {
      title: '重新整理整個專案的設定檔結構，合併重複的環境變數並替每一個欄位補上說明與預設值',
      state: 'done',
      model: 'claude-opus-5-5',
      effort: 'high',
      summary:
        '## 做了什麼\n1. **sleep on the Mac:** 把 `sleep 45` 換成 `sleep 5`，測試快很多。\n2. 合併了 `.env` 與 `.env.local`。',
      changedFiles: 14,
      createdAt: at(200),
      runEndedAt: at(67),
      updatedAt: at(66),
    }),
    job('tq5s1', ids.clientA, 'agent:a3ai', 'aider', {
      title: '補測試',
      state: 'working',
      step: 'mcp__host__run pnpm test --filter api',
      createdAt: at(5 / 60),
      updatedAt: at(1 / 60),
    }),
    job('ta3f9', ids.work, 'agent:a2cl', 'claude-local', {
      title: '整理首頁的無障礙標籤',
      state: 'failed',
      note: '這台電腦找不到 claude 程式，任務沒有開始。到「協作對象」檢查 Claude Code（本機）的程式路徑。',
      noteKind: 'agent_did_not_start',
      createdAt: at(25),
      updatedAt: at(24),
    }),
  ];
}

/**
 * A longer history for the browser preview: more tasks in every state, long titles and names.
 * Tests keep to `sampleJobs`.
 */
export function sampleHistory(now: number): TeamJob[] {
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  const base = sampleJobs(now)[0] as TeamJob;
  const job = (
    id: string,
    leader: string,
    helper: string,
    account: string,
    patch: Partial<TeamJob> & Pick<TeamJob, 'title' | 'state' | 'createdAt' | 'updatedAt'>,
  ): TeamJob => ({
    ...base,
    id,
    leader,
    rank: Date.parse(patch.createdAt) * 1024,
    helper: helper.startsWith('agent:') ? undefined : helper,
    agent: helper.startsWith('agent:') ? helper.slice(6) : undefined,
    helperName: NAMES[helper] ?? helper,
    branch: `cm/${account}/${id}`,
    worktree: worktree(account, id),
    session: `0192f7a0-0005-7000-8000-${id.padEnd(12, '0')}`,
    note: undefined,
    runStartedAt: patch.createdAt,
    runEndedAt: ['starting', 'working', 'pausing'].includes(patch.state)
      ? undefined
      : patch.updatedAt,
    ...patch,
  });
  const done = (
    id: string,
    leader: string,
    helper: string,
    account: string,
    title: string,
    minutesAgo: number,
    took: number,
    summary: string,
    changedFiles: number,
  ) =>
    job(id, leader, helper, account, {
      title,
      state: 'done',
      model: helper.startsWith('agent:') ? 'gpt-5.5-codex' : 'claude-opus-5-5',
      effort: helper.startsWith('agent:') ? undefined : 'high',
      summary,
      changedFiles,
      createdAt: at(minutesAgo + took),
      updatedAt: at(minutesAgo),
    });
  return [
    job('tg0s5', ids.work, 'agent:a4gs', 'goose', {
      title: '整理 README 的安裝步驟',
      state: 'working',
      session: undefined,
      step: 'README 還在用 yarn，但專案已經換成 pnpm，而且少了資料庫遷移這一步。我照實際順序重寫安裝段落。',
      createdAt: at(1.5),
      updatedAt: at(0.1),
    }),
    job('th01', ids.clientA, 'agent:a3ai', 'aider', {
      title: '把整個 monorepo 的 ESLint 設定遷移到 Biome，並逐一修正新規則抓到的問題',
      state: 'working',
      step: 'Edit packages/web/src/components/DataTable/DataTable.tsx',
      changedFiles: 23,
      createdAt: at(41),
      updatedAt: at(0.2),
    }),
    job('th02', ids.work, ids.research, 'research', {
      title: '產生 OpenAPI 用戶端',
      state: 'pausing',
      model: 'claude-sonnet-5-5',
      effort: 'medium',
      step: 'Bash pnpm openapi-generator generate',
      createdAt: at(12),
      updatedAt: at(0.5),
    }),
    job('th03', ids.work, 'agent:a1cx', 'codex', {
      title: '整理 CI 快取，讓相依套件只在 lockfile 改變時重新安裝',
      state: 'paused',
      model: 'gpt-5.5-codex',
      note: '暫停時正在執行 pnpm install；它在這台電腦上開的背景工作也已停止。',
      noteKind: 'paused',
      changedFiles: 2,
      createdAt: at(95),
      updatedAt: at(80),
    }),
    job('th04', ids.clientA, ids.research, 'research', {
      title: '把報表匯出改成串流，避免大檔案一次載入記憶體',
      state: 'failed',
      model: 'claude-opus-5-5',
      effort: 'high',
      note: 'Claude Code 回報錯誤：No space left on device',
      noteKind: 'reported_error',
      changedFiles: 5,
      createdAt: at(160),
      updatedAt: at(141),
    }),
    job('th05', ids.work, ids.personal, 'personal', {
      title: '修正時區轉換的邊界情況',
      state: 'failed',
      cleaned: true,
      note: '執行超過 60 分鐘的上限，已經停止。可以用追問在同一段對話繼續。',
      noteKind: 'timed_out',
      createdAt: at(1500),
      updatedAt: at(1440),
    }),
    {
      ...done(
        'th06',
        ids.work,
        ids.personal,
        'personal',
        '為設定頁加上鍵盤快速鍵說明',
        150,
        18,
        '## 做了什麼\n在設定頁右上角加入「鍵盤快速鍵」按鈕，按 `?` 也能開啟。\n\n## 驗證\n`pnpm test settings`：通過。',
        4,
      ),
      // From before teams: 「Claude Manager 開發」's 舊紀錄, with the two of the work orders.
      place: { team: teamIds.app, isLegacy: true },
    },
    done(
      'th07',
      ids.clientA,
      'agent:a1cx',
      'codex',
      '把付款回呼的簽章驗證抽成共用模組',
      210,
      25,
      '抽出 `verifySignature()`，三個金流的回呼都改用它，並補上重放攻擊的測試。',
      6,
    ),
    done(
      'th08',
      ids.work,
      ids.research,
      'research',
      '調查首頁在 Safari 上捲動卡頓的原因，整理成可以直接動手的修正清單',
      320,
      55,
      '**結論：** 卡頓來自固定背景與大量 `backdrop-filter` 疊加。修正清單見報告。',
      0,
    ),
    done(
      'th09',
      ids.clientA,
      ids.work,
      'work',
      '更新相依套件的安全性修補',
      600,
      14,
      '升級 6 個有已知漏洞的套件，沒有破壞性變更。',
      2,
    ),
    done(
      'th10',
      ids.work,
      'agent:a3ai',
      'aider',
      '把舊的 class 元件改寫成函式元件',
      1500,
      70,
      '改寫 12 個元件，行為不變；快照測試全部通過。',
      12,
    ),
    done(
      'th11',
      ids.clientA,
      ids.research,
      'research',
      '整理客戶回報的問題，依嚴重程度分類',
      2900,
      30,
      '整理出 31 筆回報：4 筆嚴重、11 筆一般、16 筆建議。',
      1,
    ),
    job('th12', ids.work, ids.personal, 'personal', {
      title: '試做新的導覽列動畫',
      state: 'cancelled',
      changedFiles: 3,
      createdAt: at(400),
      updatedAt: at(390),
    }),
    job('th13', ids.clientA, 'agent:a1cx', 'codex', {
      title: '把圖片改成 AVIF 格式',
      state: 'cancelled',
      cleaned: true,
      changedFiles: 0,
      createdAt: at(4400),
      updatedAt: at(4380),
    }),
  ];
}

const NAMES: Readonly<Record<string, string>> = {
  [ids.work]: 'Work',
  [ids.personal]: 'Personal',
  [ids.clientA]: 'Client A',
  [ids.research]: 'Research',
  'agent:a1cx': 'Codex',
  'agent:a2cl': 'Claude Code（本機）',
  'agent:a3ai': '本機 Aider（長上下文實驗設定，比較慢但比較仔細）',
  'agent:a4gs': 'Goose',
  'agent:a5gm': 'Gemini',
};

/**
 * The agents on this computer: Codex ready to work, Claude Code with its program missing, a
 * custom Aider, Goose from the catalog, and Gemini.
 */
export function sampleAgents(): HostAgent[] {
  return [
    {
      id: 'a1cx',
      name: 'Codex',
      kind: 'codex',
      program: `${HOME}/.local/bin/codex`,
      args: [],
      model: 'gpt-5.5-codex',
      effort: 'high',
      concurrency: 2,
      version: 'codex-cli 0.98.0',
    },
    {
      id: 'a2cl',
      name: 'Claude Code（本機）',
      kind: 'claude_code',
      program: '/usr/local/bin/claude',
      args: [],
      model: 'opus',
      concurrency: 1,
      problem: '找不到 /usr/local/bin/claude：程式可能被移走或還沒安裝。',
    },
    {
      id: 'a3ai',
      name: '本機 Aider（長上下文實驗設定，比較慢但比較仔細）',
      kind: 'custom',
      program: `${HOME}/.local/share/pipx/venvs/aider-chat/bin/aider`,
      args: ['--yes-always', '--no-auto-commits'],
      concurrency: 1,
      version: 'aider 0.86.1',
    },
    {
      id: 'a4gs',
      name: 'Goose',
      kind: 'cli',
      cli: catalogCli('goose'),
      program: '/opt/homebrew/bin/goose',
      args: [],
      concurrency: 1,
      version: '1.52.0',
    },
    {
      id: 'a5gm',
      name: 'Gemini',
      kind: 'gemini',
      program: '/opt/homebrew/bin/gemini',
      args: [],
      model: 'gemini-3.8-flash-high',
      concurrency: 2,
      version: '0.21.0',
    },
  ];
}

/** What `team.detectAgents` finds on PATH: the adapters' programs, then catalog CLIs. */
export function sampleDetected(): DetectedHostAgent[] {
  const cli = (id: string, program: string, version: string): DetectedHostAgent => ({
    kind: 'cli',
    cli: catalogCli(id),
    program,
    version,
  });
  return [
    { kind: 'codex', program: `${HOME}/.local/bin/codex`, version: 'codex-cli 0.98.0' },
    {
      kind: 'claude_code',
      program: `${HOME}/.claude/local/claude`,
      version: '2.1.318 (Claude Code)',
    },
    { kind: 'gemini', program: '/opt/homebrew/bin/gemini', version: '0.21.0' },
    { kind: 'antigravity', program: `${HOME}/.local/bin/agy`, version: '1.5.8' },
    cli('deepseek-harness', `${HOME}/.local/bin/dsh`, '0.2.2-rc.1'),
    cli('goose', '/opt/homebrew/bin/goose', '1.52.0'),
    cli('hermes', `${HOME}/.local/bin/hermes`, 'Hermes Agent v0.22.2 (2026.9.24) · stable'),
    cli('opencode', '/opt/homebrew/bin/opencode', '1.18.30'),
    cli('pi', `${HOME}/.local/bin/pi`, '1.5.0'),
  ];
}

/** What `team.report` hands back for a sample task. */
export function sampleReport(job: TeamJob): TeamJobReport {
  const finished = job.state === 'done' || job.state === 'failed';
  const files =
    job.changedFiles === undefined || job.changedFiles === 0
      ? []
      : [
          { path: 'src/login/validate.ts', added: 42, removed: 6 },
          { path: 'src/login/LoginForm.tsx', added: 18, removed: 9 },
          { path: 'src/login/LoginForm.test.tsx', added: 61, removed: 0 },
          { path: 'public/login-hero.png' },
        ].slice(0, Math.min(4, job.changedFiles));
  return {
    job: job.id,
    report: finished ? (job.state === 'done' ? REPORT : (job.note ?? '')) : '',
    diffStat:
      files.length > 0 ? ` ${files.length} files changed, 121 insertions(+), 15 deletions(-)` : '',
    commits:
      files.length > 0 ? ['a1b2c3d Validate the sign-in form', 'e4f5a6b Show field errors'] : [],
    uncommitted: job.id === 't3q9b' ? [' M docs/api.md'] : [],
    files,
  };
}

const CODEX_MODELS: AgentOptions['models'] = [
  {
    id: 'gpt-5.5-codex',
    label: 'GPT-5.5-Codex',
    description: 'Optimized for coding tasks with many tools.',
    efforts: ['low', 'medium', 'high', 'xhigh'],
    defaultEffort: 'medium',
    isDefault: true,
  },
  {
    id: 'gpt-5.5',
    label: 'GPT-5.5',
    description: 'Broad world knowledge with strong general reasoning.',
    efforts: ['minimal', 'low', 'medium', 'high', 'xhigh', 'ultra'],
    defaultEffort: 'medium',
    isDefault: false,
  },
  {
    id: 'gpt-5.5-codex-mini',
    label: 'GPT-5.5-Codex-Mini',
    description: 'Cheaper, faster, less capable.',
    efforts: ['medium', 'high'],
    defaultEffort: 'medium',
    isDefault: false,
  },
];

const AGY_EFFORTS = ['low', 'medium', 'high', 'xhigh', 'max'];

/** As `agy models` lists them; every model takes the efforts `--effort` names. */
const AGY_MODELS: AgentOptions['models'] = (
  [
    ['gemini-3.8-flash-high', 'Gemini 3.8 Flash (High)'],
    ['gemini-3.8-flash-low', 'Gemini 3.8 Flash (Low)'],
    ['claude-sonnet-4-6', 'Claude Sonnet 4.6 (Thinking)'],
    ['claude-opus-4-6-thinking', 'Claude Opus 4.6 (Thinking)'],
  ] as const
).map(([id, label]) => ({ id, label, efforts: AGY_EFFORTS, isDefault: false }));

const CLAUDE_MODELS: AgentOptions['models'] = [
  {
    id: 'default',
    label: 'Default',
    description: 'Opus 5.5, or Sonnet 5.5 when the plan’s limit is near',
    efforts: ['low', 'medium', 'high', 'xhigh', 'max'],
    defaultEffort: 'high',
    isDefault: true,
  },
  {
    id: 'opus',
    label: 'Opus',
    description: 'Opus 5.5 for the hardest work',
    efforts: ['low', 'medium', 'high', 'xhigh', 'max'],
    defaultEffort: 'high',
    isDefault: false,
  },
  {
    id: 'sonnet',
    label: 'Sonnet',
    description: 'Sonnet 5.5 for everyday tasks',
    efforts: ['low', 'medium', 'high', 'xhigh', 'max'],
    defaultEffort: 'medium',
    isDefault: false,
  },
  {
    id: 'haiku',
    label: 'Haiku',
    description: 'Haiku 5 for quick answers',
    efforts: [],
    isDefault: false,
  },
];

/** What `team.agentOptions` reads from a sample program; a missing one cannot be asked. */
export function sampleAgentOptions(kind: HostAgentKind, program: string): AgentOptions {
  if (program === '/usr/local/bin/claude' || program.includes('missing')) {
    return { models: [], problem: `無法啟動 ${program}：找不到這個檔案。` };
  }
  if (kind === 'codex') return { models: structuredClone(CODEX_MODELS) };
  if (kind === 'claude_code') return { models: structuredClone(CLAUDE_MODELS) };
  if (kind === 'antigravity') return { models: structuredClone(AGY_MODELS) };
  return { models: [] };
}
