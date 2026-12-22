// A tab's walk through Claude Code's prompt history with ↑ and ↓, as in the terminal: ↑ shows the
// next older prompt, ↓ the next newer one, and past the newest what the box held before comes
// back: its text, images and files, which the walk keeps aside meanwhile. Pages load as the walk
// needs them, the first on the first ↑; presses made while one loads count once it is there.
// Kept outside React, like the draft, so a walk outlives the box's view; what it loaded goes
// when it ends, and the next ↑ asks again.
import { create } from 'zustand';
import { MAX_PROMPT_CHARS } from '../composerFiles';
import type { SendOutcome } from '../composerSend';
import {
  type ComposerDraft,
  readDraft,
  restoreDraft,
  setDraftText,
  takeDraft,
} from '../draft/draftStore';
import { releaseImage } from '../kit/imageBlobs';
import { loadPage } from './historyPages';

/** Puts text in the box and the caret at `caret`. */
export type Put = (text: string, caret: number) => void;

export interface Walk {
  /** Newest first, as far as pages loaded. */
  readonly prompts: readonly string[];
  /** Where the next page starts; null once there is none. */
  readonly next: string | null;
  /** The prompt the box shows, by its place in `prompts`; -1 before the first. */
  readonly at: number;
  /** What the box held before the first prompt showed; null until then. */
  readonly kept: ComposerDraft | null;
  /** The text the walk put in the box last: once the box holds other text, it was changed. */
  readonly shown: string;
  /** The page being loaded, by the number it was asked under; null while none is. */
  readonly loading: number | null;
  /** The box's text when that page was asked for: typing since keeps the walk where it is. */
  readonly asked: string;
  /** Presses waiting for that page: ↑ adds one, ↓ takes one away. */
  readonly pending: number;
}

export const usePromptWalks = create<{ walks: Record<string, Walk> }>()(() => ({ walks: {} }));

let asks = 0;

function walkOf(tabId: string): Walk | undefined {
  return usePromptWalks.getState().walks[tabId];
}

function write(tabId: string, walk: Walk | null): void {
  usePromptWalks.setState((state) => {
    const { [tabId]: _previous, ...others } = state.walks;
    return { walks: walk === null ? others : { ...others, [tabId]: walk } };
  });
}

function show(tabId: string, walk: Walk, at: number, caret: 'start' | 'end', put: Put): void {
  // Cut as the box cuts, so `shown` is what it holds.
  const text = (walk.prompts[at] ?? '').slice(0, MAX_PROMPT_CHARS);
  write(tabId, { ...walk, at, shown: text });
  put(text, caret === 'start' ? 0 : text.length);
}

function ask(tabId: string, walk: Walk, put: Put): void {
  const loading = ++asks;
  write(tabId, { ...walk, loading, asked: readDraft(tabId).text, pending: 1 });
  void loadPage(tabId, walk.kept === null ? null : walk.next).then((page) => {
    const now = walkOf(tabId);
    if (now?.loading !== loading) return;
    const isTyped = readDraft(tabId).text !== now.asked;
    const loaded: Walk = {
      ...now,
      prompts: [...now.prompts, ...(page?.prompts ?? [])],
      next: page === null ? now.next : (page.next ?? null),
      loading: null,
      pending: 0,
    };
    if (now.kept === null) {
      if (isTyped || now.pending <= 0 || loaded.prompts.length === 0) {
        write(tabId, null);
        return;
      }
      const kept = takeDraft(tabId);
      const shownFirst = Math.min(now.pending, loaded.prompts.length) - 1;
      show(tabId, { ...loaded, kept }, shownFirst, 'end', put);
      return;
    }
    const at = Math.min(now.at + now.pending, loaded.prompts.length - 1);
    if (isTyped || at <= now.at) write(tabId, loaded);
    else show(tabId, loaded, at, 'end', put);
  });
}

/** Ends the walk: what the box held before it is back, ahead of what it holds now. */
function putBack(tabId: string, walk: Walk): void {
  write(tabId, null);
  // Images and files added meanwhile stay, after the ones kept.
  if (walk.kept !== null) restoreDraft(tabId, walk.kept);
}

/** Puts back what the box held before the walk, in place of the prompt it shows. */
function end(tabId: string, walk: Walk): void {
  if (walk.kept !== null) setDraftText(tabId, '');
  putBack(tabId, walk);
}

/** ↑: the next older prompt; false when there is none, and the key is the field's. */
export function walkUp(tabId: string, put: Put): boolean {
  const walk = walkOf(tabId);
  if (!walk) {
    const begun: Walk = {
      prompts: [],
      next: null,
      at: -1,
      kept: null,
      shown: '',
      loading: null,
      asked: '',
      pending: 0,
    };
    ask(tabId, begun, put);
    return true;
  }
  if (walk.loading !== null) {
    write(tabId, { ...walk, pending: walk.pending + 1 });
    return true;
  }
  if (walk.at + 1 < walk.prompts.length) {
    show(tabId, walk, walk.at + 1, 'end', put);
    return true;
  }
  if (walk.next === null) return false;
  ask(tabId, walk, put);
  return true;
}

/** ↓: the next newer prompt, past the newest what the box held; false outside a walk. */
export function walkDown(tabId: string, put: Put): boolean {
  const walk = walkOf(tabId);
  if (!walk) return false;
  if (walk.loading !== null) {
    const pending = walk.pending - 1;
    // Down to nothing before the first page came: no walk after all.
    if (walk.kept === null && pending <= 0) write(tabId, null);
    else write(tabId, { ...walk, pending: Math.max(0, pending) });
    return true;
  }
  if (walk.at > 0) {
    show(tabId, walk, walk.at - 1, 'start', put);
    return true;
  }
  end(tabId, walk);
  const text = readDraft(tabId).text;
  put(text, text.length);
  return true;
}

/**
 * The box was sent during a walk. Once the message went, or waits, what the box held before
 * comes back; one that stayed in the box keeps the walk, to send again or to leave with ↓.
 */
export function settleWalk(tabId: string, outcome: SendOutcome): void {
  const walk = walkOf(tabId);
  if (!walk) return;
  if (walk.kept !== null && outcome !== 'sent' && outcome !== 'queued') return;
  putBack(tabId, walk);
}

/** Something else is about to fill the box: the walk ends, and what it held before is back. */
export function leaveWalk(tabId: string): void {
  const walk = walkOf(tabId);
  if (walk) end(tabId, walk);
}

/**
 * The tab is about to close: its box holds what the person wrote and never sent, before the walk
 * and in a prompt they changed since. One shown as it was goes: it was sent long ago.
 */
export function closeWalk(tabId: string): void {
  const walk = walkOf(tabId);
  if (!walk) return;
  if (readDraft(tabId).text === walk.shown) end(tabId, walk);
  else putBack(tabId, walk);
}

/** The tab closed: what the walk kept aside goes, its previews released. */
export function forgetPromptHistory(tabId: string): void {
  const walk = walkOf(tabId);
  if (!walk) return;
  write(tabId, null);
  for (const image of walk.kept?.images ?? []) releaseImage(image.preview);
}
