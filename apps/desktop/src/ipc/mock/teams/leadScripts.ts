// What 監工 said in the sample goals' main conversations (docs/role-teams.md, 監工主對話), as the
// daemon's chat engine holds them: the person's words, the replies and the `create_tasks` calls
// that handed tasks out, timed to match the board's tasks.
import type { ChatItem, ItemBody } from '@/gen/proto';
import { dispatchPlan } from './dispatchSamples';
import { INTEGRATION_SESSION, integrationIds } from './integrationSamples';
import { LEARNING_SESSION, learningIds } from './learningSamples';
import { goalIds } from './samples';

const MINUTE = 60_000;

export const LEAD_SESSIONS: Readonly<Record<string, string>> = {
  [goalIds.roles]: '0192f7a0-0006-7000-8000-00000000a001',
  [goalIds.scroll]: '0192f7a0-0006-7000-8000-00000000a002',
  [goalIds.signing]: '0192f7a0-0006-7000-8000-00000000a003',
  [goalIds.release]: '0192f7a0-0006-7000-8000-00000000a004',
  [integrationIds.goal]: INTEGRATION_SESSION,
  [learningIds.goal]: LEARNING_SESSION,
};

const said = (text: string): ItemBody => ({ kind: 'user', text, images: [], fromQueue: false });
const answered = (text: string): ItemBody => ({ kind: 'assistant', text, isStreaming: false });
/** A turn's end as the CLI reports it: how long it took and what it wrote. */
const ended = (seconds = 18, output = 640): ItemBody => ({
  kind: 'turnEnd',
  reason: 'done',
  files: [],
  durationMs: seconds * 1000,
  tokens: { input: 2400, output, cacheRead: 48_000, cacheWrite: 1200 },
});

export function handedOut(
  call: string,
  tasks: readonly { title: string; role: string; platform?: string; depends_on?: string[] }[],
  jobs: readonly string[],
): ItemBody {
  return {
    kind: 'tool',
    call,
    name: 'mcp__team__create_tasks',
    category: 'other',
    group: call,
    target: `${tasks.length} tasks`,
    state: 'done',
    isBlocked: false,
    input: { tasks: tasks.map((task) => ({ ...task, task: task.title })) },
    output: JSON.stringify({ jobs: jobs.map((job) => ({ job })) }),
  };
}

type Line = [minutesAgo: number, body: ItemBody];

/** 「桌面版捲動卡頓」 later on, in the preview: 監工 hands work out by kind. */
function dispatchLines(): Line[] {
  return [
    [
      25,
      said('改成無鎖的佇列再量一次，順便比較 Linux 和 Mac 的 GPU 解碼；改完請人審查，也檢查權限。'),
    ],
    [
      24.6,
      answered(
        '好。佇列交給 Codex，量測交給程式設計，審查等佇列改完再開始；效能說明是小事，我自己改。權限檢查要資安審查，但那個角色還沒有成員。',
      ),
    ],
    [24.5, dispatchPlan()],
    [
      23.7,
      answered(
        '資安審查目前沒有人能接，我在對話裡放了一張建議卡，請你決定要不要把 Personal 加進去。效能說明我已經改好了。',
      ),
    ],
    [23.6, ended(22, 520)],
  ];
}

/**
 * 「桌面版多視窗」, a large project: 監工 splits it into two milestones, names each task's
 * folders, and hears that Claude Manager handed out an integration task.
 */
function windowLines(): Line[] {
  const milestone = { windows: '視窗管理', drag: '跨視窗拖放' };
  const tasks = [
    {
      title: '視窗狀態存進資料庫',
      kind: 'backend',
      milestone: milestone.windows,
      areas: ['crates/cm-store'],
    },
    {
      title: '多視窗的 IPC 通道',
      kind: 'frontend',
      engine: 'codex',
      milestone: milestone.windows,
      areas: ['apps/desktop/src/ipc', 'crates/cm-desktop/src/window'],
    },
    {
      title: '視窗選單與快捷鍵',
      kind: 'ui_design',
      risk: 'medium',
      milestone: milestone.windows,
      areas: ['apps/desktop/src/menu'],
    },
    {
      title: '拖放分頁到新視窗',
      kind: 'frontend',
      size: 'large',
      milestone: milestone.drag,
      areas: ['apps/desktop/src/features/dnd'],
      depends_on: ['#2'],
    },
    {
      title: '拖放時的預覽影像',
      kind: 'frontend',
      size: 'small',
      milestone: milestone.drag,
      areas: ['apps/desktop/src/features/dnd/preview'],
      depends_on: ['#2'],
    },
  ];
  const jobs = [
    integrationIds.stored,
    integrationIds.conflicted,
    integrationIds.reviewed,
    integrationIds.escalated,
    integrationIds.locked,
  ];
  const plan: ItemBody = {
    kind: 'tool',
    call: 'toolu_plan_windows',
    name: 'mcp__team__create_tasks',
    category: 'other',
    group: 'toolu_plan_windows',
    target: `${tasks.length} tasks`,
    state: 'done',
    isBlocked: false,
    input: { tasks: tasks.map((task) => ({ ...task, task: task.title })) },
    output: JSON.stringify({ jobs: jobs.map((job) => ({ outcome: 'placed', job })) }),
  };
  return [
    [
      6 * 60,
      said('桌面版要能開多個視窗：視窗狀態存起來、每個視窗有自己的通道，分頁可以拖到新視窗。'),
    ],
    [
      6 * 60 - 0.4,
      answered(
        '這是大專案，我分兩個里程碑：先做「視窗管理」，再做「跨視窗拖放」。每個任務都標好會改的資料夾，改到同一處的不會同時做；驗收過的由 Claude Manager 合進整合分支，最後跑總驗收。',
      ),
    ],
    [6 * 60 - 0.5, plan],
    [6 * 60 - 0.6, ended(26, 880)],
    [
      49,
      said(
        '[Collaboration update] 「多視窗的 IPC 通道」合併時衝突，Claude Manager 派出了整合任務。',
      ),
    ],
    [
      48.6,
      answered(
        'IPC 通道和視窗狀態改到同一個檔案，Claude Manager 已經請 Codex 解衝突；解好會自動合進去，你不用動手。其他任務照常進行。',
      ),
    ],
    [48.5, ended(9, 240)],
  ];
}

/** 「0.1.47 發布前檢查」 later on, in the preview: a call the daemon refused, then the fix. */
/** 「檔案監看跨平台」: work for Linux, for Mac and for both, and the matrix 監工 set for it. */
function watchLines(): Line[] {
  const cells = [
    { platform: 'linux', check: 'lint' },
    { platform: 'mac', check: 'lint' },
    { platform: 'linux', check: 'unit' },
    { platform: 'mac', check: 'unit' },
    { platform: 'mac', check: 'mac-build' },
  ];
  return [
    [
      7 * 60,
      said(
        '檔案監看改用原生 API：Linux 用 inotify、Mac 用 FSEvents。兩邊都要過單元測試，Mac 版也要能建置。',
      ),
    ],
    [
      7 * 60 - 0.5,
      answered(
        '好。Linux 和 Mac 各派一個任務；去重的規則寫一次、兩邊都要過。最後總驗收在 Linux 和 Mac 各跑 lint 與單元測試，Mac 另外建置一次。',
      ),
    ],
    [
      7 * 60 - 0.6,
      handedOut(
        'toolu_plan_watch',
        [
          { title: 'Linux 用 inotify 監看資料夾', role: 'coding', platform: 'linux' },
          { title: 'Mac 用 FSEvents 監看資料夾', role: 'research', platform: 'mac' },
          {
            title: '監看事件去重與合併',
            role: 'research',
            platform: 'linux_and_mac',
            depends_on: ['#1', '#2'],
          },
          {
            title: 'Mac 上的監看整合測試',
            role: 'testing',
            platform: 'mac',
            depends_on: ['#3'],
          },
        ],
        [learningIds.inotify, learningIds.fsevents, learningIds.dedupe, learningIds.macTests],
      ),
    ],
    [
      7 * 60 - 0.7,
      {
        kind: 'tool',
        call: 'toolu_matrix_watch',
        name: 'mcp__team__set_matrix',
        category: 'other',
        group: 'toolu_matrix_watch',
        target: `${cells.length} cells`,
        state: 'done',
        isBlocked: false,
        input: { cells },
        output: JSON.stringify({ cells }),
      },
    ],
    [7 * 60 - 0.8, ended(24, 820)],
    [
      39,
      answered(
        '總驗收在 Mac 的單元測試沒過：一次連續寫入被算成三個事件。Claude Manager 已派出修正任務；Linux 的格子都通過，修好後會再跑一次。',
      ),
    ],
    [38.9, ended()],
  ];
}

function refusedLines(): Line[] {
  const refused: ItemBody = {
    kind: 'tool',
    call: 'toolu_plan_refused',
    name: 'mcp__team__create_tasks',
    category: 'other',
    group: 'toolu_plan_refused',
    target: '2 tasks',
    state: 'error',
    isBlocked: false,
    input: {
      tasks: [
        { title: '更新版本號', task: '更新版本號', kind: 'chores', size: 'small', risk: 'low' },
        { title: '0.1.48 打包（只建置）', task: '打包', kind: 'devops', depends_on: ['#1'] },
      ],
    },
    output: 'task #2 depends on #1, which you should do yourself: do #1 first, then hand out #2',
  };
  return [
    [8 * 60, said('接著準備 0.1.48，一樣只建置。')],
    [8 * 60 - 0.5, refused],
    [8 * 60 - 0.6, answered('版本號是小事，我先自己改好，再把打包派給運維。')],
    [8 * 60 - 0.7, ended()],
  ];
}

function lines(goal: string, withDispatch: boolean): Line[] {
  switch (goal) {
    case goalIds.roles:
      return [
        [
          115,
          said(
            '把協作改成角色團隊：先調研現有做法，再出設計稿，接著實作和測試，最後部署到 Windows 測試機。',
          ),
        ],
        [114.6, answered('好。調研和設計同時開始；設計確認後交給程式設計；測試通過就由運維部署。')],
        [
          114.5,
          handedOut(
            'toolu_plan_roles',
            [
              { title: '調研現有協作與額度處理', role: 'research' },
              { title: '協作頁設計稿與樣稿', role: 'ui_design' },
              { title: '團隊、角色與成員的資料結構', role: 'coding', depends_on: ['#1'] },
              { title: '依角色派工與換人續接', role: 'coding', depends_on: ['#1'] },
              { title: '換人與續接的整合測試', role: 'testing', depends_on: ['#4'] },
              { title: '打包並安裝到 Windows 測試機', role: 'operations', depends_on: ['#5'] },
            ],
            ['trs01', 'tui01', 'tcd02', 'tcd01', 'tts02', 'tops1'],
          ),
        ],
        [114.4, ended()],
        [41, said('[Collaboration update] 「調研現有協作與額度處理」交回了。')],
        [
          40,
          answered(
            'Codex 的調研交回了：現在派工只認帳號、沒有角色；7 天額度用完時只有帳號會換人，本機 Agent 只會等。這兩點已寫進團隊記憶。',
          ),
        ],
        [39.9, ended()],
      ];
    case goalIds.scroll:
      return [
        [300, said('桌面版捲動 2 倍時會卡，找出原因並修好，修完補一個回歸測試。')],
        [
          299.5,
          answered(
            '先讓程式設計改成兩張畫面同時傳，再請測試寫捲動的回歸測試，驗收以 60 fps 為準。',
          ),
        ],
        [
          299.4,
          handedOut(
            'toolu_plan_scroll',
            [
              { title: '桌面版：兩張畫面同時傳', role: 'coding' },
              { title: '桌面版捲動回歸測試', role: 'testing', depends_on: ['#1'] },
            ],
            ['tcd03', 'tts01'],
          ),
        ],
        [299.3, ended()],
        ...(withDispatch ? dispatchLines() : []),
      ];
    case goalIds.release:
      return [
        [30 * 60, said('準備 0.1.47：兩個平台都只建置、簽章，先不要推送。')],
        [30 * 60 - 1, answered('交給運維只建置、簽章；完成後我會把版本號與檔案位置整理給你。')],
        [
          30 * 60 - 1.1,
          handedOut(
            'toolu_plan_release',
            [{ title: '0.1.47 打包（只建置）', role: 'operations' }],
            ['tops2'],
          ),
        ],
        [9 * 60, answered('打包完成：macOS 與 Windows 都建置、簽章好了，沒有推送。')],
        [9 * 60 - 0.1, ended()],
        ...(withDispatch ? refusedLines() : []),
      ];
    case integrationIds.goal:
      return windowLines();
    case learningIds.goal:
      return watchLines();
    default:
      return [];
  }
}

/**
 * The conversation of `goal` as its record holds it now; `withDispatch` adds what 監工 handed
 * out by kind later on, as the preview shows it.
 */
export function leadItems(goal: string, now: number, withDispatch = false): ChatItem[] {
  return lines(goal, withDispatch).map(([minutesAgo, body], index) => ({
    id: `lead-${goal}-${index}`,
    order: index + 1,
    at: new Date(now - minutesAgo * MINUTE).toISOString(),
    body,
  }));
}

/** What 監工 answers a new message with, word by word, in the mock. */
export function leadReply(text: string): string {
  const asked = text.trim().split('\n')[0]?.slice(0, 40) ?? '';
  return `收到「${asked}」。我先看看各角色現在手上的工作，再決定要不要拆成新的任務；有需要你決定的地方會直接問你。`;
}
