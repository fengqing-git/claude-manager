import { describe, expect, it } from 'vitest';
import type { CrewTask, CrewWorker } from '@/ipc/types';
import { NeedsWatch, WorkersWatch } from './needsYou';
import { isUnseen, markSeen, resetSeen, useSeenStore } from './seenStore';

const START = Date.parse('2026-12-01T06:00:00.000Z');
const at = (minutes: number) => new Date(START + minutes * 60_000).toISOString();

function task(patch: Partial<CrewTask>): CrewTask {
  return {
    id: 't00001',
    goal: 'o1',
    project: 'g1',
    title: '登入頁',
    memberName: '前端',
    worker: { agent: 'a1cx' },
    workerName: 'Codex',
    state: 'asking',
    next: 'you',
    workspace: 'own',
    input: { isLive: true, canContinue: true },
    createdAt: at(-60),
    since: at(1),
    ...patch,
  };
}

describe('what newly needs the person', () => {
  const question = (id: string, minutes: number) => ({
    id,
    text: '?',
    to: 'you' as const,
    at: at(minutes),
  });

  it('is told once, and again for another question of the same task', () => {
    const watch = new NeedsWatch(START);
    const asks = task({ question: question('q1', 1) });
    expect(watch.isNew(asks)).toBe(true);
    expect(watch.isNew({ ...asks, summary: 'more' })).toBe(false);
    expect(watch.isNew(task({ state: 'working', next: 'member' }))).toBe(false);
    expect(watch.isNew(task({ question: question('q2', 5) }))).toBe(true);
  });

  it('is not what needed them before the app started', () => {
    const watch = new NeedsWatch(START);
    expect(watch.isNew(task({ since: at(-5), question: question('q1', -5) }))).toBe(false);
    const known = task({ id: 't00002', state: 'stopped', since: at(1) });
    watch.know([known]);
    expect(watch.isNew(known)).toBe(false);
  });

  it('says nothing of what is 駕駛員’s to handle', () => {
    expect(new NeedsWatch(START).isNew(task({ state: 'done', next: 'lead' }))).toBe(false);
  });

  it('is a command 駕駛員 passed on since the app started, though it was asked before', () => {
    const watch = new NeedsWatch(START);
    const command = { ...question('q1', -15), to: 'lead' as const, kind: 'command' as const };
    const withLead = task({ since: at(-15), next: 'lead', question: command });
    expect(watch.isNew(withLead)).toBe(false);
    const passedOn = { ...command, passedOn: { at: at(2), advice: { approve: true } } };
    expect(watch.isNew(task({ since: at(-15), question: passedOn }))).toBe(true);
    const before = { ...command, id: 'q2', passedOn: { at: at(-5) } };
    expect(watch.isNew(task({ since: at(-15), question: before }))).toBe(false);
  });
});

describe('a worker that cannot work', () => {
  const worker = (state: CrewWorker['state']): CrewWorker => ({
    worker: { agent: 'a1cx' },
    name: 'Codex',
    kind: 'codex',
    state,
    running: [],
    isLive: true,
  });

  it('is told when it becomes so, not when it was, and not for a rest', () => {
    const watch = new WorkersWatch();
    expect(watch.changed([worker('unavailable')])).toEqual([]);
    expect(watch.changed([worker('ready')])).toEqual([]);
    expect(watch.changed([worker('resting')])).toEqual([]);
    expect(watch.changed([worker('unavailable')])).toHaveLength(1);
    expect(watch.changed([worker('unavailable')])).toEqual([]);
  });
});

describe('what the person has not looked at', () => {
  it('is a result since the first run, until it is opened, and the next one after that', () => {
    resetSeen(START);
    const seen = () => useSeenStore.getState().seen;
    const done = task({ state: 'done', next: 'lead', since: at(2) });
    expect(isUnseen(done, seen())).toBe(true);
    expect(isUnseen(task({ state: 'done', since: at(-2) }), seen())).toBe(false);
    expect(isUnseen(task({ state: 'working', since: at(2) }), seen())).toBe(false);
    markSeen(done);
    expect(isUnseen(done, seen())).toBe(false);
    expect(isUnseen({ ...done, since: at(9) }, seen())).toBe(true);
  });

  it('is not what the person stopped', () => {
    resetSeen(START);
    const stopped = task({ state: 'stopped', since: at(2), stop: { reason: 'by_you' } });
    expect(isUnseen(stopped, useSeenStore.getState().seen)).toBe(false);
  });

  it('is what a plugin stopped: the person did not', () => {
    resetSeen(START);
    const plugin = { id: 'p1', slug: 'tidy', name: 'Tidy' };
    const stopped = task({ state: 'stopped', since: at(2), stop: { reason: 'by_plugin', plugin } });
    expect(isUnseen(stopped, useSeenStore.getState().seen)).toBe(true);
  });
});
