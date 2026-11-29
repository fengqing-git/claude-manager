import { closeTab } from '@/features/terminal/tabActions';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { Draft } from './branch/branchActions';
import { joinDraft, leaveHandover } from './branch/handover';
import { type ChatMode, isBusy, type QueuedPrompt } from './chatModel';
import { useChatStore } from './chatStore';
import { ownSession } from './ownSession';
import { launchForSession } from './worktree/worktreeLaunch';
import { carryWorktreeStart } from './worktree/worktreeStore';

/** Messages still waiting go along ahead of the box's contents, as they would come back to it. */
function withWaiting(draft: Draft | null, waiting: readonly QueuedPrompt[]): Draft | null {
  if (waiting.length === 0) return draft;
  const texts = waiting.map((entry) => entry.text).filter((text) => text.trim() !== '');
  return {
    text: joinDraft(texts.join('\n\n'), draft?.text ?? ''),
    images: [
      ...waiting.flatMap((entry) => entry.images.map((image) => image.file)),
      ...(draft?.images ?? []),
    ],
  };
}

/**
 * Starts this tab's conversation again in a new `claude` that launches in `mode`, in the same
 * place, and closes this one. The CLI's file only exists once something was sent, so a tab with
 * nothing in it starts fresh, in the worktree this one is in. Whatever waits in the box goes
 * along, and so does whatever waits to be sent.
 */
export function relaunch(tabId: string, mode: ChatMode, given: Draft | null): boolean {
  const chat = useChatStore.getState().chats[tabId];
  const tab = useTerminalStore.getState().tabs[tabId];
  if (!chat || !tab || isBusy(chat)) return false;
  const draft = withWaiting(given, chat.waiting);
  // Until a fork has a file of its own, the past it shows is the original's, made again from it.
  const own = ownSession(chat, tab);
  const resume = own ?? tab.resume;
  const opened = useTerminalStore.getState().openTab(tab.slot, 'claude', tab.cwd, {
    chat: true,
    after: tabId,
    mode,
    // A resumed session goes back to its worktree by itself.
    ...(resume ? { resume } : launchForSession(tabId)),
    ...(!own && tab.fork ? { fork: true } : {}),
    // Nothing said yet: it starts under the same id, which a sub-session's parent knows it by.
    ...(!resume && tab.newSession ? { newSession: tab.newSession } : {}),
    ...(tab.parent ? { parent: tab.parent } : {}),
  });
  if (!resume) carryWorktreeStart(tabId, opened, tab.cwd);
  if (draft && (draft.text.trim() !== '' || draft.images.length > 0)) {
    leaveHandover(opened, { text: draft.text, saved: null, waiting: draft.images });
  }
  closeTab(tabId);
  return true;
}
