import { describe, expect, it } from 'vitest';
import { canWrite, isReadOnlyForAll, taskShareOf, writersOf } from './access';

describe('folder access', () => {
  const folder = { instances: ['work', 'personal', 'research'], readOnly: ['personal'] };

  it('lets every account that sees a folder change it, unless it only reads', () => {
    expect(canWrite(folder, 'work')).toBe(true);
    expect(canWrite(folder, 'personal')).toBe(false);
    expect(canWrite(folder, 'client-a')).toBe(false);
    expect(writersOf(folder)).toEqual(['work', 'research']);
  });

  it('calls a folder read-only for all only when it is shared and nobody may change it', () => {
    expect(isReadOnlyForAll(folder)).toBe(false);
    expect(isReadOnlyForAll({ instances: ['work'], readOnly: ['work'] })).toBe(true);
    expect(isReadOnlyForAll({ instances: [], readOnly: [] })).toBe(false);
  });

  it('names the task that changed an account’s access while the account keeps it', () => {
    const share = {
      instance: 'research',
      change: 'shared' as const,
      leader: 'work',
      job: 'tabc1',
      label: '登入頁',
      at: '2026-11-23T11:40:00Z',
    };
    const shared = { ...folder, sharedForTasks: [share] };
    expect(taskShareOf(shared, 'research')).toEqual(share);
    expect(taskShareOf(shared, 'work')).toBeUndefined();
    expect(taskShareOf({ ...shared, instances: ['work'] }, 'research')).toBeUndefined();
    expect(taskShareOf(folder, 'research')).toBeUndefined();
  });
});
