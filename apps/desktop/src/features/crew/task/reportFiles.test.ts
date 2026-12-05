import { describe, expect, it } from 'vitest';
import { deliveredFile, resolveFile } from './reportFiles';

const REPOSITORY = '/Users/me/app';
const BASE = `${REPOSITORY}/.claude/worktrees/cm-t00006`;
const CHANGED = [{ path: 'src/auth/limit.rs', added: 70, removed: 0 }];

describe('a file named in a report', () => {
  it('is one of the changes, however it was written', () => {
    for (const path of ['src/auth/limit.rs', './src/auth/limit.rs', `${BASE}/src/auth/limit.rs`]) {
      expect(resolveFile(path, CHANGED, BASE)).toEqual({
        path: 'src/auth/limit.rs',
        changed: true,
      });
    }
  });

  it('is otherwise a file on this computer, relative ones from the task’s folder', () => {
    expect(resolveFile('docs/lockout.md', CHANGED, BASE)).toEqual({
      path: `${BASE}/docs/lockout.md`,
      changed: false,
    });
    expect(resolveFile('/etc/hosts', CHANGED, BASE)).toEqual({
      path: '/etc/hosts',
      changed: false,
    });
    expect(resolveFile('C:\\app\\a.txt', CHANGED, undefined)).toEqual({
      path: 'C:\\app\\a.txt',
      changed: false,
    });
  });

  it('looks for what was delivered in the repository, not the worktree', () => {
    const shot = '.claude/crew-files/t00006/shot 1.png';
    expect(resolveFile(shot, CHANGED, BASE, REPOSITORY)).toEqual({
      path: `${REPOSITORY}/${shot}`,
      changed: false,
    });
    expect(deliveredFile(`./${shot}`, REPOSITORY)).toEqual({ path: `${REPOSITORY}/${shot}` });
    expect(deliveredFile('docs/lockout.md:12:3', REPOSITORY)).toEqual({
      path: `${REPOSITORY}/docs/lockout.md`,
      line: 12,
    });
    expect(deliveredFile('/tmp/out.log:7', undefined)).toEqual({ path: '/tmp/out.log', line: 7 });
    expect(deliveredFile('docs/a.md', 'C:\\app')).toEqual({ path: 'C:\\app\\docs\\a.md' });
    expect(deliveredFile('../secret', REPOSITORY)).toBeNull();
    expect(deliveredFile('notes.md', undefined)).toBeNull();
  });

  it('opens nothing when it cannot be placed', () => {
    expect(resolveFile('../other/secret', CHANGED, BASE)).toBeNull();
    expect(resolveFile('~/notes.md', CHANGED, BASE)).toBeNull();
    expect(resolveFile('docs/lockout.md', CHANGED, undefined)).toBeNull();
  });
});
