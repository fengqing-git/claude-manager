import { QueryClient } from '@tanstack/react-query';
import { describe, expect, it, vi } from 'vitest';
import { ids } from '@/test/fixtures';
import { applyEvent, upsertJob } from './events';
import { queryKeys } from './queryKeys';
import type { TeamJob } from './types';

function job(id: string, minute: number, patch: Partial<TeamJob> = {}): TeamJob {
  const at = `2026-11-13T08:${String(minute).padStart(2, '0')}:00Z`;
  return {
    id,
    leader: ids.work,
    helper: ids.personal,
    helperName: 'Personal',
    number: 1,
    priority: 'normal',
    rank: 0,
    folder: '/repo',
    title: id,
    state: 'working',
    branch: `cm/personal/${id}`,
    worktree: `/repo/.claude/worktrees/cm-personal-${id}`,
    createdAt: at,
    updatedAt: at,
    ...patch,
  };
}

describe('team events', () => {
  it('replace a known task in place and put a new one first', () => {
    const list = [job('t2bb', 20), job('t1aa', 10)];
    expect(upsertJob(list, job('t1aa', 10, { state: 'done' })).map((j) => [j.id, j.state])).toEqual(
      [
        ['t2bb', 'working'],
        ['t1aa', 'done'],
      ],
    );
    expect(upsertJob(list, job('t3cc', 30)).map((j) => j.id)).toEqual(['t3cc', 't2bb', 't1aa']);
  });

  it('keep the task list and each account’s setting current', () => {
    const client = new QueryClient();
    client.setQueryData(queryKeys.teamJobs, [job('t1aa', 10)]);
    applyEvent(client, { event: 'team.job', data: job('t1aa', 10, { state: 'paused' }) });
    applyEvent(client, {
      event: 'team.changed',
      data: {
        instance: ids.work,
        enabled: true,
        helpers: [ids.personal],
        agents: [],
        factoryRunning: true,
      },
    });
    expect(client.getQueryData<TeamJob[]>(queryKeys.teamJobs)?.[0]?.state).toBe('paused');
    expect(client.getQueryData(queryKeys.team(ids.work))).toEqual({
      instance: ids.work,
      enabled: true,
      helpers: [ids.personal],
      agents: [],
      factoryRunning: true,
    });
  });

  it('read the whole list afresh rather than start one from a single task', () => {
    const client = new QueryClient();
    const invalidate = vi.spyOn(client, 'invalidateQueries');
    applyEvent(client, { event: 'team.job', data: job('t1aa', 10) });
    expect(client.getQueryData(queryKeys.teamJobs)).toBeUndefined();
    expect(invalidate).toHaveBeenCalledWith({ queryKey: queryKeys.teamJobs });
  });
});
