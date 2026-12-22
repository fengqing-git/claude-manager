import { closeTab } from '@/features/terminal/tabActions';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { Draft } from '../branch/branchActions';
import { leaveHandover } from '../branch/handover';
import { isBusy } from '../chatModel';
import { useChatStore } from '../chatStore';
import { engineOption } from '../engine/engineControl';
import { modeAhead } from '../viewer/daemonControls';
import { carryLaunchChoice } from '../worktree/worktreeLaunch';
import { carryWorktreeStart } from '../worktree/worktreeStore';

/** Nothing was said and nothing runs: the conversation has no place it belongs to yet. */
function isMovable(tabId: string): boolean {
  const tab = useTerminalStore.getState().tabs[tabId];
  const chat = useChatStore.getState().chats[tabId];
  return (
    tab !== undefined &&
    chat !== undefined &&
    !tab.resume &&
    !tab.worktree &&
    chat.worktree === null &&
    !isBusy(chat) &&
    !chat.items.some((item) => item.kind === 'user')
  );
}

/**
 * Moves a new, still empty conversation to `folder`: a Claude tab opens there right after this
 * one, with the same mode, model, effort, worktree choice and draft, and this one closes.
 */
export function moveToFolder(tabId: string, folder: string, draft: Draft | null): boolean {
  const tab = useTerminalStore.getState().tabs[tabId];
  const chat = useChatStore.getState().chats[tabId];
  if (!tab || !chat || tab.cwd === folder || !isMovable(tabId)) return false;
  // Until the CLI's mode is known, the one the tab was opened in goes along.
  const mode = chat.isModeKnown ? modeAhead(tabId) : tab.mode;
  // Manual approval nobody chose is the CLI's own choice, which the account's settings may make.
  const isModeChosen = tab.mode !== undefined || mode !== 'default';
  const opened = useTerminalStore.getState().openTab(tab.slot, 'claude', folder, {
    chat: true,
    after: tabId,
    ...(mode && isModeChosen ? { mode } : {}),
    ...engineOption(tabId),
  });
  carryWorktreeStart(tabId, opened, folder);
  carryLaunchChoice(tabId, opened);
  if (draft && (draft.text.trim() !== '' || draft.images.length > 0 || draft.files.length > 0)) {
    const { text, images, files } = draft;
    leaveHandover(opened, { text, saved: null, waiting: images, files });
  }
  closeTab(tabId);
  return true;
}
