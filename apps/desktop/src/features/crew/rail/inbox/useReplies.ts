// What is typed into the tray's cards and 駕駛員's questions, kept while they are out of sight: the
// rail goes as a task opens at the side, and one ask shows in the lead chat too.
import { create } from 'zustand';

interface Replies {
  drafts: Readonly<Record<string, string>>;
  /** Cards whose box for the person's own words is open. */
  open: Readonly<Record<string, boolean>>;
  /** The box to take the keyboard as it shows: the one the person just opened. */
  focus: string | null;
  /** Cards being answered, which may go before the answer comes back. */
  sending: Readonly<Record<string, boolean>>;
}

const NONE: Replies = { drafts: {}, open: {}, focus: null, sending: {} };

export const useReplies = create<Replies>()(() => NONE);

export function setSending(key: string, isSending: boolean): void {
  useReplies.setState(({ sending }) => ({ sending: { ...sending, [key]: isSending } }));
}

export function setDraft(key: string, text: string): void {
  useReplies.setState(({ drafts }) => ({ drafts: { ...drafts, [key]: text } }));
}

export function openReply(key: string): void {
  useReplies.setState(({ open }) => ({ open: { ...open, [key]: true }, focus: key }));
}

/** Closed, what was typed stays for the next time. */
export function closeReply(key: string): void {
  useReplies.setState(({ open }) => ({ open: { ...open, [key]: false } }));
}

/** Whether `key` asked for the keyboard; asked once. */
export function takeFocus(key: string): boolean {
  if (useReplies.getState().focus !== key) return false;
  useReplies.setState({ focus: null });
  return true;
}

/** Sent, or gone: nothing of it is kept. */
export function forgetReply(key: string): void {
  useReplies.setState(({ drafts, open }) => {
    const { [key]: _draft, ...keptDrafts } = drafts;
    const { [key]: _open, ...keptOpen } = open;
    return { drafts: keptDrafts, open: keptOpen };
  });
}

/** For tests: as on the first run. */
export function resetReplies(): void {
  useReplies.setState(NONE);
}
