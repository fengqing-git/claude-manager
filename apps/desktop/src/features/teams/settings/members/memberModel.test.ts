import { describe, expect, it } from 'vitest';
import type { TeamWorkerView } from '@/ipc/types';
import { clampConcurrency, moved, quotaOf, settingsOf, shortTime, workerKey } from './memberModel';

const NOW = Date.parse('2026-11-27T10:00:00');

function view(patch: Partial<TeamWorkerView>): TeamWorkerView {
  return {
    worker: { account: 'w' },
    name: 'Work',
    kind: 'account',
    state: 'available',
    running: [],
    assignments: [],
    ...patch,
  };
}

describe('a role’s members', () => {
  it('key a worker the same in every role and team', () => {
    expect(workerKey({ account: 'a1' })).toBe('account:a1');
    expect(workerKey({ agent: 'x' })).toBe('agent:x');
  });

  it('keep their own model and effort when the list is saved again', () => {
    const work = { worker: { account: 'w' }, name: 'Work', concurrency: 2, running: 1 };
    expect(
      settingsOf([
        { ...work, model: 'opus', effort: 'high' },
        { ...work, worker: { agent: 'x' }, model: 'gpt-a' },
        work,
      ]),
    ).toEqual([
      { worker: { account: 'w' }, concurrency: 2, model: 'opus', effort: 'high' },
      { worker: { agent: 'x' }, concurrency: 2, model: 'gpt-a' },
      { worker: { account: 'w' }, concurrency: 2 },
    ]);
  });

  it('move in the switching order and keep concurrency within the daemon’s bounds', () => {
    expect(moved(['a', 'b', 'c', 'd'], 3, 0)).toEqual(['d', 'a', 'b', 'c']);
    expect(moved(['a', 'b', 'c'], 0, 2)).toEqual(['b', 'c', 'a']);
    expect(clampConcurrency(0)).toBe(1);
    expect(clampConcurrency(5000)).toBe(1024);
    expect(clampConcurrency(Number.NaN)).toBe(1);
  });

  it('read each usage window as a bar: spent, nearly spent, or not read', () => {
    const windows = [
      { window: 'five_hour' as const, usedPercent: 100, isLimited: true, observedAt: '' },
      { window: 'weekly' as const, usedPercent: 96, observedAt: '' },
    ];
    expect(quotaOf(view({ windows }), 'five_hour', NOW)).toEqual({
      window: 'five_hour',
      percent: 100,
      tone: 'limited',
    });
    expect(quotaOf(view({ windows }), 'weekly', NOW).tone).toBe('warn');
    expect(quotaOf(view({}), 'weekly', NOW).percent).toBeNull();
    const reset = [
      {
        window: 'weekly' as const,
        usedPercent: 50,
        resetsAt: '2026-11-26T00:00:00Z',
        observedAt: '',
      },
    ];
    expect(quotaOf(view({ windows: reset }), 'weekly', NOW).percent).toBeNull();
  });

  it('say when a member is back as briefly as the table allows', () => {
    const plain = (text: string) => text.replace(/\s+/gu, ' ');
    expect(shortTime('2026-11-27T18:40:00', NOW, 'zh-TW')).toBe('18:40');
    expect(plain(shortTime('2026-11-30T08:00:00', NOW, 'zh-TW'))).toBe('週一 08:00');
    expect(plain(shortTime('2026-12-12T08:00:00', NOW, 'zh-TW'))).toBe('12/12 08:00');
  });
});
