// Automatic dispatch as the browser preview shows it (docs/team-dispatch.md): the owner's own
// strengths and cost for two workers, the agents' estimates of usage left, and, on request, the
// tasks 監工 handed out with kinds in 「桌面版捲動卡頓」 — one borrowed from 調研, one 監工 does
// itself, one waiting on a suggestion card — plus Client A's task parked on a role it lacks.
import type { ItemBody } from '@/gen/proto';
import type {
  TeamActivity,
  TeamJob,
  TeamPlacement,
  TeamProfileCustom,
  TeamQuotaEstimate,
  TeamSuggestion,
} from '../../types';
import { HOME, ids } from '../fixtures';
import { account, agent, goalIds, teamIds } from './samples';

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const FOLDER = `${HOME}/Developer/claude-manager`;
const CLIENT_FOLDER = `${HOME}/Developer/app`;

/** The owner's own settings: Research is good at the low-level work, Codex costs little here. */
export function sampleProfileCustoms(): Map<string, TeamProfileCustom> {
  return new Map<string, TeamProfileCustom>([
    [`account:${ids.research}`, { strengths: ['performance', 'systems', 'backend'] }],
    ['agent:a1cx', { cost: 'low' }],
  ]);
}

/** Each agent's recent usage limits, as `team_agent_limits` would hold them. */
export function sampleAgentQuota(id: string, now: number): TeamQuotaEstimate {
  const at = (hoursAgo: number) => new Date(now - hoursAgo * HOUR).toISOString();
  switch (id) {
    case 'a1cx':
      return {
        leftPercent: 65,
        basis: 'recent_limits',
        lastLimitAt: at(30),
        resetsAt: at(25),
        limitsThisWeek: 2,
      };
    case 'a3ai':
      return {
        leftPercent: 80,
        basis: 'recent_limits',
        lastLimitAt: at(4 * 24),
        resetsAt: at(4 * 24 - 2),
        limitsThisWeek: 1,
      };
    default:
      return { leftPercent: 80, basis: 'unknown', limitsThisWeek: 0 };
  }
}

/** Where the role tasks of the board's samples went and why, as dispatch would have said. */
export function samplePlacement(id: string, now: number): TeamPlacement | undefined {
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  switch (id) {
    case 'trs01':
      return {
        step: 'named',
        role: 'research',
        kind: 'research',
        worker: agent('a1cx'),
        factors: [{ type: 'onlyChoice' }],
        at: at(110),
      };
    case 'trs02':
      return { step: 'named', role: 'research', kind: 'research', at: at(100) };
    case 'tui01':
      return {
        step: 'named',
        role: 'ui_design',
        kind: 'ui_design',
        worker: account(ids.personal),
        factors: [
          { type: 'onlyChoice' },
          { type: 'strength', kind: 'ui_design' },
          { type: 'headroom', percent: 52, isEstimate: false },
        ],
        at: at(108),
      };
    case 'tcd01':
      return {
        step: 'named',
        role: 'coding',
        kind: 'backend',
        worker: account(ids.research),
        factors: [
          { type: 'strength', kind: 'backend' },
          { type: 'headroom', percent: 60, isEstimate: false },
        ],
        at: at(74),
      };
    case 'tcd02':
      return {
        step: 'named',
        role: 'coding',
        kind: 'backend',
        worker: account(ids.work),
        factors: [{ type: 'ownerOrder' }, { type: 'continuity', job: 'trs01' }],
        at: at(104),
      };
    case 'tts02':
      return { step: 'named', role: 'testing', kind: 'testing', at: at(103) };
    case 'tops1':
      return { step: 'named', role: 'operations', kind: 'devops', at: at(102) };
    default:
      return undefined;
  }
}

/** A sample task with where dispatch put it, when the samples say. */
export function withPlacement(job: TeamJob, now: number): TeamJob {
  const placement = samplePlacement(job.id, now);
  return placement && job.place ? { ...job, place: { ...job.place, placement } } : job;
}

/** The ids of the dispatch samples, for tests and the preview. */
export const dispatchIds = {
  borrowed: 'tdsp1',
  measured: 'tdsp2',
  review: 'tdsp3',
  security: 'tdsp4',
  parked: 'tcadc1',
  card: 's7sec1',
  parkedCard: 'sdoc01',
  oldCard: 'sbrw01',
} as const;

const SCROLL_SESSION = '0192f7a0-0006-7000-8000-00000000a002';

function roleJob(
  id: string,
  team: string,
  patch: Partial<TeamJob> & Pick<TeamJob, 'title' | 'state' | 'createdAt'>,
): TeamJob {
  const isStarted = Boolean(patch.helper || patch.agent) && patch.state !== 'queued';
  return {
    id,
    leader: team === teamIds.clientA ? ids.clientA : ids.personal,
    number: 0,
    priority: 'normal',
    rank: Date.parse(patch.createdAt) * 1024,
    folder: team === teamIds.clientA ? CLIENT_FOLDER : FOLDER,
    helperName: '',
    branch: isStarted ? `cm/${id}` : '',
    worktree: isStarted ? `${FOLDER}/.claude/worktrees/cm-${id}` : '',
    updatedAt: patch.createdAt,
    ...patch,
  };
}

/** The tasks dispatch placed, with their kinds and reasons. */
export function sampleDispatchJobs(now: number): TeamJob[] {
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  const later = (minutes: number) => new Date(now + minutes * MINUTE).toISOString();
  const scroll = (role: string) => ({ team: teamIds.app, role, goal: goalIds.scroll });
  return [
    roleJob(dispatchIds.borrowed, teamIds.app, {
      title: '畫面傳輸改用無鎖環形佇列',
      state: 'working',
      agent: 'a1cx',
      helperName: 'Codex',
      step: 'Edit crates/cm-desktop/src/frames/ring.rs',
      conversation: SCROLL_SESSION,
      changedFiles: 2,
      createdAt: at(24),
      updatedAt: at(0.5),
      runStartedAt: at(23),
      place: {
        ...scroll('research'),
        progress: { done: 1, total: 4 },
        work: { kind: 'algorithm', size: 'medium', engine: 'codex', estimateMinutes: 60 },
        placement: {
          step: 'borrowed',
          role: 'research',
          kind: 'algorithm',
          worker: agent('a1cx'),
          factors: [
            { type: 'engine', engine: 'codex' },
            { type: 'strength', kind: 'algorithm' },
            { type: 'headroom', percent: 65, isEstimate: true },
          ],
          at: at(23),
        },
      },
    }),
    roleJob(dispatchIds.measured, teamIds.app, {
      title: '比較 Linux 與 Mac 的 GPU 解碼耗時',
      state: 'working',
      helper: ids.research,
      helperName: 'Research',
      step: 'Bash cargo bench -p cm-desktop decode',
      conversation: SCROLL_SESSION,
      createdAt: at(24),
      updatedAt: at(1),
      runStartedAt: at(22),
      place: {
        ...scroll('coding'),
        progress: { done: 0, total: 3 },
        work: { kind: 'performance', size: 'medium', estimateMinutes: 45 },
        placement: {
          step: 'role',
          role: 'coding',
          kind: 'performance',
          worker: account(ids.research),
          factors: [
            { type: 'strength', kind: 'performance' },
            { type: 'headroom', percent: 60, isEstimate: false },
            { type: 'cost', tier: 'high', preference: 'balanced' },
          ],
          at: at(22),
        },
      },
    }),
    roleJob(dispatchIds.review, teamIds.app, {
      title: '審查畫面傳輸的改動',
      state: 'queued',
      dependsOn: [dispatchIds.borrowed],
      waiting: { reason: 'dependencies', jobs: [dispatchIds.borrowed] },
      conversation: SCROLL_SESSION,
      createdAt: at(24),
      place: {
        ...scroll('testing'),
        work: { kind: 'review', size: 'small' },
        placement: { step: 'related_role', role: 'testing', kind: 'review', at: at(24) },
      },
    }),
    roleJob(dispatchIds.security, teamIds.app, {
      title: '畫面傳輸的權限與輸入檢查',
      state: 'queued',
      waiting: { reason: 'needs_owner' },
      conversation: SCROLL_SESSION,
      createdAt: at(24),
      place: {
        ...scroll('r7sec1'),
        placement: {
          step: 'needs_owner',
          role: 'r7sec1',
          fromRole: 'r7sec1',
          suggestion: dispatchIds.card,
          at: at(24),
        },
      },
    }),
    roleJob('tdsp5', teamIds.app, {
      title: '整理 0.1.48 的版本說明需求',
      state: 'queued',
      waiting: { reason: 'role_empty', until: later(7) },
      createdAt: at(40),
      place: {
        team: teamIds.app,
        role: 'product',
        // 「把協作改成角色團隊」's: 「0.1.47 發布前檢查」 is all merged and checked (phase 2).
        goal: goalIds.roles,
        work: { kind: 'planning', size: 'small' },
        placement: { step: 'named', role: 'product', kind: 'planning', at: at(40) },
      },
    }),
    roleJob(dispatchIds.parked, teamIds.clientA, {
      title: '整理對外 API 文件',
      state: 'queued',
      waiting: { reason: 'needs_owner' },
      createdAt: at(15),
      place: {
        team: teamIds.clientA,
        role: 'docs',
        work: { kind: 'docs', size: 'medium' },
        placement: {
          step: 'needs_owner',
          role: 'docs',
          kind: 'docs',
          suggestion: dispatchIds.parkedCard,
          at: at(15),
        },
      },
    }),
  ];
}

/** The cards: one open in 「桌面版捲動卡頓」, one decided long ago, Client A's without a goal. */
export function sampleSuggestions(now: number): TeamSuggestion[] {
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  return [
    {
      id: dispatchIds.oldCard,
      team: teamIds.app,
      goal: goalIds.roles,
      kind: 'research',
      jobs: ['trs02'],
      action: { type: 'allowBorrowing' },
      state: 'applied',
      createdAt: at(101),
      decidedAt: at(99),
    },
    {
      id: dispatchIds.card,
      team: teamIds.app,
      goal: goalIds.scroll,
      jobs: [dispatchIds.security],
      action: { type: 'addMember', role: 'r7sec1', worker: account(ids.personal) },
      state: 'open',
      createdAt: at(23.8),
    },
    {
      id: dispatchIds.parkedCard,
      team: teamIds.clientA,
      kind: 'docs',
      jobs: [dispatchIds.parked],
      action: { type: 'addRole', preset: 'docs', worker: account(ids.research) },
      state: 'open',
      createdAt: at(15),
    },
  ];
}

/** The feed's lines for the samples: the card asked, and the borrowed task started. */
export function sampleDispatchActivity(now: number): Omit<TeamActivity, 'seq'>[] {
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  return [
    {
      at: at(23.8),
      role: 'r7sec1',
      job: dispatchIds.security,
      goal: goalIds.scroll,
      what: {
        kind: 'suggested',
        suggestion: dispatchIds.card,
        action: { type: 'addMember', role: 'r7sec1', worker: account(ids.personal) },
      },
    },
    {
      at: at(23),
      role: 'research',
      job: dispatchIds.borrowed,
      worker: agent('a1cx'),
      what: { kind: 'started' },
    },
  ];
}

/**
 * 監工's second plan in 「桌面版捲動卡頓」: four tasks by kind, one of which it does itself, so
 * its answer has no task there (`do_it_yourself`).
 */
export function dispatchPlan(): ItemBody {
  const tasks = [
    {
      title: '畫面傳輸改用無鎖環形佇列',
      kind: 'algorithm',
      size: 'medium',
      engine: 'codex',
      estimate_minutes: 60,
    },
    {
      title: '更新捲動效能的說明',
      kind: 'docs',
      size: 'small',
      risk: 'low',
      estimate_minutes: 8,
      depends_on: ['#1'],
    },
    { title: '比較 Linux 與 Mac 的 GPU 解碼耗時', kind: 'performance', estimate_minutes: 45 },
    { title: '審查畫面傳輸的改動', kind: 'review', size: 'small', depends_on: ['#1'] },
    { title: '畫面傳輸的權限與輸入檢查', role: 'r7sec1' },
  ];
  return {
    kind: 'tool',
    call: 'toolu_plan_dispatch',
    name: 'mcp__team__create_tasks',
    category: 'other',
    group: 'toolu_plan_dispatch',
    target: `${tasks.length} tasks`,
    state: 'done',
    isBlocked: false,
    input: { tasks: tasks.map((task) => ({ ...task, task: task.title })) },
    output: JSON.stringify({
      jobs: [
        {
          outcome: 'borrowed',
          job: dispatchIds.borrowed,
          reason: 'borrowed Codex from research: it can do algorithm',
        },
        { outcome: 'do_it_yourself', task: 2, reason: 'small, low-risk docs work: do it yourself' },
        { outcome: 'placed', job: dispatchIds.measured, reason: 'coding: role covers performance' },
        {
          outcome: 'placed',
          job: dispatchIds.review,
          reason: 'testing: covers testing, related to review',
        },
        {
          outcome: 'needs_owner',
          job: dispatchIds.security,
          suggestion: dispatchIds.card,
          ask: 'needs a member for the role r7sec1',
        },
      ],
    }),
  };
}
