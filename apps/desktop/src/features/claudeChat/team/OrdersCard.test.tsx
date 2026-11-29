import { screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { useAnswered } from '@/features/team/question/answered';
import { DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { ids } from '@/ipc/mock/fixtures';
import { queryKeys } from '@/ipc/queryKeys';
import type { AnswerTeamQuestion, TeamJob } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ToolItem } from '../chatModel';
import { TeamTaskCard } from './TeamTaskCard';

const TITLES = ['結帳頁崩潰', '自動重試', '整合測試', '記住我', '設定分頁', '匯出串流', '鍵盤導覽'];

const QUESTION = {
  id: 'qk2m7x',
  to: 'owner' as const,
  kind: 'decision' as const,
  question: '按 Enter 要在目前的分頁開啟嗎？',
  options: ['目前的分頁', '開新分頁'],
  askedAt: '2026-11-18T00:00:00Z',
};

const shown = (job: TeamJob) => `T-${String(job.number).padStart(4, '0')}`;

type Answer = (params: AnswerTeamQuestion) => Promise<TeamJob>;

/** Seven tasks added in one call, as the daemon answers `create_tasks`; one asks, one fails. */
async function setUp(answer?: Answer) {
  useAnswered.setState({ answers: {} });
  const connection = createMockConnection({ live: false, latency: 0, oldCollaboration: true });
  const created = await connection.client.call('team.create', {
    instance: ids.work,
    folder: '/Users/me/Developer/app',
    tasks: TITLES.map((title, index) => ({
      title,
      task: `做 ${title}`,
      priority: index === 0 ? ('urgent' as const) : ('normal' as const),
    })),
  });
  const tool: ToolItem = {
    kind: 'tool',
    id: 'call-create',
    tool: 'mcp__team__create_tasks',
    input: { tasks: TITLES.map((title) => ({ title, task: title })) },
    state: 'done',
    output: JSON.stringify({
      jobs: created.map((job) => ({
        job: job.id,
        id: shown(job),
        title: job.title,
        priority: job.priority,
        state: job.state,
      })),
    }),
  };
  const original = connection.client.call.bind(connection.client);
  const call = vi
    .spyOn(connection.client, 'call')
    .mockImplementation(((method: string, params: unknown) =>
      method === 'team.answer' && answer
        ? answer(params as AnswerTeamQuestion)
        : original(method as never, params as never)) as typeof connection.client.call);
  const rendered = renderWithProviders(<TeamTaskCard tabId="tab-test" tool={tool} />, {
    connection,
  });
  const card = await screen.findByRole('article', { name: '已建立 7 個任務' });
  await within(card).findByRole('button', { name: /結帳頁崩潰/ });
  const asking = created[6] as TeamJob;
  const failing = created[4] as TeamJob;
  const patch = (job: TeamJob): TeamJob =>
    job.id === asking.id
      ? {
          ...job,
          state: 'waiting_answer',
          helper: ids.personal,
          helperName: 'Personal',
          question: QUESTION,
        }
      : job.id === failing.id
        ? { ...job, state: 'failed', helper: ids.research, helperName: 'Research' }
        : job;
  rendered.queryClient.setQueryData<TeamJob[]>(queryKeys.teamJobs, (list) => list?.map(patch));
  await within(card).findByRole('region', { name: /Personal 想問你/ });
  return { ...rendered, call, card, asking, failing };
}

const rowsOf = (card: HTMLElement) =>
  within(within(card).getByRole('list', { name: '建立的任務' })).getAllByRole('button');

describe('the card of tasks added in one call', () => {
  it('puts what needs someone first, still there while the rest are folded away', async () => {
    const { user, card, asking, failing, unmount } = await setUp();
    const rows = rowsOf(card);
    expect(rows).toHaveLength(5);
    expect(rows[0]?.getAttribute('aria-label')).toMatch(new RegExp(`^${asking.title}，`));
    expect(rows[0]).toHaveAccessibleName(expect.stringContaining('等你回答'));
    expect(rows[1]?.getAttribute('aria-label')).toMatch(new RegExp(`^${failing.title}，`));
    expect(within(card).queryByText(/T-\d{4}/)).toBeNull();
    expect(within(card).getByText('1 個等你回答')).toBeInTheDocument();
    expect(within(card).getByText('1 個失敗')).toBeInTheDocument();
    await user.click(within(card).getByRole('button', { name: '顯示其餘 2 個' }));
    expect(rowsOf(card)).toHaveLength(7);
    unmount();
  });

  it('sends one answer while the run stops, then keeps it said where the question was', async () => {
    let settle: (job: TeamJob) => void = () => {};
    const { user, card, call, asking, queryClient, unmount } = await setUp(
      () =>
        new Promise<TeamJob>((resolve) => {
          settle = resolve;
        }),
    );
    const question = within(card).getByRole('region', {
      name: `Personal 想問你：${asking.title}`,
    });
    expect(within(question).getByText(QUESTION.question)).toBeVisible();
    await user.click(within(question).getByRole('button', { name: '開新分頁' }));
    const field = within(question).getByRole('textbox', { name: '你的回答' });
    expect(field).toHaveValue('開新分頁');
    await user.click(within(question).getByRole('button', { name: '送出回答' }));
    const pending = within(question).getByRole('button', { name: '送出中…' });
    expect(within(question).getByRole('status')).toHaveTextContent('等協作對象停下這一步');
    await user.click(pending);
    await user.keyboard('{Enter}');
    const answers = call.mock.calls.filter(([method]) => method === 'team.answer');
    expect(answers).toEqual([
      ['team.answer', { job: asking.id, question: QUESTION.id, answer: '開新分頁' }],
    ]);
    const current = queryClient
      .getQueryData<TeamJob[]>(queryKeys.teamJobs)
      ?.find((job) => job.id === asking.id) as TeamJob;
    // The daemon answers with the task as it goes on: back in the queue, the question closed.
    const later = new Date(Date.parse(current.updatedAt) + 1000).toISOString();
    settle({ ...current, state: 'queued', question: undefined, updatedAt: later });
    const answered = await within(card).findByRole('region', { name: '已送出的回答' });
    expect(within(answered).getByText('已送出回答給 Personal')).toBeVisible();
    expect(within(answered).getByText('開新分頁')).toBeVisible();
    // Back in the queue: it leaves the top and no row waits on the person any more.
    expect(rowsOf(card).map((row) => row.getAttribute('aria-label'))).not.toContainEqual(
      expect.stringContaining('等你回答'),
    );
    expect(within(card).queryByText('1 個等你回答')).toBeNull();
    unmount();
  });

  it('says under the box when an answer did not go, and keeps what was written', async () => {
    const { user, card, unmount } = await setUp(() =>
      Promise.reject(
        new DaemonError({ code: 'invalid_request', message: 'the task has no such open question' }),
      ),
    );
    const question = within(card).getByRole('region', { name: /Personal 想問你/ });
    await user.click(within(question).getByRole('button', { name: '回答' }));
    await user.type(within(question).getByRole('textbox', { name: '你的回答' }), '目前的分頁');
    await user.click(within(question).getByRole('button', { name: '送出回答' }));
    expect(await within(question).findByText('回答沒有送出')).toBeVisible();
    expect(within(question).getByRole('textbox', { name: '你的回答' })).toHaveValue('目前的分頁');
    unmount();
  });
});
