// The chat store's side of tabs on the daemon's engine: how they read as `ChatState`s, and the
// one way their viewer changes.
import { i18n } from '@/i18n';
import { installDaemonProjection, useChatStore } from '../chatStore';
import { optionLabel } from '../permission/PermissionOptions';
import { applyViewerInput, type ViewerAction, type ViewerInput } from './chatViewer';
import { projectDaemonChat } from './daemonProjection';
import { type DaemonChatState, settleLocal } from './daemonState';
import type { ProjectionWords } from './toChatState';

/** One object for the life of the app: rows made with it are kept while it is the same. */
const WORDS: ProjectionWords = {
  optionLabel: (option) => optionLabel(option, i18n.t.bind(i18n)),
};

let isInstalled = false;

/** Tells the chat store how a tab on this engine reads; before the first one is put in it. */
export function ensureProjection(): void {
  if (isInstalled) return;
  isInstalled = true;
  installDaemonProjection((viewer) => projectDaemonChat(viewer, WORDS));
}

export function daemonChatOf(tabId: string): DaemonChatState | null {
  return useChatStore.getState().viewers[tabId] ?? null;
}

export function changeDaemonChat(
  tabId: string,
  change: (state: DaemonChatState) => DaemonChatState,
): void {
  ensureProjection();
  useChatStore.getState().changeViewer(tabId, change);
}

/** Puts the tab's viewer in the chat store, in place of whatever the tab showed. */
export function putDaemonChat(tabId: string, state: DaemonChatState): void {
  ensureProjection();
  useChatStore.getState().putViewer(tabId, state);
}

/** Gives the tab's viewer one input; returns what it asks for, which the caller carries out. */
export function feedViewer(tabId: string, input: ViewerInput): readonly ViewerAction[] {
  let actions: readonly ViewerAction[] = [];
  changeDaemonChat(tabId, (state) => {
    const step = applyViewerInput(state.viewer, input);
    actions = step.actions;
    if (step.viewer === state.viewer) return state;
    return settleLocal({ ...state, viewer: step.viewer });
  });
  return actions;
}
