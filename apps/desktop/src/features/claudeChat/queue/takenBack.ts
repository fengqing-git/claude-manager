// Entries the person took back or deleted: they left the waiting list without being sent.
import type { QueuedPrompt } from '../chatModel';
import { useChatStore } from '../chatStore';

const takenBack = new Set<string>();

function waitingOf(tabId: string): readonly QueuedPrompt[] {
  return useChatStore.getState().chats[tabId]?.waiting ?? [];
}

/** Whether an entry that left the list was taken back, said once. */
export function wasTakenBack(entryId: string): boolean {
  return takenBack.delete(entryId);
}

/** Runs a take back; says how many entries it moved into the box, which were not sent. */
export function trackTakeBack<T>(tabId: string, take: () => T): { result: T; moved: number } {
  const before = waitingOf(tabId);
  const result = take();
  const after = new Set(waitingOf(tabId).map((entry) => entry.id));
  let moved = 0;
  for (const entry of before) {
    if (after.has(entry.id)) continue;
    takenBack.add(entry.id);
    moved += 1;
  }
  return { result, moved };
}
