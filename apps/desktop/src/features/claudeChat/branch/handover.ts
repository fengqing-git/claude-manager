// What a tab's message box gets, when it was opened to go back to a message or another view
// suggests what to send.
import { create } from 'zustand';
import type { SavedImages } from '../chatModel';
import type { PendingFile } from '../composerFiles';

export interface Handover {
  text: string;
  /** The images of the message gone back to, still in the old session's file. */
  saved: SavedImages | null;
  /** Images that were waiting in the old tab's box. */
  waiting: readonly Blob[];
  /** Files that were waiting there. */
  files: readonly PendingFile[];
  /** Send it once the new tab's prompt can take it, instead of leaving it in the box. */
  send?: boolean;
}

const handovers = new Map<string, Handover>();

/** Counts handovers per tab, so a chat already up hears of a new one. */
export const useHandoverSerial = create<{ serial: Record<string, number> }>()(() => ({
  serial: {},
}));

export function leaveHandover(tabId: string, handover: Handover): void {
  handovers.set(tabId, handover);
  useHandoverSerial.setState((state) => ({
    serial: { ...state.serial, [tabId]: (state.serial[tabId] ?? 0) + 1 },
  }));
}

/** What waits for a tab, left where it is. */
export function peekHandover(tabId: string): Handover | null {
  return handovers.get(tabId) ?? null;
}

/** Taken once: the box is filled when the tab's chat is up, and never again. */
export function takeHandover(tabId: string): Handover | null {
  const handover = handovers.get(tabId) ?? null;
  handovers.delete(tabId);
  return handover;
}

export function joinDraft(prompt: string, draft: string): string {
  return [prompt, draft].filter((part) => part.trim() !== '').join('\n\n');
}
