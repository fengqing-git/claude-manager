import { describe, expect, it } from 'vitest';
import { isUsableAvatar, usernameProblem } from './profile';

describe('the profile', () => {
  it('checks usernames as the server does', () => {
    expect(usernameProblem('  Zoe  ')).toBeNull();
    expect(usernameProblem('   ')).toBe('empty');
    expect(usernameProblem('x'.repeat(33))).toBe('tooLong');
    expect(usernameProblem('a\u0007b')).toBe('control');
  });

  it('takes PNG, JPEG, and WebP pictures up to 5 MB', () => {
    expect(isUsableAvatar({ type: 'image/png', size: 1000 })).toBe(true);
    expect(isUsableAvatar({ type: 'image/gif', size: 1000 })).toBe(false);
    expect(isUsableAvatar({ type: 'image/jpeg', size: 6 * 1024 * 1024 })).toBe(false);
  });
});
