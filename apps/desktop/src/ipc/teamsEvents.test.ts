import { QueryClient } from '@tanstack/react-query';
import { describe, expect, it } from 'vitest';
import { sampleSnapshot } from '@/test/fixtures';
import { applyEvent } from './events';
import { sampleRoleJobs } from './mock/teams/samples';
import { queryKeys } from './queryKeys';
import { applyTeamsEvent, followTeamJob } from './teamsEvents';
import type { JobActivity } from './teamsQueries';
import type { Team, TeamActivityPage, TeamGoal, TeamJob } from './types';

const isInvalid = (client: QueryClient, key: readonly unknown[]) =>
  client.getQueryState(key)?.isInvalidated === true;

function sampleJob(id: string): TeamJob {
  const job = sampleRoleJobs(Date.parse('2026-11-27T14:00:00Z')).find((one) => one.id === id);
  if (!job) throw new Error(`no sample ${id}`);
  return job;
}

const entry = (seq: number) => ({
  seq,
  at: '2026-11-27T14:00:00Z',
  what: { kind: 'started' as const },
});

describe('the role-based teams’ events', () => {
  it('append new activity once, after what was read, and leave an unread feed alone', () => {
    const client = new QueryClient();
    applyTeamsEvent(client, { event: 'teams.activity', data: { team: 'g1', entries: [entry(1)] } });
    expect(client.getQueryData(queryKeys.teamActivity('g1'))).toBeUndefined();
    client.setQueryData<TeamActivityPage>(queryKeys.teamActivity('g1'), {
      team: 'g1',
      entries: [entry(1), entry(2)],
      hasEarlier: false,
    });
    applyTeamsEvent(client, {
      event: 'teams.activity',
      data: { team: 'g1', entries: [entry(2), entry(3)] },
    });
    const page = client.getQueryData<TeamActivityPage>(queryKeys.teamActivity('g1'));
    expect(page?.entries.map((one) => one.seq)).toEqual([1, 2, 3]);
  });

  it('replace a goal whole, as when its lead changed', () => {
    const client = new QueryClient();
    const goal: TeamGoal = {
      id: 'o1',
      team: 'g1',
      title: 'Goal',
      state: 'running',
      chat: { instance: 'a', session: 's' },
      createdAt: '2026-11-27T14:00:00Z',
      updatedAt: '2026-11-27T14:00:00Z',
    };
    client.setQueryData<TeamGoal[]>(queryKeys.teamGoals('g1'), [goal]);
    applyTeamsEvent(client, {
      event: 'teams.goal',
      data: { ...goal, chat: { instance: 'b', session: 's' } },
    });
    expect(client.getQueryData<TeamGoal[]>(queryKeys.teamGoals('g1'))?.[0]?.chat?.instance).toBe(
      'b',
    );
  });

  it('read every team cache again after a reconnect, as an event may have been missed', () => {
    const client = new QueryClient();
    const keys = [
      queryKeys.teams,
      queryKeys.teamWorkers,
      queryKeys.teamGoals('g1'),
      queryKeys.teamMemory('g1'),
      queryKeys.teamActivity('g1'),
      queryKeys.teamJobActivity('g1', 'tcd01'),
      queryKeys.teamHandoff('tcd01'),
      queryKeys.teamRelated('tcd01'),
      queryKeys.teamsProjects('g1'),
      queryKeys.teamsReviewPolicy('g1'),
    ];
    for (const key of keys) client.setQueryData(key, {});
    applyEvent(client, { event: 'snapshot', data: sampleSnapshot() });
    expect(keys.filter((key) => !isInvalid(client, key))).toEqual([]);
  });

  it('read a task’s hands and neighbours again when its member changes, not on each step', () => {
    const client = new QueryClient();
    const job = sampleJob('tcd02');
    client.setQueryData(queryKeys.teamHandoff(job.id), {});
    client.setQueryData(queryKeys.teamRelated(job.id), {});
    const place = job.place ?? { team: 'g1' };
    followTeamJob(client, job, { ...job, place: { ...place, progress: { done: 1, total: 4 } } });
    expect(isInvalid(client, queryKeys.teamHandoff(job.id))).toBe(false);
    followTeamJob(client, job, { ...job, helper: 'someone-else' });
    expect(isInvalid(client, queryKeys.teamHandoff(job.id))).toBe(true);
    expect(isInvalid(client, queryKeys.teamRelated(job.id))).toBe(true);
  });

  it('read a list again when an event comes before its first read lands', () => {
    const client = new QueryClient();
    const team = { id: 'g1', name: 'Old', roles: [] } as unknown as Team;
    void client.fetchQuery({
      queryKey: queryKeys.teams,
      queryFn: () => new Promise<Team[]>(() => undefined),
    });
    applyTeamsEvent(client, { event: 'teams.changed', data: team });
    expect(isInvalid(client, queryKeys.teams)).toBe(true);
  });

  it('keep what an event said over a read that was on its way', async () => {
    const client = new QueryClient();
    const team = { id: 'g1', name: 'Old', roles: [] } as unknown as Team;
    client.setQueryData<Team[]>(queryKeys.teams, [team]);
    let land: (list: Team[]) => void = () => undefined;
    const late = client.fetchQuery({
      queryKey: queryKeys.teams,
      queryFn: () => new Promise<Team[]>((resolve) => (land = resolve)),
      staleTime: 0,
    });
    applyTeamsEvent(client, { event: 'teams.changed', data: { ...team, name: 'New' } });
    land([team]);
    await late.catch(() => undefined);
    expect(client.getQueryData<Team[]>(queryKeys.teams)?.[0]?.name).toBe('New');
  });

  it('forget a removed team: its goals, memory, feed, settings and tasks', () => {
    const client = new QueryClient();
    const job = { ...sampleJob('tcd01'), place: { team: 'g1' } };
    const other = { ...sampleJob('tcd02'), place: { team: 'g2' } };
    client.setQueryData<Team[]>(queryKeys.teams, [
      { id: 'g1' } as unknown as Team,
      { id: 'g2' } as unknown as Team,
    ]);
    client.setQueryData<TeamJob[]>(queryKeys.teamJobs, [job, other]);
    const gone = [
      queryKeys.teamGoals('g1'),
      queryKeys.teamMemory('g1'),
      queryKeys.teamActivity('g1'),
      queryKeys.teamJobActivity('g1', job.id),
      queryKeys.teamsProjects('g1'),
      queryKeys.teamsReviewPolicy('g1'),
      queryKeys.teamHandoff(job.id),
    ];
    for (const key of gone) client.setQueryData(key, {});
    client.setQueryData(queryKeys.teamGoals('g2'), []);
    applyTeamsEvent(client, { event: 'teams.removed', data: { id: 'g1' } });
    expect(client.getQueryData<Team[]>(queryKeys.teams)?.map((one) => one.id)).toEqual(['g2']);
    expect(gone.filter((key) => client.getQueryData(key) !== undefined)).toEqual([]);
    expect(client.getQueryData<TeamJob[]>(queryKeys.teamJobs)?.map((one) => one.id)).toEqual([
      other.id,
    ]);
    expect(client.getQueryData(queryKeys.teamGoals('g2'))).toEqual([]);
  });

  it('add a task’s new feed lines to its story once', () => {
    const client = new QueryClient();
    const key = queryKeys.teamJobActivity('g1', 'tcd01');
    client.setQueryData<JobActivity>(key, {
      entries: [{ ...entry(1), job: 'tcd01' }],
      isComplete: true,
    });
    applyTeamsEvent(client, {
      event: 'teams.activity',
      data: {
        team: 'g1',
        entries: [
          { ...entry(1), job: 'tcd01' },
          { ...entry(2), job: 'tcd02' },
          { ...entry(3), job: 'tcd01' },
        ],
      },
    });
    expect(client.getQueryData<JobActivity>(key)?.entries.map((one) => one.seq)).toEqual([1, 3]);
  });
});

describe('dispatch’s events', () => {
  it('replace the profiles whole, and put a card in its team’s list', () => {
    const client = new QueryClient();
    const profile = {
      worker: { agent: 'a1cx' },
      name: 'Codex',
      engine: 'codex' as const,
      class: 'codex' as const,
      strengths: ['algorithm' as const],
      cost: 'low' as const,
      runsOn: 'mac' as const,
      platforms: ['mac' as const],
    };
    applyTeamsEvent(client, { event: 'teams.profiles', data: [profile] });
    expect(client.getQueryData(queryKeys.teamProfiles)).toEqual([profile]);
    const card = {
      id: 's1abcd',
      team: 'g1',
      jobs: ['t1'],
      action: { type: 'allowBorrowing' as const },
      state: 'open' as const,
      createdAt: '2026-11-27T14:00:00Z',
    };
    // A list not read yet is read afresh instead.
    applyTeamsEvent(client, { event: 'teams.suggestion', data: card });
    expect(client.getQueryData(queryKeys.teamSuggestions('g1'))).toBeUndefined();
    client.setQueryData(queryKeys.teamSuggestions('g1'), []);
    applyTeamsEvent(client, { event: 'teams.suggestion', data: card });
    applyTeamsEvent(client, { event: 'teams.suggestion', data: { ...card, state: 'dismissed' } });
    expect(client.getQueryData(queryKeys.teamSuggestions('g1'))).toEqual([
      { ...card, state: 'dismissed' },
    ]);
  });
});

describe('integration branches’ events', () => {
  const branch = {
    team: 'g1',
    goal: 'o1goal',
    repository: '/repo',
    branch: 'cm/goal/o1goal',
    base: 'a'.repeat(40),
    state: 'idle' as const,
    items: [],
    createdAt: '2026-11-28T10:00:00Z',
    updatedAt: '2026-11-28T10:00:00Z',
  };

  it('put a branch in its team’s list by goal and repository, once', () => {
    const client = new QueryClient();
    const key = queryKeys.teamIntegrations('g1');
    applyTeamsEvent(client, { event: 'teams.integration', data: branch });
    expect(client.getQueryData(key)).toBeUndefined();
    client.setQueryData(key, [branch]);
    applyTeamsEvent(client, { event: 'teams.integration', data: { ...branch, state: 'merging' } });
    applyTeamsEvent(client, {
      event: 'teams.integration',
      data: { ...branch, repository: '/other' },
    });
    const list = client.getQueryData<{ state: string; repository: string }[]>(key);
    expect(list?.map((one) => [one.repository, one.state])).toEqual([
      ['/repo', 'merging'],
      ['/other', 'idle'],
    ]);
  });

  it('turn a list an older daemon had no answer for into the branch it now sends', () => {
    const client = new QueryClient();
    const key = queryKeys.teamIntegrations('g1');
    client.setQueryData(key, null);
    applyTeamsEvent(client, { event: 'teams.integration', data: branch });
    expect(client.getQueryData(key)).toEqual([branch]);
  });

  it('read a task’s history again when its review, merge or escalation moves on', () => {
    const client = new QueryClient();
    const before = sampleJob('tcd03');
    client.setQueryData(queryKeys.teamJobHistory(before.id), { entries: [] });
    const merged: TeamJob = {
      ...before,
      place: {
        ...(before.place as NonNullable<TeamJob['place']>),
        merge: {
          job: before.id,
          state: 'merged',
          commit: 'c',
          queuedAt: before.createdAt,
          at: before.createdAt,
        },
      },
    };
    followTeamJob(client, before, merged);
    expect(isInvalid(client, queryKeys.teamJobHistory(before.id))).toBe(true);
  });
});
