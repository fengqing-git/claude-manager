// Going back to before a prompt. The conversation part is the existing copy of the session up to
// that prompt. The CLI keeps the file checkpoints itself and offers no plugin call to restore
// them, so the files part hands over to its own `/rewind` menu in the terminal; the person picks
// the prompt and Restore code there.
import { type BranchButton, type BranchResult, branch, type Draft } from '../branch/branchActions';
import { showChatPane } from '../chatActions';
import { type ChatItem, isBusy } from '../chatModel';
import { useChatStore } from '../chatStore';
import { canBranchSessions } from '../cliSupport';
import { sendMessage } from '../composerSend';

export type RewindKind = 'both' | 'conversation' | 'files';

/** "Before prompt P". */
export interface RewindPoint {
  promptId: string;
  /** P's id in the session file; the conversation can only go back once it has one. */
  ref: string | undefined;
  text: string;
}

function pointOf(item: ChatItem | undefined): RewindPoint | null {
  return item?.kind === 'user' ? { promptId: item.id, ref: item.ref, text: item.text } : null;
}

/** Before this prompt. */
export function rewindPointAt(items: readonly ChatItem[], promptId: string): RewindPoint | null {
  return pointOf(items.find((item) => item.id === promptId));
}

/** At the end of a turn: before the prompt after it. Null on the last turn, which is the present. */
export function rewindPointAfter(items: readonly ChatItem[], itemId: string): RewindPoint | null {
  const index = items.findIndex((item) => item.id === itemId);
  if (index < 0) return null;
  return pointOf(items.slice(index + 1).find((item) => item.kind === 'user'));
}

function rewindConversation(
  tabId: string,
  point: RewindPoint,
  draft: Draft | null,
  button: BranchButton,
): Promise<BranchResult> {
  if (!point.ref) return Promise.resolve('failed');
  return branch(tabId, { at: point.ref, mode: 'before' }, 'rewind', 'prompt', draft, button);
}

/** Opens the CLI's own `/rewind` menu and shows the terminal; false if it could not be typed. */
async function openRewindMenu(tabId: string): Promise<boolean> {
  if (!(await sendMessage(tabId, '/rewind', []))) return false;
  showChatPane(tabId, 'terminal');
  return true;
}

/**
 * Rewinds to before `point`. The conversation alone is done here; files are handed over to the
 * terminal, and with `both` the conversation follows once the person is back (`finishRewind`).
 */
export async function rewind(
  tabId: string,
  point: RewindPoint,
  kind: RewindKind,
  draft: Draft | null,
  button: BranchButton = 'rewind',
): Promise<'done' | 'handed_over' | 'failed' | 'busy'> {
  const chat = useChatStore.getState().chats[tabId];
  if (chat?.phase !== 'active') return 'failed';
  if (isBusy(chat)) return 'busy';
  // Copying the session file is tried only on CLI versions it was tested with.
  if (kind !== 'files' && (!point.ref || !canBranchSessions(chat.cli))) return 'failed';
  if (kind === 'conversation') return rewindConversation(tabId, point, draft, button);
  if (!(await openRewindMenu(tabId))) return 'failed';
  // The card that offers the conversation half shows once the person is back in the chat view.
  if (kind === 'both') useChatStore.getState().setPendingRewind(tabId, point);
  return 'handed_over';
}

/** The conversation half of `both`, once the files were restored in the terminal. */
export async function finishRewind(tabId: string, draft: Draft | null): Promise<BranchResult> {
  const chat = useChatStore.getState().chats[tabId];
  const point = chat?.pendingRewind;
  if (!point) return 'failed';
  useChatStore.getState().setPendingRewind(tabId, null);
  if (isBusy(chat)) return 'busy';
  return rewindConversation(tabId, point, draft, 'rewind_with_files');
}

/** The person chose not to rewind the conversation after all. */
export function cancelRewind(tabId: string): void {
  useChatStore.getState().setPendingRewind(tabId, null);
}
