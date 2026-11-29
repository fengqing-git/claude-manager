import { describe, expect, it } from 'vitest';
import type { FolderView } from '@/ipc/types';
import { diskName, folderProblem } from './problems';

const SINCE = '2026-11-25T08:05:00Z';

function folder(changes: Partial<FolderView>): FolderView {
  return {
    id: '0192f7a0-0003-7000-8000-000000000001',
    path: '/Volumes/MantouSSD/steamed-bun',
    instances: [],
    readOnly: [],
    state: 'ok',
    createdAt: SINCE,
    ...changes,
  };
}

describe('folderProblem', () => {
  it('has nothing to say about a folder that is fine', () => {
    expect(folderProblem(folder({}), false)).toBeNull();
  });

  it('tells a refusal by macOS from the folder’s own permissions and an unknown failure', () => {
    const kind = (cause?: 'refused' | 'noPermission') =>
      folderProblem(folder({ state: 'inaccessible', issue: cause ? { cause } : {} }), false)?.kind;
    expect(kind('refused')).toBe('refused');
    expect(kind('noPermission')).toBe('noPermission');
    expect(kind()).toBe('inaccessible');
  });

  it('keeps one kind for every folder Windows can’t open', () => {
    const refused = folder({ state: 'inaccessible', issue: { cause: 'noPermission' } });
    expect(folderProblem(refused, true)?.kind).toBe('inaccessible');
  });

  it('names the disk that is not connected, and only for a disk under /Volumes', () => {
    const gone = folderProblem(
      folder({ state: 'missing', issue: { cause: 'diskMissing' } }),
      false,
    );
    expect(gone).toEqual({ kind: 'diskMissing', disk: 'MantouSSD' });
    const elsewhere = folder({
      path: '/Users/me/app',
      state: 'missing',
      issue: { cause: 'diskMissing' },
    });
    expect(folderProblem(elsewhere, false)?.kind).toBe('missing');
  });

  it('waits out only the problems that can go away by themselves', () => {
    const issue = { unreachableSince: SINCE };
    const since = (changes: Partial<FolderView>) =>
      folderProblem(folder({ ...changes, issue: { ...issue, ...changes.issue } }), false)?.since;
    expect(since({ state: 'inaccessible', issue: { cause: 'refused' } })).toBe(SINCE);
    expect(since({ state: 'inaccessible' })).toBe(SINCE);
    expect(since({ state: 'missing', issue: { cause: 'diskMissing' } })).toBe(SINCE);
    expect(since({ state: 'missing' })).toBeUndefined();
    expect(since({ state: 'changed' })).toBeUndefined();
  });

  it('keeps the system error for the details', () => {
    const osError = { code: 'EPERM', message: 'Operation not permitted (os error 1)' };
    const refused = folder({ state: 'inaccessible', issue: { cause: 'refused', osError } });
    expect(folderProblem(refused, false)?.osError).toEqual(osError);
  });
});

describe('diskName', () => {
  it('reads the disk from a path under /Volumes', () => {
    expect(diskName('/Volumes/Backup/app')).toBe('Backup');
    expect(diskName('/Volumes/Backup')).toBe('Backup');
    expect(diskName('/Volumes')).toBeUndefined();
    expect(diskName('/Users/me/Volumes/app')).toBeUndefined();
  });
});
