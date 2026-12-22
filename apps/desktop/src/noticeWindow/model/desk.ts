import type { DeskNotice, DeskNoticeEnd, DeskNoticeLeft, DeskNotices } from '@/ipc/types';
import type { NoticeLook, ShellMessage } from '../shell/shell';
import { type Asks, asksOf, cardOf } from './asks';
import {
  answersOf,
  blankEntry,
  type Entry,
  fitted,
  isGiven,
  isSetback,
  OPEN,
  type Outcome,
  type Phase,
  type Problem,
  pageOf,
  questionsOf,
  type Reply,
  withPage,
} from './entry';

// Everything the window knows, and every way it changes. What a card looks like on its way in or
// out is the stack's affair: here a card is there, or it is not.

export interface Card {
  /** Its notice's, but for one that came to ask something else (`asks`). */
  id: string;
  notice: DeskNotice;
  entry: Entry;
  /**
   * Why the daemon has it no more, while it stays all the same: to say so, with the words typed in
   * it, or to say what became of the answer given here.
   */
  why: DeskNoticeEnd | null;
  /** With `why` `answered`: the sub-session it was about did not start, for this. */
  refusal?: DeskNoticeLeft['refusal'];
}

export interface DeskState {
  look: NoticeLook;
  isConnected: boolean;
  isOperated: boolean;
  isShown: boolean;
  /** How often it came on screen or changed places: each time, presses wait a moment. */
  arrivals: number;
  isInside: boolean;
  hasKeyboard: boolean;
  /** The daemon's list as it last came. */
  list: DeskNotices;
  asks: Asks;
  /** The cards the person is done with, while the daemon's list still has them. */
  away: readonly string[];
  /** The one nearest the corner first. */
  cards: readonly Card[];
  /** The one card that shows in full. */
  openId: string | null;
  /** The person opened that one themself. */
  isChosen: boolean;
  /** Every notice shows, not only those that fit. */
  isListing: boolean;
}

export type DeskAction =
  | { type: 'heard'; message: ShellMessage }
  | { type: 'opened'; id: string }
  | { type: 'listed'; isListing: boolean }
  /** The cards came to stand elsewhere, though the pile is the same. */
  | { type: 'moved' }
  | { type: 'typed'; id: string; text: string }
  | { type: 'picked'; id: string; label: string }
  /** On to the next question, or, after the last, the answers wait to go out. */
  | { type: 'submitted'; id: string; isTyped: boolean }
  | { type: 'turned'; id: string; by: 1 | -1 }
  | { type: 'sending'; id: string; reply: Reply }
  | { type: 'settled'; id: string; outcome: Outcome }
  | { type: 'refused'; id: string; problem: Problem; key: string | null }
  /** Somebody answered first: said on the card, never passed off as the answer given here. */
  | { type: 'beaten'; id: string }
  /** The person is told first what their words would come to. */
  | { type: 'warned'; id: string; of: 'wordless' | 'parting' }
  /** Back to where nothing is on its way: taken back, or thought better of. */
  | { type: 'returned'; id: string }
  | { type: 'putAway'; ids: readonly string[]; isTold?: boolean }
  /** The daemon did not hear that they were put away. */
  | { type: 'restored'; ids: readonly string[] }
  | { type: 'dropped'; id: string };

const NOTHING: DeskNotices = { epoch: '', revision: 0, notices: [], more: 0 };

export function blankDesk(look: NoticeLook): DeskState {
  return {
    look,
    isConnected: false,
    isOperated: false,
    isShown: false,
    arrivals: 0,
    isInside: false,
    hasKeyboard: false,
    list: NOTHING,
    asks: new Map(),
    away: [],
    cards: [],
    openId: null,
    isChosen: false,
    isListing: false,
  };
}

/**
 * Why nothing can be done with a card any more. Not while an answer given here is on its way:
 * that may be what took the notice off the list.
 */
export function endOf({ entry, why }: Card): DeskNoticeEnd | null {
  return entry.phase.kind === 'open' ? why : null;
}

/** There is nothing left to answer on it, nor to put off: it only says how it ended. */
export function isOver({ entry, why }: Card): boolean {
  return why !== null && (entry.phase.kind === 'open' || entry.phase.kind === 'failed');
}

/** Something of the person's is under way on it: nothing moves it, and it stays open. */
export function isBusy(card: Card): boolean {
  const { phase, pages } = card.entry;
  // What only has to start by now needs nobody to look on, however long that takes.
  if (phase.kind === 'starting') return false;
  return !isOver(card) && (phase.kind !== 'open' || pages.some(isGiven));
}

/** The person has yet to do something about it. */
export function isWaiting(card: Card): boolean {
  const { entry, notice } = card;
  return notice.group === 'needsYou' && !isOver(card) && entry.phase.kind !== 'starting';
}

/** The person is at the cards: their order and the open one hold still, and news goes on top. */
export function isHeld(state: DeskState): boolean {
  return state.isInside || state.hasKeyboard || state.cards.some(isBusy);
}

/** The daemon's order, for the cards it still has; one it took back keeps its place. */
function inOrder(state: DeskState): readonly Card[] {
  const { list, asks } = state;
  const rank = new Map(list.notices.map((notice, index) => [cardOf(asks, notice), index]));
  const place = (card: Card) => rank.get(card.id) ?? 0;
  const known = state.cards
    .filter((card) => rank.has(card.id))
    .sort((a, b) => place(a) - place(b))
    .values();
  return state.cards.map((card) => (rank.has(card.id) ? (known.next().value ?? card) : card));
}

/** Puts the cards in order and opens the one to look at, unless the person is at them. */
function arranged(state: DeskState): DeskState {
  const isStill = isHeld(state);
  const cards = isStill ? state.cards : inOrder(state);
  const isListing = state.isListing && cards.length > 1;
  // One that only says where it waits now is a line, and leaves the room to the next.
  const standing = cards.filter((card) => card.entry.phase.kind !== 'told');
  const hasOpen = standing.some((card) => card.id === state.openId);
  if (hasOpen && (state.isChosen || isStill)) return { ...state, cards, isListing };
  return { ...state, cards, isListing, openId: standing[0]?.id ?? null, isChosen: false };
}

const phased = (entry: Entry, phase: Phase): Entry => ({ ...entry, phase });

type Left = Pick<DeskNoticeLeft, 'why' | 'refusal'>;

/** What became of the start agreed to on a card, now that the notice is off the list. */
function begun(card: Card, { why, refusal }: Left): Card | null {
  const { entry } = card;
  if (why === 'answered' && refusal === undefined) {
    return { ...card, why: null, entry: phased(entry, { kind: 'sent', outcome: 'started' }) };
  }
  // The person is at it in the app, or did not want to wait for it here.
  if (why === 'seen' || why === 'putAway') return null;
  const reply: Reply = { kind: 'startSession' };
  const failed: Phase = { kind: 'failed', problem: 'start', reply, key: null, refusal };
  return { ...card, why, entry: phased(entry, failed) };
}

/** The answer got there after all, though the line broke before that was heard. */
function arrived(card: Card, refusal: Left['refusal']): Card | null {
  return refusal === undefined ? null : begun(card, { why: 'answered', refusal });
}

/** What becomes of a card the daemon's list no longer has. */
function takenBack(card: Card, left: Left | undefined): Card | null {
  const { phase } = card.entry;
  const why = left?.why;
  switch (phase.kind) {
    // Its own answer may be what took it back: that one's end says so.
    case 'sending':
      return { ...card, why: why ?? 'over', refusal: left?.refusal };
    case 'starting':
      return begun(card, left ?? { why: 'over' });
    case 'sent':
    case 'told':
      return card;
    case 'failed':
      // What came of the answer given here stays until the person has read it.
      if (isSetback(phase.problem)) return { ...card, why: card.why ?? why ?? 'over' };
      if (phase.problem === 'offline' && why === 'answered') return arrived(card, left?.refusal);
      break;
  }
  // With something picked or typed it stays to say so, or it would seem to have gone out.
  if (!card.entry.pages.some(isGiven)) return card.why === null ? null : card;
  return { ...card, why: why ?? 'over', entry: { ...card.entry, phase: OPEN } };
}

/** The card with its notice as it is now; `isSameRun`: from the daemon that had it before. */
function renewed(card: Card, notice: DeskNotice, isSameRun: boolean): Card {
  const { phase } = card.entry;
  // Asked anew after an answer that came to nothing, or one that went with the daemon that was
  // about to act on it: that one is over with.
  const isAnew =
    (phase.kind === 'failed' && isOver(card)) || (phase.kind === 'starting' && !isSameRun);
  const entry = isAnew ? blankEntry(notice) : fitted(card.entry, notice);
  return { ...card, notice, entry, why: null, refusal: undefined };
}

function takeList(state: DeskState, list: DeskNotices): DeskState {
  // Whoever sits down here next finds nothing of it, and nothing goes out in their name.
  if (list.isSignedOut) return { ...state, list, asks: new Map(), away: [], cards: [] };
  const held = state.cards.map(({ notice }) => notice.id);
  const asks = asksOf(list, state.asks, held);
  const incoming = new Map(list.notices.map((notice) => [cardOf(asks, notice), notice]));
  const ends = new Map(list.left?.map((left) => [left.id, left]));
  const isSameRun = list.epoch === state.list.epoch;
  const away = state.away.filter((id) => incoming.has(id));
  const cards: Card[] = [];
  for (const card of state.cards) {
    const notice = away.includes(card.id) ? undefined : incoming.get(card.id);
    if (notice) {
      cards.push(renewed(card, notice, isSameRun));
      continue;
    }
    const kept = incoming.has(card.id) ? card : takenBack(card, ends.get(card.notice.id));
    if (kept) cards.push(kept);
  }
  const known = new Set([...cards.map((card) => card.id), ...away]);
  for (const [id, notice] of incoming) {
    if (known.has(id)) continue;
    cards.push({ id, notice, entry: blankEntry(notice), why: null });
  }
  return { ...state, list, asks, away, cards };
}

/** The daemon's list must not bring these back; one that it has no more may come again. */
function awayWith({ away, asks, list }: DeskState, ids: readonly string[]): readonly string[] {
  const listed = new Set(list.notices.map((notice) => cardOf(asks, notice)));
  return [...new Set([...away, ...ids.filter((id) => listed.has(id))])];
}

/** Nothing goes out of sight of the person: what still counts down waits for them again. */
function uncounted(state: DeskState): DeskState {
  if (!state.cards.some((card) => card.entry.phase.kind === 'counting')) return state;
  const cards = state.cards.map((card) =>
    card.entry.phase.kind === 'counting' ? { ...card, entry: undone(card) } : card,
  );
  return { ...state, cards };
}

function heard(state: DeskState, message: ShellMessage): DeskState {
  switch (message.kind) {
    case 'state': {
      const { look, connected, isOperated, isShown, notices } = message;
      const arrivals = state.arrivals + (isShown ? 1 : 0);
      const now = { ...state, look, isConnected: connected, isOperated, isShown, arrivals };
      return takeList(connected && isShown ? now : uncounted(now), notices);
    }
    case 'look':
      return { ...state, look: message.look };
    case 'notices':
      return takeList(state, message.notices);
    case 'screen':
      return message.isShown
        ? { ...state, isShown: true, arrivals: state.arrivals + 1 }
        : uncounted({ ...state, isShown: false, isInside: false });
    case 'pointer':
      return { ...state, isInside: message.isInside };
    case 'keyboard':
      return { ...state, hasKeyboard: message.hasIt };
    case 'connection':
      return message.connected
        ? { ...state, isConnected: true }
        : uncounted({ ...state, isConnected: false });
    case 'operated':
      return { ...state, isOperated: message.isOperated };
    default:
      return state;
  }
}

/** Back from an answer on its way: a single choice is no longer picked, checks stay. */
function undone(card: Card): Entry {
  const { entry, notice } = card;
  const isSingle = questionsOf(notice)[entry.page]?.isMulti === false;
  const open = { ...entry, phase: OPEN };
  return isSingle && entry.phase.kind === 'counting'
    ? withPage(open, (page) => ({ ...page, picked: [] }))
    : open;
}

/** The next question, or, with all of them answered, the answers on their way. */
function submitted(card: Card, entry: Entry): Entry {
  if (!isGiven(pageOf(entry))) return entry;
  const questions = questionsOf(card.notice);
  const missing = entry.pages.findIndex((page) => !isGiven(page));
  if (missing >= 0) return { ...entry, phase: OPEN, page: missing };
  if (entry.page < entry.pages.length - 1 && entry.phase.kind === 'open') {
    return { ...entry, page: entry.page + 1 };
  }
  const reply: Reply = { kind: 'answers', answers: answersOf(entry, questions) };
  const { phase } = entry;
  const round = phase.kind === 'counting' ? phase.round + 1 : 0;
  return { ...entry, phase: { kind: 'counting', reply, round } };
}

function picked(card: Card, label: string): Entry {
  const { entry } = card;
  const question = questionsOf(card.notice)[entry.page];
  if (!question) return entry;
  if (question.isMulti) {
    return {
      ...withPage(entry, (page) => ({
        ...page,
        picked: page.picked.includes(label)
          ? page.picked.filter((each) => each !== label)
          : [...page.picked, label],
      })),
      phase: OPEN,
    };
  }
  return submitted(
    card,
    withPage(entry, (page) => ({ ...page, picked: [label] })),
  );
}

/** What an action makes of the one card it names; null once that card goes. */
function onCard(card: Card, action: DeskAction): Card | null {
  const { entry } = card;
  const { phase } = entry;
  const isIdle = ['open', 'failed', 'wordless', 'parting'].includes(phase.kind);
  const next = (changed: Entry): Card => ({ ...card, entry: changed });
  switch (action.type) {
    case 'typed':
      if (!isIdle) return card;
      return next(
        phased(
          withPage(entry, (page) => ({ ...page, typed: action.text })),
          OPEN,
        ),
      );
    case 'picked':
      return isIdle || phase.kind === 'counting' ? next(picked(card, action.label)) : card;
    case 'submitted': {
      if (!isIdle) return card;
      const isMulti = questionsOf(card.notice)[entry.page]?.isMulti;
      const own =
        action.isTyped && !isMulti ? withPage(entry, (page) => ({ ...page, picked: [] })) : entry;
      return next(submitted(card, phased(own, OPEN)));
    }
    case 'turned': {
      if (!isIdle) return card;
      const page = Math.min(Math.max(entry.page + action.by, 0), entry.pages.length - 1);
      return next({ ...entry, page, phase: OPEN });
    }
    case 'sending':
      return next(phased(entry, { kind: 'sending', reply: action.reply }));
    case 'settled': {
      const { outcome } = action;
      if (outcome !== 'starting') {
        return { ...next(phased(entry, { kind: 'sent', outcome })), why: null };
      }
      const { why, refusal } = card;
      const starting = { ...next(phased(entry, { kind: 'starting' })), why: null };
      // The list may have been the quicker one.
      return why === null ? starting : begun(starting, { why, refusal });
    }
    case 'refused': {
      if (phase.kind !== 'sending') return card;
      const { problem, key } = action;
      if (card.why !== null && !isSetback(problem)) {
        const hasArrived = problem === 'offline' && card.why === 'answered';
        return hasArrived ? arrived(card, card.refusal) : next(phased(entry, OPEN));
      }
      return next(phased(entry, { kind: 'failed', problem, reply: phase.reply, key }));
    }
    case 'beaten':
      return { ...next(phased(entry, OPEN)), why: card.why ?? 'answered' };
    case 'warned':
      return next(phased(entry, { kind: action.of }));
    case 'returned':
      // Of an answer that came to nothing there is only to read: no notice is left to go back to.
      return phase.kind === 'failed' && isOver(card) ? null : next(undone(card));
    default:
      return card;
  }
}

function changed(state: DeskState, action: DeskAction): DeskState {
  switch (action.type) {
    case 'heard':
      return heard(state, action.message);
    case 'opened':
      return { ...state, openId: action.id, isChosen: true };
    case 'listed':
      return { ...state, isListing: action.isListing };
    case 'moved':
      return { ...state, arrivals: state.arrivals + 1 };
    case 'putAway': {
      const { ids, isTold } = action;
      const cards = isTold
        ? state.cards.map((card) =>
            ids.includes(card.id) ? { ...card, entry: phased(card.entry, { kind: 'told' }) } : card,
          )
        : state.cards.filter((card) => !ids.includes(card.id));
      return { ...state, away: awayWith(state, ids), cards };
    }
    case 'restored': {
      const away = state.away.filter((id) => !action.ids.includes(id));
      const cards = state.cards.map((card) =>
        action.ids.includes(card.id) ? { ...card, entry: phased(card.entry, OPEN) } : card,
      );
      return takeList({ ...state, away, cards }, state.list);
    }
    case 'dropped':
      return { ...state, cards: state.cards.filter((card) => card.id !== action.id) };
    default: {
      const cards = state.cards.flatMap((card) =>
        card.id === action.id ? (onCard(card, action) ?? []) : card,
      );
      // One that only starts by now stays with the list, which says how that goes.
      const isDone =
        action.type === 'beaten' || (action.type === 'settled' && action.outcome !== 'starting');
      return { ...state, cards, away: isDone ? awayWith(state, [action.id]) : state.away };
    }
  }
}

export function reduceDesk(state: DeskState, action: DeskAction): DeskState {
  return arranged(changed(state, action));
}
