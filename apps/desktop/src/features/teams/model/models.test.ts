import { describe, expect, it } from 'vitest';
import { dispatchPlan, sampleDispatchJobs } from '@/ipc/mock/teams/dispatchSamples';
import {
  goalIds,
  sampleGoals,
  sampleRoleJobs,
  sampleTeams,
  teamIds,
} from '@/ipc/mock/teams/samples';
import type { Team, TeamJob } from '@/ipc/types';
import { planCounts, planGroups, planTaskState, planTasks } from '../chat/planRows';
import { feedGroups } from './activity';
import { goalProgress } from './goals';
import { boardOf } from './lanes';
import { milestoneOf, nodeStanding, planOf } from './plan';
import { cardStanding } from './standing';
import { teamSummary } from './teamJobs';
import { jobWorkerKey, parseWorkerKey, workerTone } from './workers';

const NOW = Date.parse('2026-11-27T14:00:00Z');
const team = sampleTeams(NOW)[0] as Team;
const jobs = sampleRoleJobs(NOW);
const job = (id: string) => jobs.find((one) => one.id === id) as TeamJob;

describe('the board', () => {
  it('has a lane for each role with tasks, 監工 never one, roles with members only on request', () => {
    const options = { goal: null, onlyOpen: false, showQuiet: false, now: NOW };
    const board = boardOf(team, jobs, options);
    expect(board.lanes.map((lane) => lane.role.id)).toEqual([
      'research',
      'ui_design',
      'coding',
      'testing',
      'operations',
    ]);
    expect(board.quiet.map((role) => role.id)).toEqual(['acceptance']);
    const shown = boardOf(team, jobs, { ...options, showQuiet: true });
    expect(shown.lanes.map((lane) => lane.role.id)).toContain('acceptance');
  });

  it('puts what needs the person first, then what runs, and leaves ended tasks out on request', () => {
    const options = { goal: null, onlyOpen: false, showQuiet: false, now: NOW };
    const coding = boardOf(team, jobs, options).lanes.find((lane) => lane.role.id === 'coding');
    expect(coding?.jobs.map((one) => one.id)).toEqual(['tcd01', 'tcd02', 'tcd03']);
    expect(coding?.isBusy).toBe(true);
    const open = boardOf(team, jobs, { ...options, onlyOpen: true });
    expect(open.lanes.flatMap((lane) => lane.jobs).some((one) => one.state === 'done')).toBe(false);
    const oneGoal = boardOf(team, jobs, { ...options, goal: goalIds.scroll });
    expect(oneGoal.lanes.flatMap((lane) => lane.jobs.map((one) => one.id)).sort()).toEqual([
      'tcd03',
      'tts01',
    ]);
  });
});

describe('a goal', () => {
  it('counts the tasks it handed out and says what holds it up', () => {
    const goals = sampleGoals(NOW);
    const roles = goalProgress(goals[0] as TeamGoalLike, jobs);
    expect(roles.total).toBe(7);
    expect(roles.segments).toHaveLength(7);
    // Nothing is done: no segment is whole; what runs is half, what waits on the person too.
    expect(roles.segments.filter((tone) => tone === 'done')).toHaveLength(0);
    expect(roles.segments).toContain('waiting');
    expect(roles.segments.filter((tone) => tone === 'active')).toHaveLength(2);
    expect(roles.standing.kind).toBe('needsYou');
    expect(roles.roles[0]).toBe('research');
    const release = goalProgress(goals[3] as TeamGoalLike, jobs);
    expect(release.standing.kind).toBe('done');
  });
});

type TeamGoalLike = ReturnType<typeof sampleGoals>[number];

describe('the summary line', () => {
  it('counts members at work, tasks to review and tasks waiting for usage', () => {
    const summary = teamSummary(team, jobs, sampleGoals(NOW), [], NOW);
    expect(summary.review).toBe(2);
    expect(summary.quotaWait).toBe(1);
    expect(summary.running).toBe(2);
    // Research and Goose run tasks; Personal leads two goals.
    expect(summary.working).toBe(3);
  });
});

describe('a task in a word', () => {
  it('reads a handed-over task as taken over and a usage wait apart from the queue', () => {
    expect(cardStanding(job('tcd01'))).toBe('resumed');
    expect(cardStanding(job('tcd02'))).toBe('quotaWait');
    expect(cardStanding(job('tts02'))).toBe('queued');
    expect(cardStanding(job('tui01'))).toBe('needsYou');
  });
});

describe('the 派工計畫', () => {
  const input = {
    tasks: [
      { title: '調研', role: 'research' },
      { title: '設計', role: 'ui_design' },
      { title: '資料結構', role: 'coding', depends_on: [1] },
      { title: '續接', role: 'coding', depends_on: [1] },
      { title: '整合測試', role: 'testing', depends_on: [4] },
    ],
  };

  it('stages the tasks by what they wait for and joins a role’s tasks in a stage', () => {
    const plan = planOf(input, '', []);
    expect(
      plan?.stages.map((stage) => stage.map((node) => [node.role, node.tasks.length])),
    ).toEqual([
      [
        ['research', 1],
        ['ui_design', 1],
      ],
      [['coding', 2]],
      [['testing', 1]],
    ]);
    expect(plan?.roles).toBe(4);
    expect(plan && nodeStanding(plan.stages[0]?.[0] as never)).toBe('planned');
  });

  it('follows the tasks the answer created, by their ids', () => {
    const output = JSON.stringify({
      jobs: ['trs01', 'tui01', 'tcd02', 'tcd01', 'tts02'].map((one) => ({ job: one })),
    });
    const plan = planOf(input, output, jobs);
    expect(plan?.tasks.map((task) => task.job?.id)).toEqual([
      'trs01',
      'tui01',
      'tcd02',
      'tcd01',
      'tts02',
    ]);
    const coding = plan?.stages[1]?.[0];
    expect(coding && nodeStanding(coding)).toBe('running');
    expect(plan && nodeStanding(plan.stages[0]?.[1] as never)).toBe('needsYou');
  });

  it('draws nothing for a call that handed nothing out', () => {
    expect(planOf({ tasks: [] }, '', [])).toBeNull();
    expect(planOf('not a call', '', [])).toBeNull();
  });
});

describe('members in the address', () => {
  it('reads accounts and agents and nothing else', () => {
    expect(parseWorkerKey('account:0192F7A0-0001-7000-8000-000000000004')).toBe(
      'account:0192f7a0-0001-7000-8000-000000000004',
    );
    expect(parseWorkerKey('0192f7a0-0001-7000-8000-000000000004')).toBe(
      'account:0192f7a0-0001-7000-8000-000000000004',
    );
    expect(parseWorkerKey('agent:a1cx')).toBe('agent:a1cx');
    expect(parseWorkerKey('agent:../../etc')).toBeNull();
    expect(parseWorkerKey('account:nope')).toBeNull();
    expect(jobWorkerKey(job('tts01'))).toBe('agent:a4gs');
    expect(workerTone('five_hour_limit')).toBe('waiting');
    expect(workerTone('available', true)).toBe('lead');
  });
});

describe('the feed', () => {
  it('splits what just happened from what came before, newest first', () => {
    const at = (minutes: number) => new Date(NOW - minutes * 60_000).toISOString();
    const entries = [
      { seq: 1, at: at(50), what: { kind: 'started' as const } },
      { seq: 2, at: at(2), what: { kind: 'started' as const } },
      { seq: 3, at: at(1), what: { kind: 'started' as const } },
    ];
    const groups = feedGroups(entries, NOW);
    expect(groups.now.map((entry) => entry.seq)).toEqual([3, 2]);
    expect(groups.earlier.map((entry) => entry.seq)).toEqual([1]);
  });
});

describe('the sample team', () => {
  it('is the 協作 page’s team', () => {
    expect(team.id).toBe(teamIds.app);
  });
});

describe('a plan handed out by kind', () => {
  it('keeps each answer by its place, a task 監工 does itself without a task', () => {
    const tool = dispatchPlan();
    if (tool.kind !== 'tool') throw new Error('not a tool call');
    const plan = planOf(tool.input, tool.output ?? '', sampleDispatchJobs(NOW));
    if (!plan) throw new Error('no plan');
    const self = plan.tasks[1];
    expect(self).toMatchObject({
      title: '更新捲動效能的說明',
      role: 'lead',
      job: null,
      outcome: 'do_it_yourself',
    });
    expect(plan.tasks[0]?.outcome).toBe('borrowed');
    expect(plan.tasks[0]?.role).toBe('research');
    expect(plan.tasks[4]?.outcome).toBe('needs_owner');
    const states = planTasks(plan).map((task) => planTaskState(task));
    expect(states).toContain('self');
    expect(states).toContain('decide');
    // 監工's own work is not one of the team's tasks; the one waiting on the person waits.
    expect(planCounts(planTasks(plan))).toMatchObject({ running: 2, waiting: 1, queued: 1 });
  });
});

describe('a plan’s order', () => {
  it('reads 監工’s "#n" as the batch’s n-th task, and a task’s own list for the rest', () => {
    const input = {
      tasks: [
        { title: '一', task: '…' },
        { title: '二', task: '…', depends_on: ['#1'] },
        { title: '三', task: '…', depends_on: ['#2', 'tolder'] },
      ],
    };
    const output = JSON.stringify({ jobs: [{ job: 'ta' }, { job: 'tb' }, { job: 'tc' }] });
    const made = (id: string, dependsOn?: string[]) =>
      ({ ...job('tcd01'), id, ...(dependsOn ? { dependsOn } : {}) }) as TeamJob;
    const plan = planOf(input, output, [made('ta'), made('tb'), made('tc', ['tb', 'tolder'])]);
    expect(
      plan?.stages.map((stage) => stage.flatMap((node) => node.tasks.map((t) => t.key))),
    ).toEqual([['ta'], ['tb'], ['tc']]);
    expect(plan?.tasks[2]?.after).toEqual(['tb', 'tolder']);
  });
});

describe('a plan’s milestones', () => {
  const made = (id: string, patch: Partial<TeamJob> = {}, milestone?: string) => {
    const base = job('tcd01');
    return {
      ...base,
      id,
      dependsOn: undefined,
      ...patch,
      place: { ...base.place, team: team.id, work: milestone === undefined ? {} : { milestone } },
    } as TeamJob;
  };

  it('reads a task’s own milestone once it has one, else what 監工 wrote', () => {
    const input = {
      tasks: [
        { title: '一', milestone: '草稿' },
        { title: '二', milestone: '草稿' },
        { title: '三', milestone: '草稿' },
      ],
    };
    const output = JSON.stringify({ jobs: [{ job: 'ta' }, { job: 'tb' }] });
    const plan = planOf(input, output, [made('ta', {}, '  基礎  '), made('tb')]);
    // Changed since (update_task), taken off, and not handed out yet.
    expect(plan?.tasks.map((task) => task.milestone)).toEqual(['基礎', null, '草稿']);
  });

  it('keeps a milestone to one trimmed line of at most 80 characters', () => {
    expect(milestoneOf('  第一階段\n介面  ')).toBe('第一階段 介面');
    expect(milestoneOf('a\tb\u0007c')).toBe('a b c');
    expect(milestoneOf('里'.repeat(100))).toBe('里'.repeat(80));
    expect(milestoneOf(`${'😀'.repeat(79)}ab`)).toBe(`${'😀'.repeat(79)}a`);
    expect(milestoneOf('   ')).toBeNull();
    expect(milestoneOf(3)).toBeNull();
    expect(milestoneOf(undefined)).toBeNull();
  });

  it('groups by milestone in the flow’s order, those without one last as 其他', () => {
    const input = {
      tasks: [
        { title: '整合', milestone: '上線', depends_on: ['#2'] },
        { title: '資料表', milestone: '基礎' },
        { title: '說明', role: 'docs' },
        { title: '設定檔', milestone: '上線' },
        { title: '小修', milestone: '基礎' },
      ],
    };
    const output = JSON.stringify({
      jobs: [
        { job: 'ta' },
        { job: 'tb' },
        { job: 'tc' },
        { job: 'td' },
        { outcome: 'do_it_yourself', task: 5 },
      ],
    });
    const jobs = [
      made('ta', { title: '整合', state: 'queued' }, '上線'),
      made('tb', { title: '資料表', state: 'done' }, '基礎'),
      made('tc', { title: '說明', state: 'working' }),
      made('td', { title: '設定檔', state: 'done' }, '上線'),
    ];
    const plan = planOf(input, output, jobs);
    if (!plan) throw new Error('no plan');
    const groups = planGroups(planTasks(plan));
    // 「整合」 waits for 「資料表」: the flow starts with 基礎, though 監工 wrote 上線 first.
    expect(groups?.map((group) => [group.name, group.tasks.map((task) => task.title)])).toEqual([
      ['基礎', ['資料表', '小修']],
      ['上線', ['設定檔', '整合']],
      [null, ['說明']],
    ]);
    // 監工's own work is not counted; accepted tasks are.
    expect(groups?.map((group) => [group.done, group.total])).toEqual([
      [1, 1],
      [1, 2],
      [0, 1],
    ]);
  });

  it('leaves a plan without milestones one flow', () => {
    const plan = planOf({ tasks: [{ title: '一' }, { title: '二', milestone: ' ' }] }, '', []);
    if (!plan) throw new Error('no plan');
    expect(planGroups(planTasks(plan))).toBeNull();
  });
});
