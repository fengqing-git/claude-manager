import { describe, expect, it } from 'vitest';
import type { WorktreeLaunch } from './worktreeModel';
import { nameProblem, worktreeArgs, worktreeSettings } from './worktreeName';

const launch = (over: Partial<WorktreeLaunch> = {}): WorktreeLaunch => ({
  name: null,
  base: 'fresh',
  setsBase: false,
  isExisting: false,
  ...over,
});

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

describe('worktreeArgs', () => {
  it('adds nothing for a tab that starts in its folder', () => {
    expect(worktreeArgs(undefined)).toEqual([]);
  });

  it('gives the flag alone when the CLI is to pick the name', () => {
    expect(worktreeArgs(launch())).toEqual(['--worktree']);
    expect(worktreeArgs(launch({ name: '' }))).toEqual(['--worktree']);
  });

  it('gives the name as an argument of its own', () => {
    expect(worktreeArgs(launch({ name: 'fix-login' }))).toEqual(['--worktree', 'fix-login']);
  });

  it('never lets a name that fails the check reach the command line', () => {
    for (const name of ['--dangerously-skip-permissions', 'a b', '../x', 'a/b', 'x.lock']) {
      expect(worktreeArgs(launch({ name })), name).toEqual(['--worktree']);
    }
  });
});

describe('worktreeSettings', () => {
  it('leaves the base to the CLI unless the launch sets it', () => {
    expect(worktreeSettings(undefined)).toEqual({});
    expect(worktreeSettings(launch({ base: 'head' }))).toEqual({});
  });

  it('passes the base as `worktree.baseRef`', () => {
    expect(worktreeSettings(launch({ base: 'head', setsBase: true }))).toEqual({
      worktree: { baseRef: 'head' },
    });
    expect(worktreeSettings(launch({ base: 'fresh', setsBase: true }))).toEqual({
      worktree: { baseRef: 'fresh' },
    });
  });
});
