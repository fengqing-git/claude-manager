import { type Shortcut, tabShortcut } from '@/app/shortcuts';
import { isWindows } from '@/lib/platform';
import { TEAMS_TABS, type TeamsTab } from './teamsSearch';

/** ⌘1 ⌘2 ⌘3 (Ctrl+1–3 on Windows): the modes, as the account page's tabs take ⌘1–9. */
export function modeShortcut(tab: TeamsTab): Shortcut {
  return tabShortcut(TEAMS_TABS.indexOf(tab) + 1);
}

/**
 * ⇧⌘N starts a new goal, on macOS only: ⌘N stays 新增帳號 as the menu says, and on Windows
 * Ctrl+Shift+N is that already while Ctrl+Alt would type on AltGr layouts. There the button is
 * the way in.
 */
const NEW_GOAL: Shortcut = { mac: '⇧⌘N', windows: '⇧⌘N', display: '⇧⌘N' };

export function newGoalShortcut(): Shortcut | null {
  return isWindows() ? null : NEW_GOAL;
}
