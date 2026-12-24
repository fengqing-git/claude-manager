import { afterEach, describe, expect, it } from 'vitest';
import {
  forgetFolderPrefs,
  readFolderPrefs,
  rememberFolderPrefs,
  useFolderPrefs,
} from './folderPrefs';

const KEY = 'cm:chat-folders';
const saved = () => JSON.parse(localStorage.getItem(KEY) ?? '{}').state;

afterEach(() => {
  forgetFolderPrefs();
  localStorage.removeItem(KEY);
});

describe('folder preferences', () => {
  it('remember the model, effort and mode per account and folder', () => {
    rememberFolderPrefs('acct-1', '/work/app', { model: 'claude-opus-5-5' });
    rememberFolderPrefs('acct-1', '/work/app', { effort: 'high', mode: 'acceptEdits' });
    expect(readFolderPrefs('acct-1', '/work/app')).toEqual({
      model: 'claude-opus-5-5',
      effort: 'high',
      mode: 'acceptEdits',
    });
    expect(readFolderPrefs('acct-2', '/work/app')).toEqual({
      model: null,
      effort: null,
      mode: null,
    });
    expect(readFolderPrefs('acct-1', '/work/other').model).toBeNull();
    rememberFolderPrefs('acct-1', '/work/app', { model: null });
    expect(readFolderPrefs('acct-1', '/work/app').model).toBeNull();
  });

  it('never keep plan mode or full access', () => {
    rememberFolderPrefs('acct-1', '/work/app', { mode: 'auto' });
    for (const mode of ['plan', 'bypass', 'bypassPermissions', 'dontAsk', 'nonsense']) {
      rememberFolderPrefs('acct-1', '/work/app', { mode: mode as 'auto' });
    }
    expect(readFolderPrefs('acct-1', '/work/app').mode).toBe('auto');
    rememberFolderPrefs('acct-1', '/work/new', { mode: 'plan' as 'auto' });
    expect(useFolderPrefs.getState().folders).not.toHaveProperty(
      JSON.stringify(['acct-1', '/work/new']),
    );
  });

  it('keep the 200 folders picked in most recently', () => {
    for (let index = 0; index < 205; index += 1) {
      rememberFolderPrefs('acct', `/work/${index}`, { effort: 'high' });
    }
    expect(Object.keys(useFolderPrefs.getState().folders)).toHaveLength(200);
    expect(readFolderPrefs('acct', '/work/4').effort).toBeNull();
    expect(readFolderPrefs('acct', '/work/5').effort).toBe('high');
    rememberFolderPrefs('acct', '/work/5', { effort: 'low' });
    rememberFolderPrefs('acct', '/work/999', { effort: 'low' });
    expect(readFolderPrefs('acct', '/work/5').effort).toBe('low');
    expect(readFolderPrefs('acct', '/work/6').effort).toBeNull();
  });

  it('are saved under their own key, and checked when read back', async () => {
    rememberFolderPrefs('acct', '/work/app', { model: 'm', effort: 'high', mode: 'default' });
    expect(saved()).toEqual({
      folders: {
        [JSON.stringify(['acct', '/work/app'])]: { model: 'm', effort: 'high', mode: 'default' },
      },
    });
    const good = { model: 'm', effort: null, mode: 'auto' };
    localStorage.setItem(
      KEY,
      JSON.stringify({
        version: 0,
        state: {
          folders: {
            [JSON.stringify(['acct', '/good'])]: good,
            [JSON.stringify(['acct', '/plan'])]: { model: null, effort: null, mode: 'plan' },
            [JSON.stringify(['acct', '/long'])]: {
              model: 'x'.repeat(300),
              effort: null,
              mode: null,
            },
            [JSON.stringify(['acct', '/shape'])]: 'auto',
            'not a key': good,
            [JSON.stringify(['acct'])]: good,
          },
        },
      }),
    );
    await useFolderPrefs.persist.rehydrate();
    expect(useFolderPrefs.getState().folders).toEqual({
      [JSON.stringify(['acct', '/good'])]: good,
    });
    localStorage.setItem(KEY, JSON.stringify({ version: 0, state: { folders: [1, 2] } }));
    await useFolderPrefs.persist.rehydrate();
    expect(useFolderPrefs.getState().folders).toEqual({});
  });
});
