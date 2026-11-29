// Work's bigger projects for the browser preview, so the 協作 page's map has something to show:
// four more conversations, each handing out a handful of tasks in every state.
import type { TeamJob, TeamJobState } from '../types';
import { workConversation } from './conversationIndex';
import { HOME, ids } from './fixtures';
import { mockSessionId } from './scripts/chatHistory';

const MINUTE = 60_000;
const FOLDER = `${HOME}/Developer/app`;

type Worker = { helper: string; name: string } | { agent: string; name: string };

const RESEARCH: Worker = { helper: ids.research, name: 'Research' };
const PERSONAL: Worker = { helper: ids.personal, name: 'Personal' };
const CODEX: Worker = { agent: 'a1cx', name: 'Codex' };

interface Sample {
  id: string;
  title: string;
  state: TeamJobState;
  worker?: Worker;
  /** Minutes ago it was handed out, and how long it ran. */
  ago: number;
  took?: number;
  patch?: Partial<TeamJob>;
}

const HOME_SPEED = workConversation(5);
const EXPORT_CSV = workConversation(7);
const SETTINGS_STORE = mockSessionId(5);
const CI_CACHE = workConversation(8);

const GOALS: Record<string, Sample[]> = {
  [HOME_SPEED]: [
    {
      id: 'tm101',
      title: '量測首頁的 LCP 與 TTI',
      state: 'working',
      worker: RESEARCH,
      ago: 14,
      patch: { step: 'Bash pnpm lighthouse --preset=desktop', changedFiles: 1 },
    },
    {
      id: 'tm102',
      title: '首頁圖片改成延遲載入',
      state: 'working',
      worker: CODEX,
      ago: 11,
      patch: { step: 'Edit src/home/Hero.tsx', changedFiles: 3 },
    },
    {
      id: 'tm103',
      title: '拆分首頁的 JS bundle',
      state: 'working',
      worker: PERSONAL,
      ago: 9,
      patch: { step: 'Bash pnpm build --analyze', changedFiles: 5 },
    },
    {
      id: 'tm104',
      title: '移除首頁沒用到的 CSS',
      state: 'review',
      worker: RESEARCH,
      ago: 70,
      took: 22,
      patch: { changedFiles: 4 },
    },
    {
      id: 'tm105',
      title: '首頁改用串流渲染',
      state: 'queued',
      ago: 8,
      patch: { dependsOn: ['tm103'], waiting: { reason: 'dependencies', jobs: ['tm103'] } },
    },
    {
      id: 'tm106',
      title: '字型改成自架並子集化',
      state: 'waiting_answer',
      worker: PERSONAL,
      ago: 40,
      took: 12,
      patch: {
        question: {
          id: 'qm106',
          to: 'owner',
          kind: 'decision',
          question: '中文字型子集化後只剩常用 3,500 字，罕用字會改用系統字型。可以接受嗎？',
          options: ['可以', '保留完整字型'],
          askedAt: new Date(0).toISOString(),
        },
      },
    },
    {
      id: 'tm107',
      title: '設定首頁的效能預算',
      state: 'done',
      worker: RESEARCH,
      ago: 300,
      took: 18,
      patch: { summary: '在 CI 加上 LCP 2.5 秒、JS 170 KB 的預算檢查。', changedFiles: 2 },
    },
    {
      id: 'tm108',
      title: '壓縮首頁的 SVG 圖示',
      state: 'done',
      worker: CODEX,
      ago: 260,
      took: 9,
      patch: { summary: '32 個圖示平均小了 41%。', changedFiles: 32 },
    },
    {
      id: 'tm109',
      title: '分析腳本改在閒置時載入',
      state: 'done',
      worker: PERSONAL,
      ago: 200,
      took: 15,
      patch: { summary: '改用 requestIdleCallback 載入分析腳本。', changedFiles: 1 },
    },
    {
      id: 'tm110',
      title: '快取首頁的 API 回應',
      state: 'done',
      worker: RESEARCH,
      ago: 150,
      took: 26,
      patch: { summary: '加上 60 秒的 stale-while-revalidate。', changedFiles: 3 },
    },
  ],
  [EXPORT_CSV]: [
    {
      id: 'tm201',
      title: '匯出 API：分頁串流輸出',
      state: 'working',
      worker: RESEARCH,
      ago: 18,
      patch: { step: 'Edit src/export/stream.ts', changedFiles: 2 },
    },
    {
      id: 'tm202',
      title: '匯出按鈕與進度提示',
      state: 'changes_requested',
      worker: PERSONAL,
      ago: 90,
      took: 30,
      patch: { round: 1, note: '進度條在取消後沒有消失，取消時要清掉。', changedFiles: 3 },
    },
    {
      id: 'tm203',
      title: '十萬筆資料的匯出壓力測試',
      state: 'queued',
      ago: 16,
      patch: { dependsOn: ['tm201'], waiting: { reason: 'dependencies', jobs: ['tm201'] } },
    },
    {
      id: 'tm204',
      title: 'Excel 開啟時的 UTF-8 BOM 相容',
      state: 'failed',
      worker: CODEX,
      ago: 60,
      took: 8,
      patch: {
        note: 'Codex 的用量已達上限，任務沒有做完。等額度恢復後按「再試一次」。',
        noteKind: 'agent_usage_limit',
      },
    },
    {
      id: 'tm205',
      title: '定義匯出的欄位與順序',
      state: 'done',
      worker: RESEARCH,
      ago: 400,
      took: 12,
      patch: { summary: '欄位清單寫進 docs/export.md。', changedFiles: 1 },
    },
    {
      id: 'tm206',
      title: '日期與金額依地區格式化',
      state: 'done',
      worker: PERSONAL,
      ago: 340,
      took: 21,
      patch: { summary: '依使用者的地區設定輸出日期與金額。', changedFiles: 4 },
    },
    {
      id: 'tm207',
      title: '匯出前檢查權限',
      state: 'done',
      worker: CODEX,
      ago: 280,
      took: 14,
      patch: { summary: '沒有檢視權限的欄位不會匯出。', changedFiles: 2 },
    },
    { id: 'tm208', title: '記錄每次匯出', state: 'cancelled', worker: RESEARCH, ago: 250, took: 5 },
  ],
  [SETTINGS_STORE]: [
    {
      id: 'tm301',
      title: 'Split the settings store by section',
      state: 'working',
      worker: CODEX,
      ago: 22,
      patch: { step: 'Edit src/settings/store/appearance.ts', changedFiles: 6 },
    },
    {
      id: 'tm302',
      title: 'Migrate the persisted settings',
      state: 'paused',
      worker: RESEARCH,
      ago: 55,
      took: 20,
      patch: { note: '暫停時正在執行 pnpm test settings，這一步沒有做完。', noteKind: 'paused' },
    },
    {
      id: 'tm303',
      title: 'Remove the legacy settings context',
      state: 'queued',
      ago: 20,
      patch: {
        dependsOn: ['tm301', 'tm302'],
        waiting: { reason: 'dependencies', jobs: ['tm301', 'tm302'] },
      },
    },
    {
      id: 'tm304',
      title: 'Type every settings key',
      state: 'done',
      worker: CODEX,
      ago: 500,
      took: 25,
      patch: { summary: 'Every key now has a type and a default.', changedFiles: 9 },
    },
    {
      id: 'tm305',
      title: 'Write tests for the settings reducer',
      state: 'done',
      worker: PERSONAL,
      ago: 470,
      took: 19,
      patch: { summary: '38 tests cover every action.', changedFiles: 2 },
    },
    {
      id: 'tm306',
      title: 'Document the settings schema',
      state: 'done',
      worker: RESEARCH,
      ago: 430,
      took: 11,
      patch: { summary: 'docs/settings.md lists every section.', changedFiles: 1 },
    },
  ],
  [CI_CACHE]: [
    { id: 'tm401', title: '快取 pnpm store', state: 'starting', worker: PERSONAL, ago: 1 },
    {
      id: 'tm402',
      title: 'Rust 的建置快取改用 sccache',
      state: 'review',
      worker: CODEX,
      ago: 45,
      took: 28,
      patch: { changedFiles: 3 },
    },
    {
      id: 'tm403',
      title: '依分支切開快取的鍵',
      state: 'done',
      worker: RESEARCH,
      ago: 180,
      took: 10,
      patch: { summary: '快取鍵加上分支名稱與 lockfile 雜湊。', changedFiles: 1 },
    },
    {
      id: 'tm404',
      title: '清掉過期的快取',
      state: 'done',
      worker: PERSONAL,
      ago: 160,
      took: 7,
      patch: { summary: '每週清掉 14 天沒用過的快取。', changedFiles: 1 },
    },
  ],
};

const RUNNING: readonly TeamJobState[] = ['starting', 'working', 'pausing'];

/** Work's tasks in four more conversations, numbered later with the rest. */
export function mapSamples(now: number): TeamJob[] {
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  return Object.entries(GOALS).flatMap(([conversation, samples]) =>
    samples.map((sample): TeamJob => {
      const createdAt = at(sample.ago);
      const isRunning = RUNNING.includes(sample.state);
      const endedAt = at(Math.max(0, sample.ago - (sample.took ?? 0)));
      const worker = sample.worker;
      const account = worker?.name.toLowerCase() ?? '';
      const started = worker && sample.state !== 'queued';
      return {
        id: sample.id,
        leader: ids.work,
        number: 0,
        priority: 'normal',
        rank: Date.parse(createdAt) * 1024,
        folder: FOLDER,
        ...(worker && 'helper' in worker ? { helper: worker.helper } : {}),
        ...(worker && 'agent' in worker ? { agent: worker.agent } : {}),
        helperName: worker?.name ?? '',
        title: sample.title,
        state: sample.state,
        branch: started ? `cm/${account}/${sample.id}` : '',
        worktree: started ? `${FOLDER}/.claude/worktrees/cm-${account}-${sample.id}` : '',
        conversation,
        ...(started
          ? {
              session: `0192f7a0-0007-7000-8000-${sample.id.padEnd(12, '0')}`,
              runStartedAt: createdAt,
              ...(isRunning ? {} : { runEndedAt: endedAt }),
              model: 'agent' in worker ? 'gpt-5.5-codex' : 'claude-opus-5-5',
            }
          : {}),
        createdAt,
        updatedAt: isRunning ? at(0.1) : endedAt,
        ...sample.patch,
        ...(sample.patch?.question
          ? { question: { ...sample.patch.question, askedAt: endedAt } }
          : {}),
      };
    }),
  );
}

const STRESS_STATES: readonly TeamJobState[] = [
  'working',
  'queued',
  'review',
  'done',
  'done',
  'changes_requested',
  'queued',
  'done',
];
const MAX_STRESS_GOALS = 120;

/**
 * Development only: `?mapStress=40` in the browser preview adds that many more conversations
 * to Work, five tasks each, to see how the map holds up on a very busy day.
 */
export function stressGoalsFromUrl(): number {
  if (typeof window === 'undefined') return 0;
  const value = Number(new URLSearchParams(window.location.search).get('mapStress'));
  return Number.isInteger(value) && value > 0 ? Math.min(value, MAX_STRESS_GOALS) : 0;
}

export function stressSamples(now: number, goals: number): TeamJob[] {
  return Array.from({ length: goals * 5 }, (_, index): TeamJob => {
    const goal = index % goals;
    const state =
      index < goals ? 'working' : (STRESS_STATES[index % STRESS_STATES.length] ?? 'done');
    const createdAt = new Date(now - (goals * 5 - index) * MINUTE).toISOString();
    const id = `ts${String(index).padStart(4, '0')}`;
    const isRunning = RUNNING.includes(state);
    return {
      id,
      leader: ids.work,
      number: 0,
      priority: 'normal',
      rank: Date.parse(createdAt) * 1024,
      folder: FOLDER,
      helper: goal % 2 === 0 ? ids.research : ids.personal,
      helperName: goal % 2 === 0 ? 'Research' : 'Personal',
      title: `Stress goal ${goal + 1}, task ${Math.floor(index / goals) + 1}`,
      state,
      branch: '',
      worktree: '',
      conversation: `0192f7a0-0009-7000-8000-${String(goal + 1).padStart(12, '0')}`,
      ...(isRunning ? { step: 'Edit src/stress.ts', runStartedAt: createdAt } : {}),
      createdAt,
      updatedAt: createdAt,
    };
  });
}
