import type { QuestionAnswer } from '@/gen/proto';
import type { DeskNotice, DeskNoticeQuestion } from '@/ipc/types';

// What the person does on one card: what they pick and type, and how far their answer got. It is
// kept beside the notice, not in the card's elements, so nothing typed goes with a card that
// folds, moves or is drawn anew.

/** What the person decided, before it takes the form its method wants. */
export type Reply =
  | { kind: 'allow'; note: string }
  | { kind: 'deny'; note: string }
  | { kind: 'answers'; answers: QuestionAnswer[] }
  | { kind: 'say'; text: string }
  | { kind: 'startPlan' }
  | { kind: 'keepPlanning'; note: string }
  | { kind: 'startSession' }
  | { kind: 'skipSession' }
  | { kind: 'gotIt' }
  | { kind: 'merge' }
  | { kind: 'handIn' };

/** What came of a reply; each is a word on the card. */
export type Outcome =
  | 'answered'
  | 'allowed'
  | 'denied'
  | 'started'
  | 'skipped'
  | 'kept'
  | 'sent'
  | 'seen'
  | 'merging'
  | 'handedIn';

/** Why a reply did not go through; each is a line on the card. */
export type Problem =
  | 'offline'
  | 'expired'
  | 'operated'
  | 'appOnly'
  | 'busy'
  | 'queueFull'
  | 'tooLong'
  | 'handIn'
  | 'dirty'
  | 'branch_changed'
  | 'conflict'
  | 'git'
  | 'paused'
  | 'other';

/**
 * The daemon took the answer and could not do what it was for. The notice may well be gone by
 * then, since doing it is what ends it, but nobody else dealt with it: the person has to hear.
 */
export function isSetback(problem: Problem): boolean {
  return ['handIn', 'dirty', 'branch_changed', 'conflict', 'git'].includes(problem);
}

export type Phase =
  | { kind: 'open' }
  /** An answer goes out in a moment, unless it is taken back. */
  | { kind: 'counting'; reply: Reply; round: number }
  | { kind: 'sending'; reply: Reply }
  | { kind: 'sent'; outcome: Outcome }
  /** `key` stands while the reply may have arrived after all: the same one again does nothing. */
  | { kind: 'failed'; problem: Problem; reply: Reply; key: string | null }
  /** A yes that can't carry the words typed beside it: the person decides what goes. */
  | { kind: 'wordless' }
  /** Put away with words half written in it, which would go with it. */
  | { kind: 'parting' }
  /** Put off for the first time ever: the card says where it waits now. */
  | { kind: 'told' };

/** What is picked and typed for one question. A card that asks none has a single page. */
export interface Page {
  picked: readonly string[];
  typed: string;
}

export interface Entry {
  page: number;
  pages: readonly Page[];
  phase: Phase;
}

export const OPEN: Phase = { kind: 'open' };
const BLANK: Page = { picked: [], typed: '' };

export function questionsOf(notice: DeskNotice): readonly DeskNoticeQuestion[] {
  return notice.body.kind === 'question' ? notice.body.questions : [];
}

export function blankEntry(notice: DeskNotice): Entry {
  const pages = Math.max(1, questionsOf(notice).length);
  return { page: 0, pages: Array.from({ length: pages }, () => BLANK), phase: OPEN };
}

export function pageOf(entry: Entry): Page {
  return entry.pages[entry.page] ?? BLANK;
}

/** Whether a page has an answer. */
export function isGiven(page: Page): boolean {
  return page.picked.length > 0 || page.typed.trim() !== '';
}

/** Whether anything typed would be lost with the card. */
export function hasWords(entry: Entry): boolean {
  return entry.pages.some((page) => page.typed.trim() !== '');
}

/** What was typed, for the person to take along. */
export function wordsOf(entry: Entry): string {
  return entry.pages
    .map((page) => page.typed.trim())
    .filter((words) => words !== '')
    .join('\n\n');
}

/**
 * The answers in the order asked. Of one choice, the option picked goes without what was typed
 * beside it; of several, the words go along.
 */
export function answersOf(
  entry: Entry,
  questions: readonly DeskNoticeQuestion[],
): QuestionAnswer[] {
  return questions.map((question, index) => {
    const page = entry.pages[index] ?? BLANK;
    const other = page.typed.trim();
    const labels = [...page.picked];
    if (other === '' || (!question.isMulti && labels.length > 0)) return { labels };
    return { labels, other };
  });
}

/** Words typed beside a single choice that would not go out with it. */
export function leavesWords(entry: Entry, questions: readonly DeskNoticeQuestion[]): boolean {
  return questions.some((question, index) => {
    const page = entry.pages[index] ?? BLANK;
    return !question.isMulti && page.picked.length > 0 && page.typed.trim() !== '';
  });
}

export function withPage(entry: Entry, change: (page: Page) => Page): Entry {
  return {
    ...entry,
    pages: entry.pages.map((page, index) => (index === entry.page ? change(page) : page)),
  };
}
