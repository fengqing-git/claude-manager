import { describe, expect, it } from 'vitest';
import {
  crewIds,
  sampleGoals,
  sampleProjects,
  sampleTasks,
  sampleWorkers,
} from '@/ipc/mock/crew/samples';
import type { CrewMember, CrewTask, CrewWorker } from '@/ipc/types';
import { workerOf } from '../../model/workers';
import { firstWorker, lookOf } from './cards';

const NOW = Date.parse('2026-12-01T12:00:00Z');
const members = sampleProjects(NOW)[0]?.members ?? [];
const workers = sampleWorkers(NOW);
const tasks = sampleTasks(NOW);
const goals = sampleGoals(NOW);

function member(id: string, patch: Partial<CrewMember> = {}): CrewMember {
  const found = members.find((each) => each.id === id);
  if (!found) throw new Error(`no member ${id}`);
  return { ...found, ...patch };
}

function look(
  card: CrewMember,
  patch: Partial<CrewWorker> | null = {},
  its: readonly CrewTask[] = tasks,
) {
  const worker = workerOf(workers, card.worker);
  return lookOf({
    member: card,
    worker: patch === null || !worker ? null : { ...worker, ...patch },
    tasks: its,
    goals,
    now: NOW,
  });
}

describe('how a card stands', () => {
  it('counts its own working tasks against its own seats', () => {
    const looks = look(member(crewIds.backend));
    expect(looks).toMatchObject({ state: 'working', running: 2, seats: 4 });
    expect(looks.line).toEqual({ kind: 'doing', title: '登入狀態與權杖更新', more: 1 });
  });

  it('is free when its worker works on other cards only', () => {
    const looks = look(member(crewIds.research), { state: 'working', running: ['t1', 't2'] });
    expect(looks).toMatchObject({ state: 'ready', running: 0, line: { kind: 'ready' } });
  });

  it('says first that a task of it waits for the person', () => {
    expect(look(member(crewIds.frontend))).toMatchObject({
      state: 'working',
      running: 1,
      line: { kind: 'asking' },
    });
  });

  it('counts a lead’s goals under way', () => {
    const looks = look(member(crewIds.lead));
    expect(looks).toMatchObject({ state: 'working', running: 2 });
    expect(looks.line).toMatchObject({ kind: 'doing', title: '桌面版捲動卡頓', more: 1 });
  });

  it('rests until its worker is back, and tells how many tasks wait for that', () => {
    const until = new Date(NOW + 60_000).toISOString();
    expect(look(member(crewIds.test), { state: 'resting', until })).toMatchObject({
      state: 'resting',
      waiting: 3,
      line: { kind: 'resting', until },
    });
    // A time that passed says nothing.
    const past = new Date(NOW - 60_000).toISOString();
    expect(look(member(crewIds.test), { state: 'resting', until: past }).line).toEqual({
      kind: 'resting',
    });
  });

  it('names what keeps it from working, or that it is gone', () => {
    expect(
      look(member(crewIds.research), { state: 'unavailable', problem: 'signed_out' }),
    ).toMatchObject({ state: 'unavailable', line: { kind: 'problem', problem: 'signed_out' } });
    expect(look(member(crewIds.research), null)).toMatchObject({
      state: 'unavailable',
      line: { kind: 'problem', problem: 'gone' },
    });
  });

  it('held wins over everything, and still counts what it finishes', () => {
    expect(look(member(crewIds.backend, { isHeld: true }))).toMatchObject({
      state: 'held',
      running: 2,
      line: { kind: 'held', running: 2 },
    });
  });

  it('is unknown until the workers are read', () => {
    expect(
      lookOf({
        member: member(crewIds.docs, { isHeld: false }),
        worker: undefined,
        tasks,
        goals,
        now: NOW,
      }).state,
    ).toBe('unknown');
  });
});

describe('who a new card starts with', () => {
  it('is someone free with no card here, else whoever leads', () => {
    const first = firstWorker(workers, [member(crewIds.lead)]);
    expect(first?.name).toBe('Research');
    expect(firstWorker(workers, members)?.name).toBe('Personal');
  });
});
