import { closeTab } from '@/features/terminal/tabActions';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { type ChatItem, type ChatMode, isBusy } from '../chatModel';
import { send } from '../chatRoute';
import { useChatStore } from '../chatStore';
import type { PendingFile } from '../composerFiles';
import { engineOption } from '../engine/engineControl';
import { beginCopyRequest, type CopiedSession } from '../history/historyStore';
import { logChatTab } from '../sessionLog';
import { carrySubSession } from '../subSession/subSessionIds';
import { modeAhead } from '../viewer/daemonControls';
import { launchForSession } from '../worktree/worktreeLaunch';
import { joinDraft, leaveHandover } from './handover';
import { leftConversation, settleRewind } from './rewoundOriginal';

/** Where a new session starts: before a prompt, or after everything so far. */
export type BranchPoint = { at: string; mode: 'before' } | { at: null; mode: 'all' };

export interface Draft {
  text: string;
  images: readonly Blob[];
  files: readonly PendingFile[];
}

export type BranchResult = 'done' | 'failed' | 'busy';

/** The button that asked, for gui.log: the pencil, the rewind menu's two ways, or the fork's. */
export type BranchButton = 'edit' | 'rewind' | 'rewind_with_files' | 'fork';

const working = new Set<string>();

function copySession(
  tabId: string,
  session: string,
  point: BranchPoint,
): Promise<CopiedSession | null> {
  return new Promise((resolve) => {
    const requestId = beginCopyRequest(tabId, resolve);
    send(tabId, { type: 'copy_session', requestId, id: session, at: point.at, mode: point.mode });
  });
}

/**
 * Where forking from a reply starts: before the next prompt, or after everything when it was the
 * last. Null while that prompt has no place in the file yet.
 */
export function pointAfter(items: readonly ChatItem[], itemId: string): BranchPoint | null {
  const index = items.findIndex((item) => item.id === itemId);
  const next = items.slice(index + 1).find((item) => item.kind === 'user');
  if (index < 0) return null;
  if (!next) return { at: null, mode: 'all' };
  return next.kind === 'user' && next.ref ? { at: next.ref, mode: 'before' } : null;
}

/**
 * The mode the new tab starts in: the conversation's own. A fork is a conversation of its own, so
 * full access, which is given to one tab at a time, stays behind: its folder's mode goes for it.
 */
function modeOption(mode: ChatMode | undefined, kind: 'rewind' | 'fork'): { mode?: ChatMode } {
  return !mode || (kind === 'fork' && mode === 'bypass') ? {} : { mode };
}

/**
 * Starts a session from part of this one, from a copy of its file: the old session is only read.
 * Rewinding takes this tab's place, and the CLI here ends; forking opens beside it. Going back to a
 * prompt (`from` it) puts it in the new tab's box, with whatever was waiting in this one after it;
 * forking from a reply starts with an empty box, though the copy ends where the next prompt was.
 * A rewind leaves the old session in the list, marked and announced once the copy is up.
 */
export async function branch(
  tabId: string,
  point: BranchPoint,
  kind: 'rewind' | 'fork',
  from: 'prompt' | 'reply',
  draft: Draft | null,
  button: BranchButton = kind,
): Promise<BranchResult> {
  const chat = useChatStore.getState().chats[tabId];
  const tab = useTerminalStore.getState().tabs[tabId];
  if (!chat?.sessionId || !tab || isBusy(chat)) return 'failed';
  if (working.has(tabId)) return 'busy';
  working.add(tabId);
  try {
    const session = chat.sessionId;
    const copied = await copySession(tabId, session, point);
    // While the tab is still there to describe; which button it was tells a report's story.
    logChatTab(
      tabId,
      copied ? "a chat tab's session was copied" : "a chat tab's session copy failed",
      { button },
    );
    if (!copied) return 'failed';
    const opened = useTerminalStore.getState().openTab(tab.slot, 'claude', tab.cwd, {
      chat: true,
      after: tabId,
      // A resumed copy goes back to its worktree by itself; an empty one starts in it.
      ...(copied.id ? { resume: copied.id } : launchForSession(tabId)),
      ...engineOption(tabId),
      // One being switched to counts already: a switch out of full access takes a while. Until the
      // conversation's own is known, the tab's goes.
      ...modeOption(chat.isModeKnown ? modeAhead(tabId) : tab.mode, kind),
      // Rewound, a sub-session stays where it was, under the id its parent knows it by.
      ...(kind === 'rewind' && tab.parent ? { parent: tab.parent } : {}),
    });
    const goesOn = copied.id ?? useTerminalStore.getState().tabs[opened]?.newSession;
    if (kind === 'rewind' && goesOn) carrySubSession(tabId, goesOn);
    if (from === 'prompt' && point.mode === 'before') {
      leaveHandover(opened, {
        text: joinDraft(copied.prompt, draft?.text ?? ''),
        saved: copied.images > 0 ? { session, ref: point.at, count: copied.images } : null,
        waiting: draft?.images ?? [],
        files: draft?.files ?? [],
      });
    }
    if (kind === 'rewind') {
      const left = leftConversation(tabId, session);
      closeTab(tabId);
      void settleRewind(left, goesOn);
    }
    return 'done';
  } finally {
    working.delete(tabId);
  }
}
