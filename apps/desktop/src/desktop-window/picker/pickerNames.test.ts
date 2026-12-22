import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { footerNote, footerProblem } from './footerText';
import { pickerErrorText } from './pickerErrors';
import { crumbsFor, hostTrail, linuxCrumbs, shownFolders } from './pickerNames';
import type { Folder, Location } from './pickerState';
import type { Places } from './pickerWire';

const t = i18n.getFixedT('zh-TW');

const mac: Places = {
  account: 'Work',
  start: null,
  computer: [
    { kind: 'home', name: 'ann', path: '/Users/ann' },
    { kind: 'desktop', name: 'Desktop', path: '/Users/ann/Desktop' },
    { kind: 'documents', name: 'Documents', path: '/Users/ann/Documents' },
    { kind: 'downloads', name: 'Downloads', path: '/Users/ann/Downloads' },
    { kind: 'volume', name: 'Photos', path: '/Volumes/Photos' },
  ],
  shared: [
    { name: 'app', path: '/Users/ann/Developer/app', readOnly: false, available: true },
    { name: 'docs', path: '/Users/ann/Documents/docs', readOnly: true, available: true },
  ],
  linuxHome: '/home/ann',
};

const windows: Places = {
  ...mac,
  computer: [
    { kind: 'home', name: 'ann', path: 'C:\\Users\\ann' },
    { kind: 'downloads', name: 'Downloads', path: 'C:\\Users\\ann\\Downloads' },
    { kind: 'volume', name: 'Data (D:)', path: 'D:\\' },
  ],
};

const labels = (location: Location, places = mac, platform: 'macos' | 'windows' = 'macos') =>
  crumbsFor(location, places, platform, t).map((crumb) => crumb.label);

describe('the way to a folder, by name', () => {
  it('starts at the home folder and names places the way the system does', () => {
    const path = '/Users/ann/Documents/報告/2026';
    expect(labels({ section: 'computer', path, root: null })).toEqual([
      '個人資料夾',
      '文件',
      '報告',
      '2026',
    ]);
  });

  it('starts at the disk outside the home folder, never showing a path', () => {
    expect(labels({ section: 'computer', path: '/Volumes/Photos/2024', root: null })).toEqual([
      'Photos',
      '2024',
    ]);
    expect(labels({ section: 'computer', path: '/opt/tools', root: null })).toEqual([
      '這台 Mac',
      'opt',
      'tools',
    ]);
    expect(
      labels({ section: 'computer', path: 'E:\\Projects', root: null }, windows, 'windows'),
    ).toEqual(['本機磁碟（E:）', 'Projects']);
    expect(
      labels(
        { section: 'computer', path: 'C:\\Users\\ann\\Downloads', root: null },
        windows,
        'windows',
      ),
    ).toEqual(['個人資料夾', '下載']);
  });

  it('starts at the shared folder inside 共用資料夾', () => {
    const root = '/Users/ann/Developer/app';
    expect(labels({ section: 'shared', path: `${root}/src`, root })).toEqual(['app', 'src']);
  });

  it('starts at Linux’s home, or at its root outside it', () => {
    expect(linuxCrumbs('/home/ann/projects', '/home/ann', t).map((crumb) => crumb.label)).toEqual([
      'Linux 個人資料夾',
      'projects',
    ]);
    expect(linuxCrumbs('/etc/apt', '/home/ann', t).map((crumb) => crumb.label)).toEqual([
      'Linux',
      'etc',
      'apt',
    ]);
  });

  it('says where a shared folder is as a row of names', () => {
    expect(hostTrail('/Users/ann/Developer', mac, 'macos', t)).toBe('個人資料夾 › Developer');
  });
});

describe('the folders in the list', () => {
  it('go by their place names and in the order people read them', () => {
    const folder = (name: string): Folder => ({
      name,
      path: `/Users/ann/${name}`,
      sharing: 'none',
      hidden: false,
    });
    const shown = shownFolders(
      [folder('folder 10'), folder('Desktop'), folder('folder 9')],
      'computer',
      mac,
      'macos',
      'en-US',
      t,
    );
    expect(shown.map((entry) => entry.name)).toEqual(['folder 9', 'folder 10', '桌面']);
    expect(shownFolders([folder('Desktop')], 'linux', mac, 'macos', 'en-US', t)[0]?.name).toBe(
      'Desktop',
    );
  });
});

describe('error texts', () => {
  const context = {
    language: 'zh-TW' as const,
    account: 'Work',
    nameOf: (path: string) => path.split('/').at(-1) ?? path,
  };

  it('use the app’s catalog with folders named, not their paths', () => {
    const text = pickerErrorText(
      { code: 'folder_access_denied', message: 'no' },
      { ...context, folder: '/Users/ann/secret' },
      t,
    );
    expect(text.title).toContain('「secret」');
    expect(text.title).not.toContain('/Users');
  });

  it('fill the account a text speaks of when the shell left it out', () => {
    const text = pickerErrorText({ code: 'guest_unreachable', message: 'late' }, context, t);
    expect(text.title).toContain('Work');
    expect(text.title).not.toContain('{account}');
  });

  it('give a code the catalog lacks a general line instead of the shell’s English', () => {
    const text = pickerErrorText(
      { code: 'something_new' as 'internal', message: 'raw English' },
      context,
      t,
    );
    expect(text.title).toBe(t('desktopPicker.errors.title'));
    expect(text.title).not.toContain('raw English');
  });
});

describe('the footer', () => {
  const home: Location = { section: 'computer', path: '/Users/ann', root: null };
  const folder: Folder = {
    name: 'notes',
    path: '/Users/ann/notes',
    sharing: 'none',
    hidden: false,
  };

  it('says the folder will be shared, or that it is shared already or read-only', () => {
    const note = (chosen: Folder[], shares: boolean) =>
      footerNote({ location: home, places: mac, chosen, shares, isOverLimit: false }, t);
    expect(note([folder], true)).toMatchObject({
      tone: 'share',
      text: '這個資料夾會共用給「Work」，Claude 可以讀寫裡面的檔案。',
    });
    expect(
      note([{ ...folder, path: '/Users/ann/Developer/app', sharing: 'shared' }], false),
    ).toMatchObject({
      tone: 'shared',
    });
    expect(
      note([{ ...folder, path: '/Users/ann/Documents/docs/a', sharing: 'shared' }], false),
    ).toMatchObject({ tone: 'readOnly' });
  });

  it('shows a Linux folder’s path, the only path the picker shows', () => {
    const linux: Location = { section: 'linux', path: '/home/ann', root: null };
    const chosen = [{ ...folder, path: '/home/ann/projects', sharing: null }];
    expect(
      footerNote({ location: linux, places: mac, chosen, shares: false, isOverLimit: false }, t),
    ).toMatchObject({ tone: 'linux', path: '/home/ann/projects' });
  });

  it('offers sharing the outer folder or replacing the inner ones, and asks again', () => {
    const answers: unknown[] = [];
    const answer = { kind: 'host' as const, paths: ['/team/week'], share: true };
    const context = { language: 'zh-TW' as const, account: 'Work', nameOf: (path: string) => path };
    const inside = footerProblem(
      {
        error: {
          code: 'folder_inside_shared',
          message: 'inside',
          params: { path: '/team/week', folder: '/team', accounts: 'Lucky' },
        },
        answer,
      },
      context,
      (next) => answers.push(next),
      t,
    );
    expect(inside?.action?.label).toBe('改為共用「/team」');
    inside?.action?.onPress();
    const contains = footerProblem(
      {
        error: {
          code: 'folder_contains_shared',
          message: 'contains',
          params: { path: '/team', folders: '/team/a, /team/b', count: '2' },
        },
        answer: { ...answer, paths: ['/team'] },
      },
      context,
      (next) => answers.push(next),
      t,
    );
    contains?.action?.onPress();
    expect(answers).toEqual([
      { kind: 'host', paths: ['/team'], share: true },
      { kind: 'host', paths: ['/team'], share: true, replace: true },
    ]);
    const other = footerProblem(
      { error: { code: 'folder_forbidden', message: 'no', params: { path: '/x' } }, answer },
      context,
      () => {},
      t,
    );
    expect(other).toMatchObject({ tone: 'danger' });
    expect(other?.action).toBeUndefined();
  });
});
