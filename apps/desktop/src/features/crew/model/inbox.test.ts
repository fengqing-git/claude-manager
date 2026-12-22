import { describe, expect, it } from 'vitest';
import type { CrewInboxItem, CrewTask } from '@/ipc/types';
import { draftKeyOf, needOf, trayOf } from './inbox';

const AT = (minute: number) => `2026-12-01T06:${String(minute).padStart(2, '0')}:00.000Z`;

function task(id: string, patch: Partial<CrewTask> = {}): CrewTask {
  return {
    id,
    goal: 'o1',
    project: 'g1',
    title: id,
    memberName: '後端',
    worker: { account: 'a1' },
    workerName: 'Claude',
    state: 'asking',
    next: 'you',
    workspace: 'own',
    input: { isLive: true, canContinue: true },
    createdAt: AT(0),
    since: AT(5),
    ...patch,
  };
}

const question = (id: string) => ({ id, text: '?', to: 'you', at: AT(1) }) as const;

function item(patch: Partial<CrewInboxItem> & Pick<CrewInboxItem, 'key' | 'kind'>): CrewInboxItem {
  return { at: AT(1), ...patch };
}

describe('the tray', () => {
  it('keys a card by what it asks, so that the next question is a new card', () => {
    expect(draftKeyOf({ key: 'question:t1', kind: 'question', id: 'q2' })).toBe('question:q2');
    expect(draftKeyOf({ key: 'ask:k1', kind: 'report', id: 'k1' })).toBe('ask:k1');
    expect(draftKeyOf({ key: 'menu:o1', kind: 'lead_menu' })).toBe('menu:o1');
  });

  it('takes what a task waits for as one thing, as its row or as a card', () => {
    const needs = (items: CrewInboxItem[], tasks: CrewTask[]) => trayOf(items, tasks).map(needOf);
    const asks = (id: string) => task('t', { question: question(id) });
    const card = item({ key: 'question:t', kind: 'question', id: 'q1', task: 't' });
    expect(needs([card], [asks('q1')])).toEqual(needs([], [asks('q1')]));
    expect(needs([], [asks('q2')])).not.toEqual(needs([], [asks('q1')]));
    const stopped = (minute: number) => task('t', { state: 'stopped', since: AT(minute) });
    expect(needs([], [stopped(6)])).not.toEqual(needs([], [stopped(5)]));
    // What 駕駛員 asks about a task is not what the task waits for.
    const ask = item({ key: 'ask:k1', kind: 'ask', id: 'k1', task: 't' });
    expect(needs([ask], [stopped(5)])).toEqual(['ask:k1', ...needs([], [stopped(5)])]);
  });

  it('puts what 駕駛員 says is urgent first and what can wait last, each the oldest first', () => {
    const entries = trayOf(
      [
        item({ key: 'ask:k1', kind: 'ask', id: 'k1', at: AT(1), urgency: 'low' }),
        item({ key: 'ask:k2', kind: 'ask', id: 'k2', at: AT(2) }),
        item({ key: 'ask:k3', kind: 'ask', id: 'k3', at: AT(4), urgency: 'high' }),
        item({ key: 'ask:k4', kind: 'ask', id: 'k4', at: AT(3), urgency: 'high' }),
      ],
      [task('t', { state: 'done', since: AT(0) })],
    );
    expect(entries.map((entry) => entry.key)).toEqual([
      'ask:k4',
      'ask:k3',
      'task:t',
      'ask:k2',
      'ask:k1',
    ]);
  });

  it('drops what no longer waits and adds the tasks the inbox says nothing of', () => {
    const entries = trayOf(
      [
        item({ key: 'question:a', kind: 'question', task: 'a', id: 'old' }),
        item({ key: 'question:b', kind: 'question', task: 'b', id: 'q1', at: AT(2) }),
        item({ key: 'lineup:l1', kind: 'lineup', at: AT(9) }),
      ],
      [
        task('a', { question: question('new') }),
        task('b', { question: question('q1') }),
        task('c', { state: 'done', since: AT(3) }),
        task('d', { state: 'closed' }),
        task('e', { next: 'lead' }),
      ],
    );
    expect(entries.map((entry) => entry.key)).toEqual([
      'question:q1',
      'task:c',
      'task:a',
      'lineup:l1',
    ]);
  });

  it('leaves out the tasks that wait for a sign-in the tray asks for', () => {
    const worker = { worker: { account: 'a1' }, name: 'Claude' };
    const entries = trayOf(
      [item({ key: 'signIn:a1', kind: 'sign_in', worker })],
      [task('w', { state: 'waiting', wait: { reason: 'resting' } })],
    );
    expect(entries.map((entry) => entry.key)).toEqual(['signIn:a1']);
  });
});
