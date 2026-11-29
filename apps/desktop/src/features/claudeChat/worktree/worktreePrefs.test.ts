import { beforeEach, describe, expect, it } from 'vitest';
import { isSwitchRemembered, useWorktreePrefs, wasAskedToIgnore } from './worktreePrefs';

const prefs = () => useWorktreePrefs.getState();

beforeEach(() => useWorktreePrefs.setState({ folders: {}, askedRoots: [] }));

describe('worktree preferences', () => {
  it('remember the switch per folder, off until someone turns it on', () => {
    expect(isSwitchRemembered('/work/app')).toBe(false);
    prefs().rememberSwitch('/work/app', true);
    expect(isSwitchRemembered('/work/app')).toBe(true);
    expect(isSwitchRemembered('/work/other')).toBe(false);
    prefs().rememberSwitch('/work/app', false);
    expect(isSwitchRemembered('/work/app')).toBe(false);
  });

  it('keep the 200 folders chosen most recently', () => {
    for (let index = 0; index < 205; index += 1) prefs().rememberSwitch(`/work/${index}`, true);
    expect(Object.keys(prefs().folders)).toHaveLength(200);
    expect(isSwitchRemembered('/work/4')).toBe(false);
    expect(isSwitchRemembered('/work/5')).toBe(true);
    // Choosing again makes a folder the most recent, so it outlives the next ones.
    prefs().rememberSwitch('/work/5', true);
    for (let index = 205; index < 404; index += 1) prefs().rememberSwitch(`/work/${index}`, false);
    expect(Object.keys(prefs().folders)).toHaveLength(200);
    expect(isSwitchRemembered('/work/5')).toBe(true);
    expect('/work/6' in prefs().folders).toBe(false);
  });

  it('keep the 200 repositories asked about most recently, each once', () => {
    prefs().rememberAsked('/repo/a');
    prefs().rememberAsked('/repo/a');
    expect(prefs().askedRoots).toEqual(['/repo/a']);
    for (let index = 0; index < 200; index += 1) prefs().rememberAsked(`/repo/${index}`);
    expect(prefs().askedRoots).toHaveLength(200);
    expect(wasAskedToIgnore('/repo/a')).toBe(false);
    expect(wasAskedToIgnore('/repo/0')).toBe(true);
    expect(wasAskedToIgnore('/repo/199')).toBe(true);
  });

  it('are saved under their own key, without anything but the two lists', () => {
    prefs().rememberSwitch('/work/app', true);
    prefs().rememberAsked('/repo/a');
    expect(JSON.parse(localStorage.getItem('cm:worktree') ?? '{}').state).toEqual({
      folders: { '/work/app': true },
      askedRoots: ['/repo/a'],
    });
  });
});
