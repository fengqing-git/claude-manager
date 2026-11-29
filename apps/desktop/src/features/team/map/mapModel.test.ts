import { describe, expect, it } from 'vitest';
import type { TeamJob } from '@/ipc/types';
import {
  comparePills,
  dependenciesIn,
  FINISHED_GROUP,
  familyOf,
  foldFinished,
  type GoalMemory,
  layoutKeyOf,
  leaderMap,
  leaderSummaries,
  OTHER_GOAL,
  pickLeader,
  progressOf,
} from './mapModel';
import { LEADER, mapJob } from './mapTestJobs';

const SIGN_IN = '00000000-0000-4000-8000-000000000001';
const DOCS = '00000000-0000-4000-8000-000000000002';

const jobs: TeamJob[] = [
  mapJob('a1', { number: 1, conversation: SIGN_IN, state: 'working' }),
  mapJob('a2', { number: 2, conversation: SIGN_IN, state: 'done' }),
  mapJob('a3', { number: 3, conversation: SIGN_IN, state: 'cancelled' }),
  mapJob('a4', { number: 4, conversation: SIGN_IN, state: 'review', dependsOn: ['a1'] }),
  mapJob('b1', { number: 5, conversation: DOCS, state: 'done' }),
  mapJob('b2', { number: 6, conversation: DOCS, state: 'done' }),
  mapJob('c1', { number: 0, state: 'failed' }),
  mapJob('x1', { number: 7, leader: 'leader-2', conversation: SIGN_IN, state: 'working' }),
];

describe('the task map model', () => {
  it('makes one goal per conversation that handed tasks out, the rest under one goal', () => {
    const map = leaderMap(LEADER, jobs);
    expect(map.goals.map((goal) => goal.key)).toEqual([SIGN_IN, DOCS, OTHER_GOAL]);
    expect(map.goals.map((goal) => goal.tasks.map((task) => task.id))).toEqual([
      ['a1', 'a2', 'a3', 'a4'],
      ['b1', 'b2'],
      ['c1'],
    ]);
    expect(map.goals.at(-1)?.conversation).toBeNull();
    // Another main account's tasks stay on its own map, even from a conversation of the same id.
    expect(map.goals.flatMap((goal) => goal.tasks).some((task) => task.id === 'x1')).toBe(false);
  });

  it('measures progress against every task but the cancelled ones', () => {
    const [signIn, docs, other] = leaderMap(LEADER, jobs).goals;
    expect(signIn && [signIn.done, signIn.total, progressOf(signIn)]).toEqual([1, 3, 1 / 3]);
    expect(signIn?.isFinished).toBe(false);
    expect(docs && [docs.done, docs.total, docs.isFinished]).toEqual([2, 2, true]);
    expect(other && [other.done, other.total, other.isFinished]).toEqual([0, 1, false]);
    const map = leaderMap(LEADER, jobs);
    expect([map.running, map.needsYou, map.done, map.total]).toEqual([1, 1, 3, 6]);
  });

  it('gives every state a family, failures and what waits on the person first', () => {
    const family = (patch: Partial<TeamJob>) => familyOf(mapJob('f', patch));
    expect(family({ state: 'working' })).toBe('running');
    expect(family({ state: 'starting' })).toBe('running');
    expect(family({ state: 'failed' })).toBe('failed');
    expect(family({ state: 'review', conversation: SIGN_IN })).toBe('review');
    // A review no conversation will do waits on the person.
    expect(family({ state: 'review' })).toBe('needsYou');
    expect(family({ state: 'changes_requested' })).toBe('changes');
    expect(family({ state: 'paused' })).toBe('paused');
    expect(family({ state: 'queued' })).toBe('queued');
    expect(family({ state: 'done' })).toBe('done');
    expect(family({ state: 'cancelled' })).toBe('cancelled');
    const question = {
      id: 'q',
      kind: 'decision' as const,
      question: 'Which?',
      askedAt: '2026-11-20T08:00:00Z',
    };
    expect(family({ state: 'waiting_answer', question: { ...question, to: 'owner' } })).toBe(
      'needsYou',
    );
    // A question for the main account is part of the work under way.
    expect(family({ state: 'waiting_answer', question: { ...question, to: 'main' } })).toBe(
      'running',
    );
    expect(family({ state: 'queued', waiting: { reason: 'no_eligible_worker' } })).toBe('needsYou');
  });

  it('keeps goals in the order first seen, whatever their counts or pruned tasks', () => {
    const memory: GoalMemory = new Map();
    const first = leaderMap(LEADER, jobs, undefined, memory).goals.map((goal) => goal.key);
    // Every sign-in task so far is pruned, a new one comes, and the docs grow: the order holds.
    const later = [
      ...jobs.filter((job) => !job.id.startsWith('a')),
      mapJob('a9', { number: 11, conversation: SIGN_IN, state: 'working' }),
      mapJob('b3', { number: 9, conversation: DOCS, state: 'working' }),
      mapJob('b4', { number: 10, conversation: DOCS, state: 'working' }),
    ];
    expect(leaderMap(LEADER, later, undefined, memory).goals.map((goal) => goal.key)).toEqual(
      first,
    );
    expect(leaderMap(LEADER, later).goals.map((goal) => goal.key)).toEqual([
      DOCS,
      SIGN_IN,
      OTHER_GOAL,
    ]);
    // Without the memory, the same input gives the same order every time.
    expect(leaderMap(LEADER, later).goals.map((goal) => goal.key)).toEqual(
      leaderMap(LEADER, [...later].reverse()).goals.map((goal) => goal.key),
    );
  });

  it('opens on the account remembered, else the one with the most running', () => {
    const summaries = leaderSummaries(jobs, ['leader-2', LEADER]);
    expect(summaries.map((summary) => [summary.leader, summary.running, summary.tasks])).toEqual([
      ['leader-2', 1, 1],
      [LEADER, 1, 7],
    ]);
    expect(pickLeader(summaries, null)).toBe('leader-2');
    expect(pickLeader(summaries, LEADER)).toBe(LEADER);
    expect(pickLeader(summaries, 'gone')).toBe('leader-2');
    expect(pickLeader([], null)).toBeNull();
  });

  it('orders pills by what moves first, the ended last and newest first', () => {
    const goal = leaderMap(
      LEADER,
      [
        mapJob('q', { number: 1, state: 'queued' }),
        mapJob('d1', { number: 2, state: 'done', runEndedAt: '2026-11-20T09:00:00Z' }),
        mapJob('r', { number: 3, state: 'review' }),
        mapJob('w', { number: 4, state: 'working' }),
        mapJob('d2', { number: 5, state: 'done', runEndedAt: '2026-11-20T10:00:00Z' }),
        mapJob('f', { number: 6, state: 'failed' }),
      ].map((job) => ({ ...job, conversation: SIGN_IN })),
    ).goals[0];
    expect([...(goal?.tasks ?? [])].sort(comparePills).map((task) => task.id)).toEqual([
      'w',
      'f',
      'r',
      'q',
      'd2',
      'd1',
    ]);
  });

  it('draws the dependencies between tasks both on the map', () => {
    const map = leaderMap(LEADER, [
      ...jobs,
      mapJob('a5', { number: 8, conversation: SIGN_IN, dependsOn: ['a4', 'gone'] }),
    ]);
    expect(dependenciesIn(map).map((edge) => edge.key)).toEqual(['a1>a4', 'a4>a5']);
  });

  it('sorts each goal into pill order once, as comparePills would', () => {
    const goal = leaderMap(LEADER, [
      mapJob('q', { number: 1, state: 'queued' }),
      mapJob('d1', { number: 2, state: 'done', runEndedAt: '2026-11-20T09:00:00Z' }),
      mapJob('w2', { number: 3, state: 'working', runStartedAt: '2026-11-20T09:30:00Z' }),
      mapJob('w1', { number: 4, state: 'working', runStartedAt: '2026-11-20T09:10:00Z' }),
      mapJob('d2', { number: 5, state: 'done', runEndedAt: '2026-11-20T10:00:00Z' }),
    ]).goals[0];
    expect(goal?.pillOrder.map((task) => task.id)).toEqual(
      [...(goal?.tasks ?? [])].sort(comparePills).map((task) => task.id),
    );
  });

  it('folds two or more finished goals into one group, which can show them again', () => {
    const goals = leaderMap(LEADER, [
      mapJob('a', { number: 1, conversation: SIGN_IN, state: 'done' }),
      mapJob('b', { number: 2, conversation: DOCS, state: 'cancelled' }),
      mapJob('c', { number: 3, state: 'working' }),
    ]).goals;
    const folded = foldFinished(goals, false);
    expect(folded.map((goal) => goal.key)).toEqual([OTHER_GOAL, FINISHED_GROUP]);
    expect(folded.at(-1)).toMatchObject({ folded: 2, done: 1, total: 1, isFinished: true });
    expect(foldFinished(goals, true).map((goal) => goal.key)).toEqual([
      SIGN_IN,
      DOCS,
      OTHER_GOAL,
      FINISHED_GROUP,
    ]);
    // The goal open as a mind map stays out of the group; one finished goal alone stays too.
    expect(foldFinished(goals, false, SIGN_IN).map((goal) => goal.key)).toEqual([
      SIGN_IN,
      DOCS,
      OTHER_GOAL,
    ]);
  });

  it('keeps the layout key when only a step changes, and changes it with a state', () => {
    const before = leaderMap(LEADER, jobs).goals;
    const stepped = jobs.map((job) =>
      job.id === 'a1' ? { ...job, step: 'Edit src/next.ts' } : job,
    );
    expect(layoutKeyOf(leaderMap(LEADER, stepped).goals)).toBe(layoutKeyOf(before));
    const ended = jobs.map((job) => (job.id === 'a1' ? { ...job, state: 'done' as const } : job));
    expect(layoutKeyOf(leaderMap(LEADER, ended).goals)).not.toBe(layoutKeyOf(before));
  });
});
