import { describe, expect, it } from 'vitest';
import { archiveFileName } from './archiveFileName';

const day = new Date(2026, 9, 21, 23, 30);

describe('archiveFileName', () => {
  it('names the file after the account and the local date', () => {
    expect(archiveFileName('Work', day)).toBe('Work 2026-10-21.cmaccount');
    expect(archiveFileName('工作帳號', day)).toBe('工作帳號 2026-10-21.cmaccount');
  });

  it('drops characters file systems reject and dots that hide or vanish', () => {
    expect(archiveFileName('a/b\\c:d*e?f"g<h>i|j', day)).toBe(
      'a b c d e f g h i j 2026-10-21.cmaccount',
    );
    expect(archiveFileName('..hidden..', day)).toBe('hidden 2026-10-21.cmaccount');
    expect(archiveFileName('tab\tand\nnewline', day)).toBe('tab and newline 2026-10-21.cmaccount');
  });

  it('falls back to a plain name when nothing usable is left', () => {
    expect(archiveFileName(' /:* ', day)).toBe('Account 2026-10-21.cmaccount');
    expect(archiveFileName('...', day)).toBe('Account 2026-10-21.cmaccount');
  });
});
