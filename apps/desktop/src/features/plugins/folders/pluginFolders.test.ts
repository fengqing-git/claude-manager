import { describe, expect, it } from 'vitest';
import type { FolderView, PluginAbilities } from '@/ipc/types';
import {
  folderChoices,
  foldersToSave,
  keptFolders,
  MAX_PLUGIN_FOLDERS,
  opensChats,
  pickableFolders,
} from './pluginFolders';

const WORK = 'work';
const HOME = 'home';

function folder(path: string, instances: string[]): FolderView {
  return {
    id: path,
    path,
    instances,
    readOnly: [],
    state: 'ok',
    createdAt: '2026-12-01T00:00:00Z',
  };
}

const FOLDERS = [
  folder('/Users/me/website', [WORK]),
  folder('/Users/me/app', [WORK, HOME]),
  folder('/Users/me/notes', [HOME]),
  folder('/Users/me/old', []),
];

const paths = (folders: readonly { path: string }[]) => folders.map((each) => each.path);

describe('the folders a plugin’s conversations may read', () => {
  it('are asked for only by a plugin that opens conversations', () => {
    const ability = (scope: string) => ({ scope, host: null, text: scope, why: null });
    const abilities = (does: string[]): PluginAbilities => ({
      sees: [ability('chat.read')],
      does: does.map(ability),
      connects: [],
    });
    expect(opensChats(abilities(['notify', 'chat.send']))).toBe(true);
    expect(opensChats(abilities(['notify']))).toBe(false);
  });

  it('come from the shared folders, for an account plugin those of its accounts', () => {
    expect(paths(pickableFolders(FOLDERS, 'app', []))).toEqual([
      '/Users/me/app',
      '/Users/me/notes',
      '/Users/me/website',
    ]);
    expect(paths(pickableFolders(FOLDERS, 'account', [WORK]))).toEqual([
      '/Users/me/app',
      '/Users/me/website',
    ]);
    expect(paths(pickableFolders(FOLDERS, 'account', [HOME]))).toEqual([
      '/Users/me/app',
      '/Users/me/notes',
    ]);
    expect(pickableFolders(FOLDERS, 'account', [])).toEqual([]);
  });

  it('keep only what may still be picked, once each, and no more than allowed', () => {
    const pickable = pickableFolders(FOLDERS, 'account', [HOME]);
    expect(
      keptFolders(['/Users/me/website', '/Users/me/notes', '/Users/me/notes'], pickable),
    ).toEqual(['/Users/me/notes']);
    const many = Array.from({ length: MAX_PLUGIN_FOLDERS + 3 }, (_, index) =>
      folder(`/Users/me/p${String(index).padStart(2, '0')}`, [WORK]),
    );
    const kept = keptFolders(paths(many), many);
    expect(MAX_PLUGIN_FOLDERS).toBe(16);
    expect(kept).toHaveLength(MAX_PLUGIN_FOLDERS);
    expect(kept.at(-1)).toBe('/Users/me/p15');
  });

  it('show first the ones it had and can no longer use, and why', () => {
    const choices = folderChoices(
      ['/Users/me/app', '/Users/me/notes', '/Users/me/gone', '/Users/me/old'],
      FOLDERS,
      'account',
      [WORK],
    );
    expect(choices.map(({ path, unavailable }) => [path, unavailable])).toEqual([
      ['/Users/me/gone', 'unshared'],
      ['/Users/me/notes', 'otherAccounts'],
      ['/Users/me/old', 'unshared'],
      ['/Users/me/app', null],
      ['/Users/me/website', null],
    ]);
    expect(choices.find((choice) => choice.path === '/Users/me/gone')?.folder).toBeNull();
  });

  it('save what is checked, less what is no longer shared at all', () => {
    const choices = folderChoices(['/Users/me/gone', '/Users/me/notes'], FOLDERS, 'account', [
      WORK,
    ]);
    const checked = new Set(['/Users/me/gone', '/Users/me/notes', '/Users/me/website']);
    expect(foldersToSave(checked, choices)).toEqual(['/Users/me/notes', '/Users/me/website']);
    expect(foldersToSave(new Set(), choices)).toEqual([]);
  });
});
