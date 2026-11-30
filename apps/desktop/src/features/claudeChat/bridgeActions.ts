// What the view itself tells a tab's bridge: answers to its cards, the pane on screen, a stop, a
// refresh. `bridgeSession.ts` hands them on under its own name.

import { requestAnswer } from './bridgeAnswers';
import { folders, send } from './bridgeRegistry';
import { useChatStore } from './chatStore';
import { noteRecordChange } from './hosting/recordSignals';
import type { PermissionOption } from './permission/suggestions';
import { rememberFolderPrefs } from './prefs/folderPrefs';
import type { ChatEvent } from './protocol';
import { skipAsked } from './subSession/subSessionActions';
import { openTerminalElsewhere } from './terminalOpeners';
import * as daemon from './viewer/daemonChat';
import { isDaemonTab } from './viewer/engineSwitch';

/** How long the mode menu watches the footer after an answer that switched the mode. */
const MODE_CATCH_UP_MS = 3000;
const MODE_POLL_MS = 250;
/** A reconnect waits for the turn in flight to end; one not answered by then is let go. */
const MCP_RECONNECT_TIMEOUT_MS = 180_000;

export function stopTurn(tabId: string): void {
  if (isDaemonTab(tabId)) daemon.stop(tabId);
  else send(tabId, { type: 'abort' });
}

function bridgeId(itemId: string): string {
  return itemId.replace(/^request-/, '');
}

/** Answers a permission or a plan. */
export function answerRequest(
  tabId: string,
  itemId: string,
  decision: 'allow' | 'allow_session' | 'deny',
  message?: string,
): void {
  if (isDaemonTab(tabId)) {
    daemon.answerRequest(tabId, itemId, decision, message);
    return;
  }
  useChatStore.getState().setRequest(tabId, itemId, decision === 'deny' ? 'denied' : 'allowed');
  send(tabId, { type: 'answer', id: bridgeId(itemId), decision, ...(message ? { message } : {}) });
  noteRecordChange(tabId, true);
}

/**
 * Allows a permission and applies one of the CLI's own suggestions with it, by index: the plugin
 * hands the CLI its own object back. `label` is how the option read, for the line it leaves.
 */
export function answerWithOption(
  tabId: string,
  itemId: string,
  option: PermissionOption,
  label: string,
): void {
  // The wire takes eight suggestions at most; anything else names none of them.
  if (!Number.isInteger(option.index) || option.index < 0 || option.index > 7) return;
  if (isDaemonTab(tabId)) {
    // The daemon follows the CLI's mode itself.
    daemon.answerWithOption(tabId, itemId, option, label);
    return;
  }
  useChatStore.getState().setRequest(tabId, itemId, 'allowed', label);
  send(tabId, {
    type: 'answer',
    id: bridgeId(itemId),
    decision: 'allow',
    suggestion: option.index,
    ...(label ? { label } : {}),
  });
  noteRecordChange(tabId, true);
  const target = option.kind === 'mode' ? option.subjects[0] : undefined;
  if (target) void catchUpMode(tabId, target);
}

/** The CLI switches its mode as it takes the answer: the menu follows once the footer says so. */
async function catchUpMode(tabId: string, target: string): Promise<void> {
  const { syncMode } = await import('./modeControl');
  for (let waited = 0; waited <= MODE_CATCH_UP_MS; waited += MODE_POLL_MS) {
    syncMode(tabId);
    if (useChatStore.getState().chats[tabId]?.mode === target) return;
    await new Promise((resolve) => window.setTimeout(resolve, MODE_POLL_MS));
  }
}

/**
 * Esc in the chat view, once nothing open took it: the first waiting card is refused if it asks
 * for permission or to start a sub-session; else a running turn stops. True when it did either.
 */
export function escapeChat(tabId: string): boolean {
  const chat = useChatStore.getState().chats[tabId];
  if (chat?.phase !== 'active' || chat.pane !== 'chat') return false;
  const first = chat.items.find((item) => item.kind === 'request' && item.state === 'pending');
  if (first?.kind === 'request' && first.request === 'permission') {
    answerRequest(tabId, first.id, 'deny');
    return true;
  }
  // A sub-session not started yet is skipped, as a permission is refused: the turn goes on.
  if (first?.kind === 'request' && first.request === 'session') {
    skipAsked(tabId, first.id);
    return true;
  }
  if (chat.isRunning) {
    stopTurn(tabId);
    return true;
  }
  return false;
}

/** Answers a question: each question's text maps to the chosen label or labels. */
export function answerQuestion(
  tabId: string,
  itemId: string,
  answers: Record<string, string>,
): void {
  const label = Object.values(answers).join('、');
  if (isDaemonTab(tabId)) {
    daemon.answerQuestion(tabId, itemId, label, answers);
    return;
  }
  useChatStore.getState().setRequest(tabId, itemId, 'allowed', label);
  send(tabId, {
    type: 'answer',
    id: bridgeId(itemId),
    decision: 'allow',
    answers,
    ...(label ? { label } : {}),
  });
  noteRecordChange(tabId, true);
}

/** Shows chat or terminal. The bridge hands waiting questions to the terminal's own dialog. */
export function showChatPane(tabId: string, pane: 'chat' | 'terminal'): void {
  if (pane === 'terminal' && openTerminalElsewhere(tabId)) return;
  if (isDaemonTab(tabId)) {
    daemon.showPane(tabId, pane);
    return;
  }
  useChatStore.getState().showPane(tabId, pane);
  send(tabId, { type: 'view', view: pane });
  noteRecordChange(tabId);
}

/**
 * The effort the person picks is kept for the folder too; a choice the app makes for them is not.
 * The model is not: `/model` keeps it as the CLI's own default for new sessions.
 */
export function rememberChoice(tabId: string, patch: { effort?: string | null }): void {
  const folder = folders.get(tabId);
  if (folder) rememberFolderPrefs(folder.instance, folder.cwd, patch);
}

/** Asks the CLI to switch; `ultracodeControl` finds out whether it did. */
export function requestUltracode(tabId: string, isOn: boolean): void {
  send(tabId, { type: 'set_ultracode', isOn });
}

export function refreshContext(tabId: string): void {
  if (isDaemonTab(tabId)) daemon.refresh(tabId, 'context');
  else send(tabId, { type: 'context' });
}

export function refreshUsage(tabId: string): void {
  if (isDaemonTab(tabId)) daemon.refresh(tabId, 'usage');
  else send(tabId, { type: 'usage' });
}

export function refreshMcp(tabId: string): void {
  if (isDaemonTab(tabId)) daemon.refresh(tabId, 'mcp');
  else send(tabId, { type: 'read_mcp' });
}

/**
 * Runs the CLI's own `/mcp reconnect` for `server` (or `all`) once the session is idle, and
 * resolves to what the CLI said; null when no answer came. How the server stands afterwards
 * reaches the store as `mcp`.
 */
export function reconnectMcp(
  tabId: string,
  server: string,
): Promise<Extract<ChatEvent, { kind: 'mcp_reconnect' }> | null> {
  if (isDaemonTab(tabId)) return daemon.reconnectMcp(tabId, server);
  return requestAnswer(tabId, { type: 'reconnect_mcp', server }, MCP_RECONNECT_TIMEOUT_MS);
}
