import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { ToolItem } from '@/features/claudeChat/chatModel';
import { sampleRoleJobs, sampleTeams, teamIds } from '@/ipc/mock/teams/samples';
import type { Team, TeamJob } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { teamsMock } from '../teamsTestKit';
import { PlanCard } from './PlanCard';

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

const NOW = Date.now();
const team = sampleTeams(NOW).find((one) => one.id === teamIds.app) as Team;
const template = sampleRoleJobs(NOW).find((one) => one.id === 'tts02') as TeamJob;

function made(id: string, title: string, role: string, milestone: string | null, patch = {}) {
  return {
    ...template,
    id,
    title,
    dependsOn: undefined,
    waiting: undefined,
    ...patch,
    place: { ...template.place, team: team.id, role, work: milestone ? { milestone } : {} },
  } as TeamJob;
}

const JOBS = [
  made('tm001', '資料表與遷移', 'coding', '基礎', { state: 'done' }),
  made('tm002', '同步核心', 'coding', '基礎', {
    state: 'queued',
    waiting: { reason: 'area_locked', jobs: ['tcd01'] },
  }),
  made('tm003', '上線前的檢查', 'testing', '上線', { state: 'queued' }),
  made('tm004', '補測試', 'testing', null, { state: 'working' }),
];

function planTool(tasks: Record<string, unknown>[], answers: unknown[]): ToolItem {
  return {
    kind: 'tool',
    id: 'toolu_plan_milestones',
    tool: 'mcp__team__create_tasks',
    input: { tasks },
    output: JSON.stringify({ jobs: answers }),
    state: 'done',
  };
}

function render(tool: ToolItem) {
  const { connection, teams } = teamsMock();
  for (const job of JOBS) teams.addJob(job);
  dispose = connection.dispose;
  return renderWithProviders(<PlanCard tool={tool} team={team} />, { connection });
}

describe('a plan grouped by milestone', () => {
  const tool = planTool(
    [
      { title: '資料表與遷移', task: '…', milestone: '基礎' },
      { title: '同步核心', task: '…', milestone: '基礎' },
      { title: '上線前的檢查', task: '…', milestone: '上線' },
      { title: '補上說明', task: '…', size: 'small', risk: 'low' },
    ],
    [
      { outcome: 'placed', job: 'tm001' },
      { outcome: 'placed', job: 'tm002' },
      { outcome: 'placed', job: 'tm003' },
      { outcome: 'do_it_yourself', task: 4 },
    ],
  );

  it('heads each milestone with how much of it is accepted, 其他 last', async () => {
    render(tool);
    const plan = await screen.findByRole('region', { name: '派工計畫' });
    await waitFor(() =>
      expect(within(plan).getByRole('list', { name: '基礎 完成 1／2' })).toBeInTheDocument(),
    );
    expect(
      within(plan)
        .getAllByRole('heading', { level: 4 })
        .map((heading) => heading.textContent),
    ).toEqual(['基礎', '上線', '其他']);
    const basics = within(plan).getByRole('list', { name: '基礎 完成 1／2' });
    expect(within(basics).getAllByRole('listitem')).toHaveLength(2);
    expect(within(plan).getByRole('list', { name: '上線 完成 0／1' })).toBeInTheDocument();
    // Only 監工's own work: nothing of the team's to count.
    const other = within(plan).getByRole('list', { name: '其他' });
    expect(other).toHaveTextContent('補上說明');
    expect(plan).not.toHaveTextContent('完成 0／0');
    // The head and its summary stay the plan's own.
    expect(plan).toHaveTextContent('4 個任務');
  });

  it('names the task an area lock waits for, by its title', async () => {
    render(tool);
    const plan = await screen.findByRole('region', { name: '派工計畫' });
    await waitFor(() =>
      expect(
        within(plan)
          .getAllByRole('listitem')
          .find((item) => item.textContent?.includes('同步核心')),
      ).toHaveTextContent('等「依角色派工與換人續接」合併：改到同樣的資料夾'),
    );
  });

  it('stays one flow when no task names a milestone', async () => {
    render(
      planTool(
        [
          { title: '補測試', task: '…' },
          { title: '補上說明', task: '…' },
        ],
        [
          { outcome: 'placed', job: 'tm004' },
          { outcome: 'do_it_yourself', task: 2 },
        ],
      ),
    );
    const plan = await screen.findByRole('region', { name: '派工計畫' });
    await waitFor(() => expect(plan).toHaveTextContent('補測試'));
    expect(within(plan).queryAllByRole('heading', { level: 4 })).toHaveLength(0);
    expect(within(plan).getAllByRole('list')).toHaveLength(1);
    expect(plan).not.toHaveTextContent('其他');
  });
});
