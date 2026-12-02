import { type Shortcut, tabShortcut } from '@/app/shortcuts';
import { isWindows } from '@/lib/platform';
import { CREW_TABS, type CrewTab } from './crewSearch';

/** ⌘1 ⌘2 (Ctrl+1–2 on Windows): the modes, as the account page's tabs take ⌘1–9. */
export function modeShortcut(tab: CrewTab): Shortcut {
  return tabShortcut(CREW_TABS.indexOf(tab) + 1);
}

/**
 * ⇧⌘N starts a new goal, on macOS only: on Windows Ctrl+Shift+N is 新增帳號 already and Ctrl+Alt
 * would type on AltGr layouts. There the button is the way in.
 */
const NEW_GOAL: Shortcut = { mac: '⇧⌘N', windows: '⇧⌘N', display: '⇧⌘N' };

export function newGoalShortcut(): Shortcut | null {
  return isWindows() ? null : NEW_GOAL;
}

/**
 * ⇧⌘P pauses all work, or resumes it, on macOS only: on Windows Ctrl+Shift+P belongs to the
 * programs in the terminals. There the header's control is the way in.
 */
const PAUSE_ALL: Shortcut = { mac: '⇧⌘P', windows: '⇧⌘P', display: '⇧⌘P' };

export function pauseAllShortcut(): Shortcut | null {
  return isWindows() ? null : PAUSE_ALL;
}
