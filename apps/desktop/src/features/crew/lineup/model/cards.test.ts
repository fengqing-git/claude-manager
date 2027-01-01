import { describe, expect, it } from 'vitest';
import {
  crewIds,
  sampleGoals,
  sampleProjects,
  sampleTasks,
  sampleWorkers,
} from '@/ipc/mock/crew/samples';
import type { CrewMember, CrewTask, CrewWorker } from '@/ipc/types';
import type { ShownWorker } from '../../model/signIns';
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
  patch: Partial<ShownWorker> | null = {},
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

  it('rests for its model family alone while its agent works on, and only the cards in it', () => {
    const until = new Date(NOW + 65 * 60_000).toISOString();
    const familyRests = [
      { family: 'Claude/GPT', until, cards: [crewIds.test], others: ['Gemini'] },
    ];
    const working: Partial<ShownWorker> = { state: 'ready', until: undefined, familyRests };
    expect(look(member(crewIds.test), working)).toMatchObject({
      state: 'resting',
      waiting: 3,
      line: { kind: 'resting', until, family: { name: 'Claude/GPT', others: ['Gemini'] } },
    });
    // Another card of the same agent, whose tasks run in Gemini, goes on as it was.
    expect(look(member(crewIds.test, { id: 'm9gemi' }), working)).toMatchObject({
      state: 'ready',
      line: { kind: 'ready' },
    });
  });

  it('says of a family’s rest only what it knows, and lets its worker’s rest or a hold come first', () => {
    const familyRests = [
      {
        family: 'Claude/GPT',
        until: new Date(NOW - 60_000).toISOString(),
        cards: [crewIds.test],
      },
    ];
    expect(look(member(crewIds.test), { state: 'ready', familyRests }).line).toEqual({
      kind: 'resting',
      family: { name: 'Claude/GPT', others: [] },
    });
    expect(look(member(crewIds.test), { familyRests }).line).not.toHaveProperty('family');
    expect(
      look(member(crewIds.test, { isHeld: true }), { state: 'ready', familyRests }).state,
    ).toBe('held');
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

  it('tells what its sign-in comes to where that has not ended', () => {
    const out = { state: 'unavailable', problem: 'signed_out', trouble: 'desktop_api' } as const;
    expect(look(member(crewIds.research), out).line).toEqual({
      kind: 'problem',
      problem: 'signed_out',
      trouble: 'desktop_api',
    });
  });

  it('held wins over everything, and still counts what it finishes', () => {
    expect(look(member(crewIds.backend, { isHeld: true }))).toMatchObject({
      state: 'held',
      running: 2,
      line: { kind: 'held', running: 2 },
    });
  });

  it('keeps which plugin holds it; none where the person does', () => {
    const plugin = { id: 'p1', slug: 'tidy', name: 'Tidy' };
    expect(look(member(crewIds.backend, { isHeld: true, heldBy: plugin })).line).toEqual({
      kind: 'held',
      running: 2,
      by: plugin,
    });
    expect(look(member(crewIds.backend, { isHeld: true })).line).toEqual({
      kind: 'held',
      running: 2,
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

describe('what a card says it is stuck on', () => {
  const AT = new Date(NOW - 30 * 60_000).toISOString();
  const research = member(crewIds.research);

  function taskOf(
    id: string,
    patch: Partial<CrewTask> & Pick<CrewTask, 'state' | 'next'>,
  ): CrewTask {
    return {
      id,
      goal: 'o1role',
      project: crewIds.app,
      title: id,
      member: crewIds.research,
      memberName: research.name,
      worker: research.worker,
      workerName: research.workerName,
      workspace: 'own',
      input: { isLive: true, canContinue: true },
      createdAt: AT,
      since: AT,
      ...patch,
    };
  }

  const toLead = taskOf('tlead', {
    state: 'asking',
    next: 'lead',
    question: { id: 'q8', text: 'May I?', to: 'lead', at: AT, kind: 'command', command: 'pnpm i' },
  });
  const toYou = taskOf('tyou', {
    state: 'asking',
    next: 'you',
    question: { id: 'q9', text: 'Which one?', to: 'you', at: AT },
  });
  const atWork = taskOf('twork', { state: 'working', next: 'member', title: '寫測試' });
  const onFile = taskOf('tfile', {
    state: 'waiting',
    next: 'itself',
    since: new Date(NOW - 5 * 60_000).toISOString(),
    wait: { reason: 'condition', condition: { kind: 'files', paths: ['/a/a.done', '/a/b.done'] } },
  });
  const onTime = taskOf('ttime', {
    state: 'waiting',
    next: 'itself',
    since: new Date(NOW - 50 * 60_000).toISOString(),
    wait: { reason: 'condition', condition: { kind: 'time', at: AT } },
  });

  it('says where its first task stands in the build queue, beside its title', () => {
    const at = (id: string) =>
      tasks.map((each) => (each.id === id ? { ...each, buildQueue: 2 } : each));
    expect(look(member(crewIds.backend), {}, at('t00003')).line).toEqual({
      kind: 'doing',
      title: '登入狀態與權杖更新',
      more: 1,
      buildQueue: 2,
    });
    // Another task's place is not the one the card shows.
    expect(look(member(crewIds.backend), {}, at('t00004')).line).toEqual({
      kind: 'doing',
      title: '登入狀態與權杖更新',
      more: 1,
    });
  });

  it('says a task waits for the lead to decide on a command while nothing is at work', () => {
    expect(look(research, {}, [toLead])).toMatchObject({
      state: 'ready',
      line: { kind: 'approval' },
    });
    // A question for the lead that runs nothing says no more than that it is free.
    const question = { id: 'q7', text: 'Which way?', to: 'lead', at: AT } as const;
    expect(look(research, {}, [{ ...toLead, question }]).line).toEqual({ kind: 'ready' });
    expect(look(research, {}, [toLead, atWork]).line).toMatchObject({
      kind: 'doing',
      title: '寫測試',
    });
    expect(look(research, {}, [toLead, toYou]).line).toEqual({ kind: 'asking' });
  });

  it('says what its tasks wait for, the longest waiting first, while nothing is at work', () => {
    expect(look(research, {}, [onFile, onTime])).toMatchObject({
      state: 'ready',
      line: { kind: 'condition', condition: { kind: 'time', at: AT }, more: 1 },
    });
    expect(look(research, {}, [onFile]).line).toEqual({
      kind: 'condition',
      condition: { kind: 'files', paths: ['/a/a.done', '/a/b.done'] },
      more: 0,
    });
    expect(look(research, {}, [onFile, toLead]).line).toEqual({ kind: 'approval' });
    expect(look(research, {}, [onFile, atWork]).line).toMatchObject({ kind: 'doing' });
  });

  it('still says first that it is held, gone or resting', () => {
    const stuck = [onFile, toLead];
    expect(look(member(crewIds.research, { isHeld: true }), {}, stuck).line.kind).toBe('held');
    expect(look(research, null, stuck).line).toEqual({ kind: 'problem', problem: 'gone' });
    expect(look(research, { state: 'resting' }, stuck).line.kind).toBe('resting');
  });
});

describe('who a new card starts with', () => {
  it('is someone free with no card here, else whoever leads', () => {
    const first = firstWorker(workers, [member(crewIds.lead)]);
    expect(first?.name).toBe('Research');
    expect(firstWorker(workers, members)?.name).toBe('Personal');
  });

  it('is an account’s Antigravity only where nobody else is free', () => {
    const agy = { ...workers[0], worker: { antigravity: 'x' }, name: 'Agy', state: 'ready' };
    const first = (others: CrewWorker[]) => firstWorker([agy as CrewWorker, ...others], [])?.name;
    expect(first(workers)).toBe(firstWorker(workers, [])?.name);
    const none = workers.map((worker) => ({ ...worker, state: 'unavailable' as const }));
    expect(first(none)).toBe('Agy');
  });
});
