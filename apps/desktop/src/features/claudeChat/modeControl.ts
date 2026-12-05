// Switching a tab's permission mode. The daemon walks the CLI's Shift+Tab cycle itself and reads
// the footer back; full access is the CLI's own bypass, which only a launch turns on, so going
// into or out of it starts the conversation's `claude` again (`stage2.md`, 換 `claude`).
import type { ChatMode } from './chatModel';
import { folderOf } from './chatTabs';
import { type RememberedMode, rememberFolderPrefs } from './prefs/folderPrefs';
import * as daemon from './viewer/daemonChat';

/** `switching`: a relaunch is on its way. `asking`: Claude waits for an answer. */
export type SwitchResult = 'done' | 'failed' | 'busy' | 'switching' | 'asking';

const REMEMBERED: readonly ChatMode[] = ['default', 'acceptEdits', 'auto'];

/** The folder starts in the mode the person last went to, unless that is plan mode or full access. */
function rememberMode(tabId: string, target: ChatMode): void {
  const folder = folderOf(tabId);
  if (folder && REMEMBERED.includes(target)) {
    rememberFolderPrefs(folder.instance, folder.cwd, { mode: target as RememberedMode });
  }
}

/**
 * Switches this tab's permission mode. Into or out of full access the conversation goes on in a
 * new `claude`, which waits for a running turn to end; what is in the box stays there.
 */
export function switchMode(tabId: string, target: ChatMode): Promise<SwitchResult> {
  rememberMode(tabId, target);
  return daemon.switchMode(tabId, target);
}
