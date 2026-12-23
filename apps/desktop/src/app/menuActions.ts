import { SHORTCUTS, type Shortcut } from './shortcuts';

/**
 * Items of the native menu bar that the shell forwards as `cm://menu`, by action name. Each
 * runs whatever its keyboard shortcut runs on the current page, under the same rules.
 * The shell's list lives in `src-tauri/src/menu/actions.rs`; a test there checks both match.
 */
export const MENU_ACTIONS = {
  settings: SHORTCUTS.settings,
  newAccount: SHORTCUTS.newAccount,
  claudeTab: SHORTCUTS.claudeTab,
  shellTab: SHORTCUTS.shellTab,
  reopenTab: SHORTCUTS.reopenTab,
  shareFolder: SHORTCUTS.shareFolder,
  closeTab: SHORTCUTS.closeTab,
  find: SHORTCUTS.find,
  findNext: SHORTCUTS.findNext,
  findPrevious: SHORTCUTS.findPrevious,
  clear: SHORTCUTS.clear,
  overview: SHORTCUTS.overview,
  sidebar: SHORTCUTS.sidebar,
  fontBigger: SHORTCUTS.fontBigger,
  fontSmaller: SHORTCUTS.fontSmaller,
  fontReset: SHORTCUTS.fontReset,
  start: SHORTCUTS.start,
  stop: SHORTCUTS.stop,
  previousTab: SHORTCUTS.previousTab,
  nextTab: SHORTCUTS.nextTab,
} as const satisfies Record<string, Shortcut>;

export type MenuAction = keyof typeof MENU_ACTIONS;

export function isMenuAction(value: string): value is MenuAction {
  return Object.hasOwn(MENU_ACTIONS, value);
}
