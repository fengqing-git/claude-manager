import { describe, expect, it } from 'vitest';
import type { FolderView } from '@/ipc/types';
import { ids, sampleSnapshot } from '@/test/fixtures';
import { isThisComputer } from './thisComputer';

function foldersOf(own: string): FolderView[] {
  const [shared] = sampleSnapshot().folders;
  if (!shared) throw new Error('no sample folder');
  return [shared, { ...shared, path: own, workspaceOf: ids.work }];
}

describe('“This computer”', () => {
  it('is the account’s own folder itself, not one made inside it', () => {
    const own = '/Users/me/Claude Manager/Work';
    const folders = foldersOf(own);
    expect(isThisComputer(own, folders)).toBe(true);
    expect(isThisComputer(`${own}/`, folders)).toBe(true);
    expect(isThisComputer(`${own}/my-app`, folders)).toBe(false);
    expect(isThisComputer('/Users/me/Claude Manager', folders)).toBe(false);
    expect(isThisComputer(folders[0]?.path ?? '', folders)).toBe(false);
    expect(isThisComputer(own, undefined)).toBe(false);
  });

  it('is told however Windows spells it', () => {
    const folders = foldersOf('\\\\?\\C:\\Users\\me\\Claude Manager\\Work');
    expect(isThisComputer('c:\\users\\me\\claude manager\\work', folders)).toBe(true);
    expect(isThisComputer('C:\\Users\\me\\Claude Manager\\Work\\my-app', folders)).toBe(false);
  });
});
