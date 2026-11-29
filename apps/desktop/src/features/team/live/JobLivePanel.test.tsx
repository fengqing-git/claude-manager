import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import type { TeamJob, TeamTranscript, TeamTranscriptQuery } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { JobLivePanel } from './JobLivePanel';

const JOB: TeamJob = {
  id: 't9z1',
  leader: ids.work,
  number: 1,
  priority: 'normal',
  rank: 0,
  folder: '/Users/me/app',
  helper: ids.personal,
  helperName: 'Lucky',
  title: 'Fix the login form',
  state: 'working',
  branch: 'cm/lucky/t9z1',
  worktree: '/repo/.claude/worktrees/cm-lucky-t9z1',
  createdAt: '2026-11-17T08:00:00Z',
  updatedAt: '2026-11-17T08:00:00Z',
};

function setup() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const queries: TeamTranscriptQuery[] = [];
  const call = connection.client.call.bind(connection.client);
  vi.spyOn(connection.client, 'call').mockImplementation((async (method: string, params: never) => {
    if (method !== 'team.transcript') return call(method as never, params);
    queries.push(params);
    return {
      job: JOB.id,
      events: [
        {
          seq: 1,
          at: '2026-11-17T08:00:01Z',
          item: { kind: 'text', text: 'Reading the form first.' },
        },
      ],
      next: 2,
      first: 1,
      hasEarlier: false,
      hasLater: false,
      input: { isLive: true, canContinue: true },
    } satisfies TeamTranscript;
  }) as never);
  return { ...renderWithProviders(<JobLivePanel job={JOB} />, { connection }), queries };
}

describe('the live activity on a task’s card', () => {
  it('stays folded and reads nothing until asked, then follows the helper', async () => {
    const { user, queries, unmount } = setup();
    const toggle = await screen.findByRole('button', { name: '即時過程' });
    expect(toggle).toHaveAttribute('aria-expanded', 'false');
    expect(queries).toEqual([]);
    await user.click(toggle);
    expect(toggle).toHaveAttribute('aria-expanded', 'true');
    const log = await screen.findByRole('log', { name: 'Lucky 的工作過程' });
    expect(await within(log).findByText('Reading the form first.')).toBeVisible();
    expect(queries).toEqual([{ job: JOB.id, limit: 400 }]);
    unmount();

    // Left open, it opens again next time.
    setup();
    expect(await screen.findByRole('button', { name: '即時過程' })).toHaveAttribute(
      'aria-expanded',
      'true',
    );
  });

  it('leads to the task on the board', async () => {
    const { user, router } = setup();
    await user.click(await screen.findByRole('button', { name: '即時過程' }));
    await user.click(await screen.findByRole('button', { name: '在協作頁開啟' }));
    await waitFor(() => expect(router.state.location.pathname).toBe('/team'));
    expect(router.state.location.search).toMatchObject({ tab: 'board', job: JOB.id });
  });
});
