import { act, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { applyEvent, isLaterJob, mergeJobs, upsertJob } from './events';
import { createMockConnection } from './mock';
import { useTeamJobAction } from './mutations';
import { queryKeys } from './queryKeys';
import type { TeamJob } from './types';

const BASE: TeamJob = {
  id: 't1aa',
  leader: 'leader',
  agent: 'a1cx',
  helperName: 'Codex',
  number: 1,
  priority: 'normal',
  rank: 0,
  folder: '/repo',
  title: 'Fast stopper',
  state: 'working',
  branch: 'cm/codex/t1aa',
  worktree: '/repo/.claude/worktrees/cm-codex-t1aa',
  createdAt: '2026-11-13T08:00:00Z',
  updatedAt: '2026-11-13T08:00:00Z',
};
const at = (state: TeamJob['state'], updatedAt: string): TeamJob => ({ ...BASE, state, updatedAt });
const pausing = at('pausing', '2026-11-13T08:05:00.000100Z');
const paused = at('paused', '2026-11-13T08:05:00.000200Z');

describe('a task’s later word', () => {
  it('wins whichever arrives first, down to the microsecond', () => {
    expect(upsertJob(upsertJob([BASE], paused), pausing)[0]?.state).toBe('paused');
    expect(upsertJob(upsertJob([BASE], pausing), paused)[0]?.state).toBe('paused');
    expect(isLaterJob(paused, pausing)).toBe(true);
    expect(isLaterJob(pausing, paused)).toBe(false);
  });

  it('at the very same time, goes to the further state', () => {
    const sameTime = '2026-11-13T08:05:00Z';
    expect(upsertJob([at('paused', sameTime)], at('pausing', sameTime))[0]?.state).toBe('paused');
    expect(upsertJob([at('pausing', sameTime)], at('paused', sameTime))[0]?.state).toBe('paused');
  });

  it('survives a list that was read before it', () => {
    const cached = [paused, at('working', '2026-11-13T08:01:00Z')].map((job, index) =>
      index === 1 ? { ...job, id: 't2bb' } : job,
    );
    const stale = [pausing, { ...at('done', '2026-11-13T08:06:00Z'), id: 't2bb' }];
    const merged = mergeJobs(cached, stale);
    expect(merged.map((job) => [job.id, job.state])).toEqual([
      ['t1aa', 'paused'],
      ['t2bb', 'done'],
    ]);
    expect(mergeJobs(cached, [pausing]).map((job) => job.id)).toEqual(['t1aa']);
  });
});

function Pause({ method }: { method: 'team.pause' | 'team.resume' }) {
  const action = useTeamJobAction(method);
  return (
    <button type="button" onClick={() => action.mutate({ job: BASE.id })}>
      go
    </button>
  );
}

function setup(
  answer: (applyLater: () => void) => Promise<TeamJob>,
  method: 'team.pause' | 'team.resume' = 'team.pause',
) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const real = connection.client.call.bind(connection.client);
  const result = renderWithProviders(<Pause method={method} />, { connection });
  const { queryClient } = result;
  queryClient.setQueryData(queryKeys.teamJobs, [BASE]);
  vi.spyOn(connection.client, 'call').mockImplementation(((name: string, params: never) =>
    name === method
      ? answer(() => applyEvent(queryClient, { event: 'team.job', data: paused }))
      : real(name as never, params)) as never);
  const state = () => queryClient.getQueryData<TeamJob[]>(queryKeys.teamJobs)?.[0]?.state;
  return { ...result, state };
}

describe('pausing a task that stops at once', () => {
  it('keeps 已暫停 when the event beats the answer', async () => {
    const { user, state, unmount } = setup(async (event) => {
      event();
      return pausing;
    });
    await user.click(await screen.findByRole('button', { name: 'go' }));
    await waitFor(() => expect(state()).toBe('paused'));
    await act(async () => {});
    expect(state()).toBe('paused');
    unmount();
  });

  it('moves on to 已暫停 when the answer beats the event', async () => {
    let sendEvent = () => {};
    const { user, state, unmount } = setup(async (event) => {
      sendEvent = event;
      return pausing;
    });
    await user.click(await screen.findByRole('button', { name: 'go' }));
    await waitFor(() => expect(state()).toBe('pausing'));
    act(() => sendEvent());
    expect(state()).toBe('paused');
    unmount();
  });

  it('lets a resume answer replace the older paused', async () => {
    const starting = at('starting', '2026-11-13T08:06:00Z');
    const { user, state, queryClient, unmount } = setup(async () => starting, 'team.resume');
    queryClient.setQueryData(queryKeys.teamJobs, [paused]);
    await user.click(await screen.findByRole('button', { name: 'go' }));
    await waitFor(() => expect(state()).toBe('starting'));
    unmount();
  });
});
