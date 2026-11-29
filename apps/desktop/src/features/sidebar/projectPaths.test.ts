import { describe, expect, it } from 'vitest';
import { projectKey, projectNames } from './projectPaths';

describe('projectKey', () => {
  it('is the path itself on macOS and Linux, without a trailing slash', () => {
    expect(projectKey('/Users/me/app/')).toBe('/Users/me/app');
    expect(projectKey('/Users/me/app')).toBe('/Users/me/app');
    expect(projectKey('/')).toBe('/');
  });

  it('spells a Windows folder one way however it was written', () => {
    const key = projectKey(String.raw`C:\Users\Me\App`);
    expect(projectKey('\\\\?\\C:\\Users\\me\\app\\')).toBe(key);
    expect(projectKey('c:/users/me/app')).toBe(key);
    expect(projectKey('C:\\')).toBe('c:\\');
  });
});

describe('projectNames', () => {
  it('names a folder by its own name', () => {
    expect(projectNames(['/Users/me/Developer/app']).get('/Users/me/Developer/app')).toEqual({
      name: 'app',
      hint: null,
    });
  });

  it('tells folders of the same name apart by as few parents as it takes', () => {
    const names = projectNames([
      '/Users/me/Developer/app',
      '/Users/me/Clients/acme/app',
      '/Users/me/Clients/beta/app',
      '/Users/me/notes',
    ]);
    expect(names.get('/Users/me/Developer/app')?.hint).toBe('Developer');
    expect(names.get('/Users/me/Clients/acme/app')?.hint).toBe('acme');
    expect(names.get('/Users/me/Clients/beta/app')?.hint).toBe('beta');
    expect(names.get('/Users/me/notes')?.hint).toBeNull();
  });

  it('goes further up while the nearest parents are the same', () => {
    const names = projectNames(['/a/work/src/app', '/b/work/src/app']);
    expect(names.get('/a/work/src/app')?.hint).toBe('a/work/src');
    expect(names.get('/b/work/src/app')?.hint).toBe('b/work/src');
  });

  it('matches names without regard to case', () => {
    const names = projectNames(['/x/App', '/y/app']);
    expect(names.get('/x/App')).toEqual({ name: 'App', hint: 'x' });
    expect(names.get('/y/app')).toEqual({ name: 'app', hint: 'y' });
  });
});
