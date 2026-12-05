import { describe, expect, it } from 'vitest';
import type { CrewInboxItem, CrewTask } from '@/ipc/types';
import { draftKeyOf, trayOf } from './inbox';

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
