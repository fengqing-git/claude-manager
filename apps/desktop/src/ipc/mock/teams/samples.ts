// Role-based teams as the mockups show them (docs/role-teams.md): 「Claude Manager 開發」 with
// its twelve roles and members, the teams Work's and Client A's old 協作 became, the goals of
// the main conversation, the role tasks on the board, the activity feed and a handoff pack.
import { DEFAULT_POLICY, PRESET_KINDS } from '@/features/teams/dispatch/defaults';
import type {
  InstanceId,
  Team,
  TeamActivity,
  TeamGoal,
  TeamHandoffView,
  TeamJob,
  TeamMember,
  TeamMemberName,
  TeamMemory,
  TeamRelated,
  TeamRole,
  TeamRolePreset,
  TeamWorkerState,
  TeamWorkerView,
} from '../../types';
import { HOME, ids } from '../fixtures';

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

export const teamIds = {
  app: 'g1cmdv',
  work: 'gwrk01',
  clientA: 'gcla01',
} as const;

export const goalIds = {
  roles: 'o1role',
  scroll: 'o2scrl',
  signing: 'o3sign',
  release: 'o4rels',
} as const;

const FOLDER = `${HOME}/Developer/claude-manager`;

const NAMES: Readonly<Record<string, string>> = {
  [ids.work]: 'Work',
  [ids.personal]: 'Personal',
  [ids.clientA]: 'Client A',
  [ids.research]: 'Research',
  a1cx: 'Codex',
  a2cl: 'Claude Code（本機）',
  a3ai: '本機 Aider（長上下文實驗設定，比較慢但比較仔細）',
  a4gs: 'Goose',
  a5gm: 'Gemini',
};

export function account(id: InstanceId): TeamMemberName {
  return { worker: { account: id }, name: NAMES[id] ?? id };
}

export function agent(id: string): TeamMemberName {
  return { worker: { agent: id }, name: NAMES[id] ?? id };
}

function member(who: TeamMemberName, concurrency: number): TeamMember {
  return { ...who, concurrency, running: 0 };
}

const PRESETS: readonly TeamRolePreset[] = [
  'lead',
  'research',
  'product',
  'architecture',
  'ui_design',
  'coding',
  'code_review',
  'testing',
  'debugging',
  'acceptance',
  'operations',
  'docs',
];

const AVATARS: Readonly<Record<TeamRolePreset, TeamRole['avatar']>> = {
  lead: { kind: 'icon', icon: 'lead', color: 'amber' },
  research: { kind: 'icon', icon: 'research', color: 'teal' },
  product: { kind: 'icon', icon: 'product', color: 'violet' },
  architecture: { kind: 'icon', icon: 'architecture', color: 'indigo' },
  ui_design: { kind: 'icon', icon: 'design', color: 'pink' },
  coding: { kind: 'icon', icon: 'code', color: 'blue' },
  code_review: { kind: 'icon', icon: 'review', color: 'orange' },
  testing: { kind: 'icon', icon: 'test', color: 'green' },
  debugging: { kind: 'icon', icon: 'debug', color: 'red' },
  acceptance: { kind: 'icon', icon: 'acceptance', color: 'teal' },
  operations: { kind: 'icon', icon: 'operations', color: 'slate' },
  docs: { kind: 'icon', icon: 'docs', color: 'violet' },
};

/** A preset role's own avatar, as a new role of it gets. */
export function presetAvatar(preset: TeamRolePreset): TeamRole['avatar'] {
  return AVATARS[preset];
}

/**
 * The preset roles, in their order, with these members and their preset's kinds; the rest
 * start empty.
 */
function presetRoles(members: Partial<Record<TeamRolePreset, TeamMember[]>>): TeamRole[] {
  return PRESETS.map((preset) => ({
    id: preset,
    preset,
    avatar: AVATARS[preset],
    rules: {},
    ...(PRESET_KINDS[preset].length > 0 ? { kinds: [...PRESET_KINDS[preset]] } : {}),
    members: members[preset] ?? [],
  }));
}

/** 「Claude Manager 開發」 plus the two teams old 協作 settings became. */
export function sampleTeams(now: number): Team[] {
  const at = (daysAgo: number) => new Date(now - daysAgo * DAY).toISOString();
  const app = presetRoles({
    lead: [member(account(ids.personal), 2), member(account(ids.research), 1)],
    research: [member(agent('a1cx'), 1)],
    ui_design: [member(account(ids.personal), 2)],
    coding: [
      member(account(ids.work), 3),
      member(account(ids.research), 2),
      member(account(ids.clientA), 2),
      member(agent('a2cl'), 2),
    ],
    testing: [member(agent('a4gs'), 1)],
    acceptance: [member(account(ids.clientA), 1)],
    operations: [member(account(ids.research), 1)],
  }).map((role) =>
    role.id === 'coding'
      ? {
          ...role,
          duty: '照專案慣例寫，改動小而完整；新功能要有測試；交回前跑相關測試與型別檢查。需要決定時問監工，不要自己猜。',
          model: 'opus',
          effort: 'high',
        }
      : role.id === 'operations'
        ? { ...role, rules: { fiveHourSwitches: true } }
        : role.id === 'lead'
          ? { ...role, model: 'opus', effort: 'xhigh' }
          : role,
  );
  app.push({
    id: 'r7sec1',
    name: '資安審查',
    duty: '檢查改動是否帶來安全風險：輸入驗證、注入、權限、金鑰外洩、相依套件的已知漏洞。找到問題附上位置、影響與修法；沒問題就說明檢查了哪些地方。不直接改程式，交回給監工決定。',
    avatar: { kind: 'text', text: '資', color: 'red' },
    model: 'opus',
    effort: 'xhigh',
    rules: {},
    members: [],
  });
  return [
    {
      id: teamIds.app,
      name: 'Claude Manager 開發',
      folders: [FOLDER],
      rules: { fiveHourSwitches: false, failuresSwitch: true, failuresBeforeSwitch: 3 },
      factoryRunning: true,
      roles: app,
      dispatch: { ...DEFAULT_POLICY },
      createdAt: at(3),
      updatedAt: at(0.1),
    },
    {
      id: teamIds.work,
      fromAccount: ids.work,
      folders: [`${HOME}/Developer/app`],
      rules: { fiveHourSwitches: false, failuresSwitch: true, failuresBeforeSwitch: 3 },
      factoryRunning: true,
      dispatch: { ...DEFAULT_POLICY },
      roles: presetRoles({
        lead: [member(account(ids.work), 2)],
        coding: [
          member(account(ids.personal), 2),
          member(account(ids.research), 2),
          member(agent('a1cx'), 1),
          member(agent('a2cl'), 1),
        ],
      }),
      createdAt: at(1),
      updatedAt: at(1),
    },
    {
      id: teamIds.clientA,
      fromAccount: ids.clientA,
      folders: [`${HOME}/Developer/app`],
      rules: { fiveHourSwitches: false, failuresSwitch: true, failuresBeforeSwitch: 3 },
      factoryRunning: true,
      // Client A's owner keeps work in its roles: no borrowing, coding without chores, no 文件撰寫.
      dispatch: { ...DEFAULT_POLICY, allowBorrowing: false, cost: 'saving', maxRunning: 4 },
      roles: presetRoles({
        lead: [member(account(ids.clientA), 2)],
        coding: [
          member(account(ids.work), 2),
          member(account(ids.research), 2),
          member(agent('a1cx'), 1),
          member(agent('a3ai'), 1),
        ],
      })
        .filter((role) => role.id !== 'docs')
        .map((role) =>
          role.id === 'coding'
            ? {
                ...role,
                kinds: ['algorithm', 'performance', 'backend', 'systems', 'frontend'],
                hasOwnKinds: true,
              }
            : role,
        ),
      createdAt: at(1),
      updatedAt: at(1),
    },
  ];
}

export function sampleMemory(team: string, now: number): TeamMemory {
  if (team !== teamIds.app) return { team, text: '', revision: 0 };
  return {
    team,
    text: [
      '## 慣例',
      '- Rust 1.99、edition 2024；`cargo clippy -D warnings` 零警告。',
      '- 前端改動跑 `pnpm typecheck`、`pnpm lint`、`pnpm test`。',
      '- 每個代理用自己的 `CARGO_TARGET_DIR`，建置輸出放在 /Volumes/Data。',
      '',
      '## 建置與部署',
      '- 只建置用 `release.sh --build-only`；推送前一定要問使用者。',
      '',
      '## 常見坑',
      '- 協作的資料表改動要同時改 `docs/data-model.md`。',
      '- 派工只認帳號、沒有角色；7 天額度用完時只有帳號會換人。（Codex 調研）',
    ].join('\n'),
    revision: 4,
    updatedAt: new Date(now - 40 * MINUTE).toISOString(),
    updatedBy: 'lead',
  };
}

export function sampleGoals(now: number): TeamGoal[] {
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  const personal = account(ids.personal);
  return [
    {
      id: goalIds.roles,
      team: teamIds.app,
      folder: FOLDER,
      title: '把協作改成角色團隊',
      session: '0192f7a0-0006-7000-8000-00000000a001',
      lead: personal,
      chat: { instance: ids.personal, session: '0192f7a0-0006-7000-8000-00000000a001' },
      state: 'running',
      leadChanges: [
        {
          from: account(ids.work),
          to: personal,
          cause: 'five_hour_limit',
          at: at(52),
        },
      ],
      createdAt: at(115),
      updatedAt: at(1),
    },
    {
      id: goalIds.scroll,
      team: teamIds.app,
      folder: FOLDER,
      title: '桌面版捲動卡頓',
      session: '0192f7a0-0006-7000-8000-00000000a002',
      lead: personal,
      chat: { instance: ids.personal, session: '0192f7a0-0006-7000-8000-00000000a002' },
      state: 'running',
      createdAt: at(300),
      updatedAt: at(3),
    },
    {
      id: goalIds.signing,
      team: teamIds.app,
      folder: FOLDER,
      title: 'Windows 安裝程式簽章',
      session: '0192f7a0-0006-7000-8000-00000000a003',
      // An idle goal keeps the lead that ran it last: it goes on there when it opens.
      lead: personal,
      state: 'idle',
      createdAt: at(26 * 60),
      updatedAt: at(4 * 60),
    },
    {
      id: goalIds.release,
      team: teamIds.app,
      folder: FOLDER,
      title: '0.1.47 發布前檢查',
      session: '0192f7a0-0006-7000-8000-00000000a004',
      lead: account(ids.research),
      state: 'idle',
      createdAt: at(30 * 60),
      updatedAt: at(9 * 60),
    },
  ];
}

const RUNNING = new Set(['starting', 'working', 'pausing']);

/** The role tasks of 「Claude Manager 開發」, as the board shows them. */
export function sampleRoleJobs(now: number): TeamJob[] {
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  const later = (minutes: number) => new Date(now + minutes * MINUTE).toISOString();
  let rank = 0;
  const job = (
    id: string,
    role: string,
    goal: string,
    who: TeamMemberName | null,
    patch: Partial<TeamJob> & Pick<TeamJob, 'title' | 'state' | 'createdAt' | 'updatedAt'>,
  ): TeamJob => {
    rank += 1;
    const slug = who ? who.name.split(/\s|（/)[0]?.toLowerCase() : 'queued';
    const isStarted = who !== null && patch.state !== 'queued';
    return {
      id,
      // The 監工 member that handed it out.
      leader: ids.personal,
      number: 0,
      priority: 'normal',
      rank: Date.parse(patch.createdAt) * 1024 + rank,
      folder: FOLDER,
      ...(who && 'account' in who.worker ? { helper: who.worker.account } : {}),
      ...(who && 'agent' in who.worker ? { agent: who.worker.agent } : {}),
      helperName: who?.name ?? '',
      branch: isStarted ? `cm/${slug}/${id}` : '',
      worktree: isStarted ? `${FOLDER}/.claude/worktrees/cm-${slug}-${id}` : '',
      conversation: '0192f7a0-0006-7000-8000-00000000a001',
      runStartedAt: isStarted ? patch.createdAt : undefined,
      runEndedAt: isStarted && !RUNNING.has(patch.state) ? patch.updatedAt : undefined,
      ...patch,
      place: { team: teamIds.app, role, goal, ...patch.place },
    };
  };
  return [
    job('trs01', 'research', goalIds.roles, agent('a1cx'), {
      title: '調研現有協作與額度處理',
      state: 'review',
      summary:
        '現在派工只認帳號、沒有角色；7 天額度用完時只有帳號會換人，本機 Agent 只會等。兩點已寫進團隊記憶。',
      changedFiles: 0,
      createdAt: at(110),
      updatedAt: at(42),
      place: { team: teamIds.app, progress: { done: 3, total: 3 } },
    }),
    job('trs02', 'research', goalIds.roles, null, {
      title: '比較其他工具的換人策略',
      state: 'queued',
      waiting: { reason: 'workers_busy' },
      createdAt: at(100),
      updatedAt: at(100),
    }),
    job('tui01', 'ui_design', goalIds.roles, account(ids.personal), {
      title: '協作頁設計稿與樣稿',
      state: 'waiting_answer',
      question: {
        id: 'q1',
        to: 'owner',
        kind: 'decision',
        question: '角色頭像要不要能上傳圖片？',
        options: ['可以上傳', '只用內建圖示與文字'],
        askedAt: at(3),
      },
      createdAt: at(108),
      updatedAt: at(3),
      place: { team: teamIds.app, progress: { done: 2, total: 3 } },
    }),
    job('tcd01', 'coding', goalIds.roles, account(ids.research), {
      title: '依角色派工與換人續接',
      state: 'working',
      step: 'Bash cargo test team::handover',
      model: 'claude-opus-5-5',
      effort: 'high',
      changedFiles: 3,
      createdAt: at(105),
      updatedAt: at(0.2),
      runStartedAt: at(46),
      place: { team: teamIds.app, progress: { done: 2, total: 5 }, handovers: 1 },
    }),
    job('tcd02', 'coding', goalIds.roles, account(ids.work), {
      title: '團隊、角色與成員的資料結構',
      state: 'queued',
      waiting: {
        reason: 'worker_resting',
        rest: 'quota',
        window: 'five_hour',
        until: later(115),
        worker: account(ids.work),
      },
      changedFiles: 6,
      createdAt: at(104),
      updatedAt: at(52),
      place: { team: teamIds.app, progress: { done: 3, total: 4 } },
    }),
    job('tcd03', 'coding', goalIds.scroll, agent('a2cl'), {
      title: '桌面版：兩張畫面同時傳',
      state: 'review',
      summary: '同一個視窗允許兩張畫面同時在路上，第三張等前一張送達；捲動 2 倍時 74 fps。',
      changedFiles: 4,
      createdAt: at(250),
      updatedAt: at(132),
      conversation: '0192f7a0-0006-7000-8000-00000000a002',
      place: { team: teamIds.app, progress: { done: 4, total: 4 } },
    }),
    job('tts01', 'testing', goalIds.scroll, agent('a4gs'), {
      title: '桌面版捲動回歸測試',
      state: 'working',
      step: 'Write e2e/desktop-perf.spec.ts',
      createdAt: at(20),
      updatedAt: at(1),
      runStartedAt: at(18),
      conversation: '0192f7a0-0006-7000-8000-00000000a002',
      place: { team: teamIds.app, progress: { done: 0, total: 3 } },
    }),
    job('tts02', 'testing', goalIds.roles, null, {
      title: '換人與續接的整合測試',
      state: 'queued',
      dependsOn: ['tcd01'],
      waiting: { reason: 'dependencies', jobs: ['tcd01'] },
      createdAt: at(103),
      updatedAt: at(103),
    }),
    job('tops1', 'operations', goalIds.roles, null, {
      title: '打包並安裝到 Windows 測試機',
      state: 'queued',
      dependsOn: ['tts02'],
      waiting: { reason: 'dependencies', jobs: ['tts02'] },
      createdAt: at(102),
      updatedAt: at(102),
    }),
    job('tops2', 'operations', goalIds.release, account(ids.research), {
      title: '0.1.47 打包（只建置）',
      state: 'done',
      summary: 'macOS 與 Windows 都建置、簽章完成，沒有推送。',
      createdAt: at(10 * 60),
      updatedAt: at(9 * 60),
      conversation: '0192f7a0-0006-7000-8000-00000000a004',
      place: { team: teamIds.app, progress: { done: 3, total: 3 } },
    }),
  ];
}

/** The accounts at a usage limit, by the mockups; every other state comes from the tasks. */
const LIMITS: Readonly<Record<string, { state: TeamWorkerState; untilMinutes: number }>> = {
  [`account:${ids.work}`]: { state: 'five_hour_limit', untilMinutes: 115 },
  [`account:${ids.clientA}`]: { state: 'weekly_limit', untilMinutes: 3 * 24 * 60 },
};

const WINDOWS: Readonly<Record<string, [number, number]>> = {
  [ids.research]: [35, 40],
  [ids.personal]: [48, 22],
  [ids.work]: [100, 58],
  [ids.clientA]: [64, 100],
};

function keyOf(who: TeamMemberName['worker']): string {
  return 'account' in who ? `account:${who.account}` : `agent:${who.agent}`;
}

function workerOf(job: TeamJob): string {
  return job.helper ? `account:${job.helper}` : `agent:${job.agent}`;
}

/** Who the person paused (暫停這位成員) and whose Claude Code sign-in ended, by worker key. */
export interface SampleStanding {
  held: ReadonlySet<string>;
  signedOut: ReadonlySet<string>;
}

/**
 * Every member of every team, as the daemon's scheduler sees it: running counts from the tasks,
 * and for 監工 also the main conversations it runs (`goals`, `leading`), and the state in the
 * daemon's order: paused, signed out, at a usage limit, working, available.
 */
export function sampleWorkers(
  teams: Team[],
  jobs: TeamJob[],
  standing: SampleStanding,
  now: number,
  /** The goals whose main conversation runs on a lead now. */
  led: readonly TeamGoal[] = [],
): TeamWorkerView[] {
  const ledBy = (key: string, team?: string) =>
    led.filter(
      (goal) =>
        goal.lead !== undefined &&
        keyOf(goal.lead.worker) === key &&
        (team === undefined || goal.team === team),
    );
  const views = new Map<string, TeamWorkerView>();
  for (const team of teams) {
    for (const role of team.roles) {
      for (const one of role.members) {
        const key = keyOf(one.worker);
        let view = views.get(key);
        if (!view) {
          const isAccount = 'account' in one.worker;
          const readings = isAccount ? WINDOWS[(one.worker as { account: string }).account] : null;
          view = {
            worker: one.worker,
            name: one.name,
            kind: isAccount ? 'account' : key === 'agent:a1cx' ? 'codex' : 'cli',
            state: 'available',
            ...(readings
              ? {
                  windows: [
                    {
                      window: 'five_hour',
                      usedPercent: readings[0],
                      isLimited: readings[0] >= 100,
                      resetsAt: new Date(now + 115 * MINUTE).toISOString(),
                      observedAt: new Date(now - 2 * MINUTE).toISOString(),
                    },
                    {
                      window: 'weekly',
                      usedPercent: readings[1],
                      isLimited: readings[1] >= 100,
                      resetsAt: new Date(now + 3 * DAY).toISOString(),
                      observedAt: new Date(now - 2 * MINUTE).toISOString(),
                    },
                  ],
                }
              : {}),
            ...(isAccount ? {} : { limit: 2 }),
            running: [],
            assignments: [],
          };
          views.set(key, view);
        }
        view.assignments.push({
          team: team.id,
          role: role.id,
          concurrency: one.concurrency,
          running:
            jobs.filter(
              (job) =>
                RUNNING.has(job.state) &&
                job.place?.team === team.id &&
                job.place.role === role.id &&
                workerOf(job) === key,
            ).length +
            // A 監工's main conversations count as its running work.
            (role.id === 'lead' && 'account' in one.worker ? ledBy(key, team.id).length : 0),
        });
      }
    }
  }
  for (const view of views.values()) {
    const key = keyOf(view.worker);
    view.running = jobs
      .filter((job) => RUNNING.has(job.state) && workerOf(job) === key)
      .map((job) => job.id);
    const leading = 'account' in view.worker ? ledBy(key) : [];
    if (leading.length > 0) {
      view.goals = leading.map((goal) => goal.id);
      view.leading = leading.map((goal) => ({ team: goal.team, goal: goal.id }));
    }
    const limit = LIMITS[key];
    if (standing.held.has(key)) {
      view.state = 'held';
    } else if (standing.signedOut.has(key)) {
      view.state = 'signed_out';
      view.problem = 'its Claude Code sign-in ended; sign in again in its terminal';
    } else if (limit) {
      view.state = limit.state;
      view.until = new Date(now + limit.untilMinutes * MINUTE).toISOString();
    } else if (view.running.length > 0 || leading.length > 0) {
      view.state = 'working';
    }
  }
  return [...views.values()];
}

/** The right column of the main conversation and the board's feed. */
export function sampleActivity(now: number): TeamActivity[] {
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  const entries: Omit<TeamActivity, 'seq'>[] = [
    {
      at: at(115),
      goal: goalIds.roles,
      // The daemon names the 監工 behind a dispatch (`TeamActivity.worker`).
      worker: account(ids.work),
      what: { kind: 'dispatched', count: 6 },
    },
    {
      at: at(74),
      role: 'coding',
      job: 'tcd01',
      worker: account(ids.research),
      what: {
        kind: 'handedOver',
        from: account(ids.clientA),
        cause: 'weekly_limit',
        contextKept: true,
      },
    },
    {
      at: at(52),
      role: 'coding',
      job: 'tcd02',
      worker: account(ids.work),
      what: {
        kind: 'limitWait',
        window: 'five_hour',
        until: new Date(now + 115 * MINUTE).toISOString(),
      },
    },
    {
      at: at(52),
      goal: goalIds.roles,
      worker: account(ids.personal),
      what: { kind: 'leadChanged', from: account(ids.work), cause: 'five_hour_limit' },
    },
    {
      at: at(42),
      role: 'research',
      job: 'trs01',
      worker: agent('a1cx'),
      what: {
        kind: 'reported',
        summary: '現在派工只認帳號、沒有角色；7 天額度用完時只有帳號會換人，本機 Agent 只會等。',
      },
    },
    {
      at: at(3),
      role: 'ui_design',
      job: 'tui01',
      worker: account(ids.personal),
      what: { kind: 'asked', question: '角色頭像要不要能上傳圖片？', toUser: true },
    },
    {
      at: at(1),
      role: 'testing',
      job: 'tts01',
      worker: agent('a4gs'),
      what: { kind: 'started' },
    },
    {
      at: at(0.2),
      role: 'coding',
      job: 'tcd01',
      worker: account(ids.research),
      what: {
        kind: 'checkpoint',
        summary: '跑完 team::handover，18 項通過',
        done: 2,
        total: 5,
      },
    },
  ];
  return entries.map((entry, index) => ({ ...entry, seq: index + 1 }));
}

/** 「依角色派工與換人續接」's pack; other tasks get a short one made from the task. */
export function sampleHandoff(job: TeamJob, now: number): TeamHandoffView {
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  if (job.id !== 'tcd01') {
    return {
      handoff: {
        job: job.id,
        goal: job.title,
        progress: [],
        decisions: [],
        openQuestions: [],
        files: [],
        branch: job.branch,
        source: job.agent ? 'derived' : 'checkpoint',
        revision: 0,
      },
      executors:
        job.helper || job.agent
          ? [
              {
                worker: job.helper ? account(job.helper) : agent(job.agent ?? ''),
                from: job.runStartedAt ?? job.createdAt,
              },
            ]
          : [],
    };
  }
  return {
    handoff: {
      job: job.id,
      goal: job.title,
      criteria:
        '任務派給角色、排程挑成員；7 天額度用完立即換人並續接。驗收：在模擬額度下換人後，同一分支繼續做、測試全過。',
      progress: [
        { text: '角色與成員的資料表、遷移舊協作設定', state: 'done' },
        { text: '排程依角色挑人：額度、負載、順序', state: 'done' },
        { text: '換人時帶交接包續接', state: 'doing' },
        { text: '5 小時額度恢復後自動續做', state: 'todo' },
        { text: '更新說明文件', state: 'todo' },
      ],
      decisions: [
        {
          text: '換人順序：清單順序 → 額度最多 → 手上最少。',
          why: '使用者排的順序最重要，額度與負載只在同順序時決定。',
        },
        { text: '交接包存在這台電腦，不放密碼。' },
      ],
      openQuestions: ['本機 Agent 換到帳號時，對話無法接續，改用交接包重新開始。'],
      files: [
        { path: 'crates/cm-daemon/src/team/roles.rs', added: 214, removed: 0 },
        { path: 'crates/cm-daemon/src/team/handover.rs', added: 42, removed: 6 },
        { path: 'crates/cm-daemon/src/team/scheduler/plan.rs', added: 86, removed: 41 },
      ],
      branch: job.branch,
      base: '7787b66c0e2f4a7d9c1b3e5f60718293a4b5c6d7',
      lastReport: '完成第 2 步：排程依角色挑人，額度、負載與順序的測試都過了。',
      session: job.session ?? '0192f7a0-0005-7000-8000-tcd010000000',
      sessionKind: 'account',
      source: 'checkpoint',
      revision: 6,
      updatedAt: at(0.2),
      updatedBy: account(ids.research),
    },
    executors: [
      {
        worker: account(ids.clientA),
        from: at(102),
        to: at(75),
        steps: [1, 2],
        leftBecause: 'weekly_limit',
        handoverMs: 800,
        contextKept: true,
      },
      { worker: account(ids.research), from: at(74), steps: [] },
    ],
    next: agent('a2cl'),
  };
}

/** What touches 「依角色派工與換人續接」 (其他角色現在). */
export function sampleRelated(job: TeamJob, jobs: readonly TeamJob[], now: number): TeamRelated {
  const byId = (id: string) => jobs.find((candidate) => candidate.id === id);
  const view = (id: string, extra: Partial<TeamRelated['sameFolder'][number]> = {}) => {
    const other = byId(id);
    if (!other) return null;
    return {
      job: other.id,
      title: other.title,
      role: other.place?.role,
      worker: other.helper ? account(other.helper) : other.agent ? agent(other.agent) : undefined,
      state: other.state,
      step: other.step,
      ...extra,
    };
  };
  const present = <T>(items: (T | null)[]): T[] => items.filter((item): item is T => item !== null);
  if (job.id !== 'tcd01') {
    return { job: job.id, sameFolder: [], waitingOnMe: [], upstream: [] };
  }
  return {
    job: job.id,
    sameFolder: present([
      view('tcd02', {
        sharedPaths: ['crates/cm-daemon/src/team/scheduler'],
        until: new Date(now + 115 * MINUTE).toISOString(),
      }),
    ]),
    waitingOnMe: present([view('tts02')]),
    upstream: present([view('trs01', { summary: byId('trs01')?.summary })]),
  };
}

/** Lines the browser preview's feed gets while it is open, one every few seconds. */
export function liveActivity(): Omit<TeamActivity, 'seq' | 'at'>[] {
  return [
    {
      role: 'testing',
      job: 'tts01',
      worker: agent('a4gs'),
      what: { kind: 'checkpoint', summary: '寫好 desktop-perf 2x 捲動的第一段', done: 1, total: 3 },
    },
    {
      role: 'coding',
      job: 'tcd01',
      worker: account(ids.research),
      what: { kind: 'messaged', text: '5 小時額度恢復後自動續做的部分開始了。' },
    },
    {
      role: 'coding',
      job: 'tcd01',
      worker: account(ids.research),
      what: {
        kind: 'checkpoint',
        summary: '換人時帶交接包續接，測試 22 項通過',
        done: 3,
        total: 5,
      },
    },
  ];
}
