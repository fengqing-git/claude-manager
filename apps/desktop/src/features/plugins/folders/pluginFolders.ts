// The folders a plugin's conversations may read (docs/plugins.md): only shared folders the person
// picked for it, and none until they pick some. A plugin without `chat.send` opens no conversation.
import type { FolderView, InstanceId, PluginAbilities, PluginKind } from '@/ipc/types';

/** `MAX_PLUGIN_FOLDERS` in cm-proto: the most folders one plugin's conversations may read. */
export const MAX_PLUGIN_FOLDERS = 16;

/** Whether the plugin may open conversations, which read only the folders picked for it. */
export function opensChats(abilities: PluginAbilities): boolean {
  return abilities.does.some((ability) => ability.scope === 'chat.send');
}

/**
 * The folders a plugin may pick, by path: those shared with an account, and for an account plugin
 * those shared with at least one of its accounts.
 */
export function pickableFolders(
  folders: readonly FolderView[],
  kind: PluginKind,
  accounts: readonly InstanceId[],
): FolderView[] {
  return folders
    .filter((folder) =>
      kind === 'account'
        ? folder.instances.some((id) => accounts.includes(id))
        : folder.instances.length > 0,
    )
    .sort((a, b) => a.path.localeCompare(b.path));
}

/** The picked folders that may still be picked, once each, in order, as many as are allowed. */
export function keptFolders(picked: readonly string[], pickable: readonly FolderView[]): string[] {
  const paths = new Set(pickable.map((folder) => folder.path));
  return [...new Set(picked)].filter((path) => paths.has(path)).slice(0, MAX_PLUGIN_FOLDERS);
}

/** Why a folder picked before can't be picked now. */
export type Unavailable = 'unshared' | 'otherAccounts';

export interface FolderChoice {
  path: string;
  /** Null for a folder picked before that is no longer shared. */
  folder: FolderView | null;
  /** Null for a folder it may pick. */
  unavailable: Unavailable | null;
}

/**
 * What a plugin's folder list shows: the folders it has that it can no longer use first, so they
 * are seen, then every folder it may pick.
 */
export function folderChoices(
  picked: readonly string[],
  folders: readonly FolderView[],
  kind: PluginKind,
  accounts: readonly InstanceId[],
): FolderChoice[] {
  const pickable = pickableFolders(folders, kind, accounts);
  const paths = new Set(pickable.map((folder) => folder.path));
  const lost = [...new Set(picked)]
    .filter((path) => !paths.has(path))
    .sort((a, b) => a.localeCompare(b))
    .map((path): FolderChoice => {
      const folder = folders.find((candidate) => candidate.path === path) ?? null;
      const isShared = folder !== null && folder.instances.length > 0;
      return { path, folder, unavailable: isShared ? 'otherAccounts' : 'unshared' };
    });
  return [...lost, ...pickable.map((folder) => ({ path: folder.path, folder, unavailable: null }))];
}

/**
 * The folders to save from those checked: one no longer shared is dropped, as the background
 * service would refuse it.
 */
export function foldersToSave(
  checked: ReadonlySet<string>,
  choices: readonly FolderChoice[],
): string[] {
  return choices
    .filter((choice) => checked.has(choice.path) && choice.unavailable !== 'unshared')
    .map((choice) => choice.path);
}
