// The message box's ↑ and ↓ through Claude Code's own prompt history, shared with the terminal
// (promptWalk.ts): ↑ only from the first row, ↓ only from the last, with nothing selected and no
// other key held. The box's own keys come first; the caller asks here last.
import { type KeyboardEvent, type RefObject, useLayoutEffect, useRef } from 'react';
import type { SendOutcome } from '../composerSend';
import { readDraft, setDraftText } from '../draft/draftStore';
import { caretRows } from './caretRows';
import { leaveWalk, type Put, settleWalk, usePromptWalks, walkDown, walkUp } from './promptWalk';

export interface PromptHistory {
  /** The box shows a prompt the walk brought back, unchanged: nothing in it is being typed. */
  isRecalled: boolean;
  /** Walks on ↑ or ↓, true when it did; a walk begins only when `canBegin`. */
  onKeyDown(event: KeyboardEvent<HTMLTextAreaElement>, canBegin: boolean): boolean;
  /** The box was sent. */
  settle(outcome: SendOutcome): void;
  /** Something else is about to fill the box. */
  leave(): void;
}

export function usePromptHistory(
  tabId: string,
  field: RefObject<HTMLTextAreaElement | null>,
  text: string,
): PromptHistory {
  const shown = usePromptWalks((state) => {
    const walk = state.walks[tabId];
    return walk?.kept ? walk.shown : null;
  });
  // Where the caret goes once the field shows what the walk put in it.
  const caret = useRef<number | null>(null);

  useLayoutEffect(() => {
    const at = caret.current;
    const element = field.current;
    if (at === null || element?.value !== text) return;
    caret.current = null;
    element.setSelectionRange(at, at);
  }, [field, text]);

  const put: Put = (next, at) => {
    const element = field.current;
    // Shown already, so no render is to come: the caret moves now.
    if (element?.value === next && readDraft(tabId).text === next) {
      element.setSelectionRange(at, at);
      return;
    }
    caret.current = at;
    setDraftText(tabId, next);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>, canBegin: boolean): boolean => {
    if (event.shiftKey || event.altKey || event.ctrlKey || event.metaKey) return false;
    const isUp = event.key === 'ArrowUp';
    if (!isUp && event.key !== 'ArrowDown') return false;
    const element = field.current;
    if (!element) return false;
    if (!canBegin && usePromptWalks.getState().walks[tabId] === undefined) return false;
    const rows = caretRows(element);
    if (!rows || !(isUp ? rows.isFirst : rows.isLast)) return false;
    const isWalked = isUp ? walkUp(tabId, put) : walkDown(tabId, put);
    if (isWalked) event.preventDefault();
    return isWalked;
  };

  return {
    isRecalled: shown === text,
    onKeyDown,
    settle: (outcome) => settleWalk(tabId, outcome),
    leave: () => leaveWalk(tabId),
  };
}
