import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { pretendPlatform } from '@/test/fixtures';
import { pathTarget, WINDOWS_USER_PATH } from './pathTarget';

describe('pathTarget', () => {
  const zh = i18n.getFixedT('zh-TW');
  const en = i18n.getFixedT('en');

  it('matches the value the daemon reports on Windows', () => {
    expect(WINDOWS_USER_PATH).toBe(String.raw`HKEY_CURRENT_USER\Environment\Path`);
  });

  it('names the shell startup file on macOS', () => {
    pretendPlatform('mac');
    expect(pathTarget('/Users/me/.bashrc', en)).toEqual({
      userVariable: false,
      name: '~/.bashrc',
    });
    expect(pathTarget(null, zh)).toEqual({ userVariable: false, name: '~/.zshrc' });
  });

  it('names the user PATH variable whenever the daemon reports it', () => {
    pretendPlatform('mac');
    expect(pathTarget(WINDOWS_USER_PATH, zh)).toEqual({
      userVariable: true,
      name: '使用者 PATH 環境變數',
    });
    pretendPlatform('windows');
    expect(pathTarget(WINDOWS_USER_PATH, en)).toEqual({
      userVariable: true,
      name: 'your user PATH environment variable',
    });
  });

  it('names the user PATH variable on Windows before anything was added', () => {
    pretendPlatform('windows');
    expect(pathTarget(null, zh)).toEqual({ userVariable: true, name: '使用者 PATH 環境變數' });
  });

  it('keeps any other file the daemon reports, with Windows paths as they are', () => {
    pretendPlatform('windows');
    const profile = String.raw`C:\Users\me\Documents\PowerShell\profile.ps1`;
    expect(pathTarget(profile, en)).toEqual({ userVariable: false, name: profile });
  });
});
