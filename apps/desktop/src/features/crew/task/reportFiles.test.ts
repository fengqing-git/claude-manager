import { describe, expect, it } from 'vitest';
import { deliveredFile, pathInProject, reportRoots, resolveFile } from './reportFiles';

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

  it('is a folder without the slash at its end, which the app refuses', () => {
    const found = (path: string) => resolveFile(path, CHANGED, BASE, REPOSITORY)?.path;
    expect(found('src/auth/')).toBe(`${BASE}/src/auth`);
    expect(found(`${REPOSITORY}/docs/`)).toBe(`${REPOSITORY}/docs`);
    expect(found('.claude/crew-files/t00006/')).toBe(`${REPOSITORY}/.claude/crew-files/t00006`);
    expect(found('docs//setup/./a.md')).toBe(`${BASE}/docs/setup/a.md`);
    expect([found('./'), found(`${BASE}/`), found('/')]).toEqual([BASE, BASE, '/']);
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

describe('where a report’s files may be opened from', () => {
  const roots = reportRoots(['/Users/me/app'], '/Users/me/app', BASE);

  it('is the project, the goal’s folder and the task’s worktree', () => {
    for (const path of ['/Users/me/app', '/Users/me/app/docs/a.md', `${BASE}/src/x.rs`]) {
      expect(pathInProject(path, roots)).toBe(path);
    }
    for (const path of [
      '/etc/hosts',
      '/Users/me/.ssh/id_rsa',
      '/Users/me/app-secrets/key',
      '/Users/me/app/../.ssh/id_rsa',
      `${BASE}/../../../../.ssh/id_rsa`,
    ]) {
      expect(pathInProject(path, roots)).toBeNull();
    }
  });

  it('includes what was delivered to the repository around the worktree', () => {
    // The goal works in a folder below the repository's own.
    const below = reportRoots(
      ['/Users/me/mono/web'],
      '/Users/me/mono/web',
      '/Users/me/mono/.claude/worktrees/cm-t1',
    );
    expect(pathInProject('/Users/me/mono/.claude/crew-files/t1/a.png', below)).not.toBeNull();
    expect(pathInProject('/Users/me/mono/server/.env', below)).toBeNull();
  });

  it('compares Windows paths as Windows does, and Linux’s names for them', () => {
    const windows = reportRoots(['C:\\Users\\me\\app'], undefined, undefined);
    expect(pathInProject('c:/users/ME/app/a.md', windows)).not.toBeNull();
    expect(pathInProject('/mnt/cm-host/c/Users/me/app/a.md', windows)).toBe(
      'C:\\Users\\me\\app\\a.md',
    );
    for (const path of [
      'C:\\Users\\me\\app\\..\\.ssh\\key',
      '/mnt/cm-host/c/Windows/system.ini',
      '/home/claude/notes.md',
      '\\\\server\\share\\x',
    ]) {
      expect(pathInProject(path, windows)).toBeNull();
    }
  });
});
