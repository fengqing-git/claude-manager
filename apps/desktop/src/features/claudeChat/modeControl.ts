import { inputTerminal, readTerminalTail } from '@/features/terminal/terminalRegistry';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { Draft } from './branch/branchActions';
import { tabFolder } from './bridgeSession';
import { type ChatMode, isBusy } from './chatModel';
import { useChatStore } from './chatStore';
import { parseMode } from './modeFooter';
import { type RememberedMode, rememberFolderPrefs } from './prefs/folderPrefs';
import { relaunch } from './relaunch';
import * as daemon from './viewer/daemonChat';
import { isDaemonTab } from './viewer/engineSwitch';

// No plugin call sets the CLI's permission mode. Shift+Tab does, and the footer says the result,
// so this drives the same keys a person would and reads the same line back. A key is pressed only
// while that line can be read, so the CLI never ends up in a mode nobody saw. Full access is the
// CLI's own bypass, which only a launch can turn on; going in or out of it starts the tab again.

const SHIFT_TAB = '\u001b[Z';
const MAX_PRESSES = 6;
const POLL_MS = 50;
const SETTLE_MS = 1500;
const FOOTER_ROWS = 6;

export type SwitchResult = 'done' | 'failed' | 'busy';

const sleep = (milliseconds: number) =>
  new Promise((resolve) => window.setTimeout(resolve, milliseconds));

const readMode = (tabId: string) => parseMode(readTerminalTail(tabId, FOOTER_ROWS));

/** Takes the mode from the terminal, unless the footer is hidden. */
export function syncMode(tabId: string): void {
  // The daemon reads the footer itself, and says the mode with the rest.
  if (isDaemonTab(tabId)) return;
  const mode = readMode(tabId);
  if (mode) useChatStore.getState().setMode(tabId, mode);
}

/** Presses Shift+Tab once and waits for the footer to show a different mode. */
async function press(tabId: string, from: ChatMode): Promise<ChatMode | null> {
  inputTerminal(tabId, SHIFT_TAB);
  for (let waited = 0; waited < SETTLE_MS; waited += POLL_MS) {
    await sleep(POLL_MS);
    const mode = readMode(tabId);
    if (mode && mode !== from) return mode;
  }
  return readMode(tabId);
}

/** Walks the cycle to the target; stops if the footer goes unread, stalls, or comes back around. */
async function cycleTo(tabId: string, target: ChatMode): Promise<boolean> {
  const start = readMode(tabId);
  if (start === target) return true;
  if (!start) return false;
  let mode: ChatMode = start;
  for (let count = 0; count < MAX_PRESSES; count += 1) {
    const next = await press(tabId, mode);
    if (next === target) return true;
    if (!next || next === mode || next === start) return false;
    mode = next;
  }
  return false;
}

const REMEMBERED: readonly ChatMode[] = ['default', 'acceptEdits', 'auto'];

/** The folder starts in the mode the person last went to, unless that is plan mode or full access. */
function rememberMode(tabId: string, target: ChatMode): void {
  const folder = tabFolder(tabId);
  if (folder && REMEMBERED.includes(target)) {
    rememberFolderPrefs(folder.instance, folder.cwd, { mode: target as RememberedMode });
  }
}

/**
 * Switches this tab's permission mode. Into or out of full access the tab starts again on the same
 * conversation, which waits for a running turn to end; any other switch walks the CLI's cycle.
 */
export async function switchMode(
  tabId: string,
  target: ChatMode,
  draft: Draft | null = null,
): Promise<SwitchResult> {
  if (isDaemonTab(tabId)) {
    // The daemon starts `claude` again itself for full access, on the same conversation.
    rememberMode(tabId, target);
    return daemon.switchMode(tabId, target);
  }
  const store = useChatStore.getState();
  const chat = store.chats[tabId];
  const launched = useTerminalStore.getState().tabs[tabId]?.mode;
  const staysInBypassLaunch = target === 'bypass' && launched === 'bypass';
  if (!staysInBypassLaunch && (target === 'bypass' || launched === 'bypass')) {
    if (isBusy(chat)) return 'busy';
    // Before the tab closes: the new one is opened in the same folder.
    rememberMode(tabId, target);
    return relaunch(tabId, target, draft) ? 'done' : 'failed';
  }
  rememberMode(tabId, target);
  const previous = chat?.mode ?? 'default';
  const isReady = await cycleTo(tabId, target);
  store.setMode(tabId, isReady ? target : (readMode(tabId) ?? previous));
  return isReady ? 'done' : 'failed';
}
