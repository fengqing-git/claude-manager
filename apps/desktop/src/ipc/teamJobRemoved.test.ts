import { QueryClient } from '@tanstack/react-query';
import { describe, expect, it } from 'vitest';
import { applyEvent } from './events';
import { queryKeys } from './queryKeys';
import type { TeamJob } from './types';

function job(id: string): TeamJob {
  return {
    id,
    leader: 'leader',
    helperName: 'Lucky',
    number: 1,
    priority: 'normal',
    rank: 0,
    folder: '/repo',
    title: id,
    state: 'done',
    branch: `cm/lucky/${id}`,
    worktree: `/repo/.claude/worktrees/cm-lucky-${id}`,
    createdAt: '2026-11-17T08:00:00Z',
    updatedAt: '2026-11-17T08:00:00Z',
  };
}

describe('a deleted task', () => {
  it('leaves the list and takes its report along', () => {
    const client = new QueryClient();
    client.setQueryData(queryKeys.teamJobs, [job('t1'), job('t2')]);
    client.setQueryData(queryKeys.teamReport('t1'), { report: 'x' });
    applyEvent(client, { event: 'team.jobRemoved', data: { id: 't1' } });
    expect(client.getQueryData<TeamJob[]>(queryKeys.teamJobs)?.map((each) => each.id)).toEqual([
      't2',
    ]);
    expect(client.getQueryData(queryKeys.teamReport('t1'))).toBeUndefined();
    applyEvent(client, { event: 'team.jobRemoved', data: { id: 'gone' } });
    expect(client.getQueryData<TeamJob[]>(queryKeys.teamJobs)).toHaveLength(1);
  });

  it('changes nothing before the list was read', () => {
    const client = new QueryClient();
    applyEvent(client, { event: 'team.jobRemoved', data: { id: 't1' } });
    expect(client.getQueryData(queryKeys.teamJobs)).toBeUndefined();
  });
});
