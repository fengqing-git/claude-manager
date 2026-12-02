import { describe, expect, it } from 'vitest';
import { nameProblem } from './worktreeName';

describe('nameProblem', () => {
  it('lets an empty name through: the CLI picks one', () => {
    expect(nameProblem('')).toBeNull();
  });

  it('takes letters, digits, dots, underscores and hyphens, starting with a letter or a digit', () => {
    for (const name of ['fix-login', 'Fix_Login.2', '7', 'a', 'v1.2.3', 'a'.repeat(64)]) {
      expect(nameProblem(name), name).toBeNull();
    }
  });

  it('refuses anything else, and anything longer than 64 characters', () => {
    for (const name of [
      'a'.repeat(65),
      '-fix',
      '.fix',
      '_fix',
      'fix login',
      ' fix',
      'fix ',
      'feature/login',
      'fix\\login',
      '修正',
      'fix;rm',
      '--worktree',
      '#123',
      'a\nb',
    ]) {
      expect(nameProblem(name), JSON.stringify(name)).toBe('invalid');
    }
  });

  it('refuses the dots git refuses in a branch name', () => {
    expect(nameProblem('a..b')).toBe('dots');
    expect(nameProblem('fix.')).toBe('dots');
    expect(nameProblem('fix.lock')).toBe('dots');
    expect(nameProblem('fix.lock.2')).toBeNull();
    expect(nameProblem('a.b')).toBeNull();
  });
});
