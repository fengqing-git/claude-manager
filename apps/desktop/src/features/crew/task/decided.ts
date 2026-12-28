// How the daemon tells a member what came of a command it asked to run (`crew/asks/notice.rs`): a
// sentence that says who decided what, then words for the member, the command, how long a yes holds
// and what whoever decided added. It is known here by that whole line at the very start, so
// that it shows as what came of the ask and not as words someone wrote. Nobody else's words can
// begin with it: the daemon turns the bracket of those that try into `(`.
//
// In an account's conversation more may stand after it (`heads.ts`), and the command, which may be
// any text, has no end of its own. So a command ends only where the daemon's next words stand whole,
// or as the member asked it; where neither tells, nothing is cut and the row shows as it came.

import type { TeamSpeaker } from '@/ipc/types';

export interface Decided {
  /** Who decided what. */
  said: Verdict;
  /** Whole, as the member asked it; empty where the sentence came alone. */
  command: string;
  /** How long a yes holds; null for this once, as any does. */
  holds: 'task' | 'script' | 'onceOnly' | null;
  /** What whoever decided added. */
  note: string | null;
}

export type Verdict =
  | 'youApproved'
  | 'youDeclined'
  | 'pilotApproved'
  | 'pilotDeclined'
  | 'ruleApproved';

/** A decision cut from the row it begins. */
export interface CutDecided {
  decided: Decided;
  /**
   * What was added, from its first word on, where a blank line stands in it: another message may
   * begin there, so it belongs in the open and not under the decision.
   */
  openNote: string | null;
  /** The messages after it, from the first word of the next. */
  rest: string;
}

/** What tells a decision in a row apart from what stands after it. */
export interface RowFacts {
  /** The commands the member asked about before it. */
  asked: () => readonly string[];
  /** Where in `text` the blank line before the next known message stands, from `from` on; or -1. */
  nextMessage: (text: string, from: number) => number;
}

const YES = '[Claude Manager approval]';
const NO = '[Claude Manager refusal]';
const ASKED = 'the command you asked about.';

/** The rest of the first line, for the member. */
const RUN_ONCE =
  'Run it once, exactly as you asked it, from the same folder, then go on. This approves nothing else:';
const LEAVE_IT =
  'Do not run it, and do not get its effect another way: go on without it, or say in your report that it is needed:';

/** Each, and as whose words it comes. */
const SENTENCES: readonly { words: string; from: readonly TeamSpeaker[]; said: Verdict }[] = [
  { words: `${YES} The person approved ${ASKED}`, from: ['user'], said: 'youApproved' },
  { words: `${NO} The person refused ${ASKED}`, from: ['user'], said: 'youDeclined' },
  { words: `${YES} The pilot (駕駛員) approved ${ASKED}`, from: ['leader'], said: 'pilotApproved' },
  { words: `${NO} The pilot (駕駛員) refused ${ASKED}`, from: ['leader'], said: 'pilotDeclined' },
  // From before the role was renamed, as earlier transcripts hold it.
  { words: `${YES} The lead (監工) approved ${ASKED}`, from: ['leader'], said: 'pilotApproved' },
  { words: `${NO} The lead (監工) refused ${ASKED}`, from: ['leader'], said: 'pilotDeclined' },
  // Today it only answers the call that asked.
  {
    words: `${YES} A rule the person confirmed approved ${ASKED}`,
    from: ['user', 'leader'],
    said: 'ruleApproved',
  },
];

const HOLDS: readonly { words: string; holds: NonNullable<Decided['holds']> }[] = [
  {
    words:
      '\nWhen you need it again in this task, ask again with the same command, character for character: it is approved at once.',
    holds: 'task',
  },
  {
    words:
      '\nWhen it is needed again in this goal, ask again with the same command, character for character: while its script stays as it is now, it is approved at once.',
    holds: 'script',
  },
  {
    words:
      '\nThis approves it once only: the script it runs was not read (it could not be, or the command has more than one part), so the same command is asked about again.',
    holds: 'onceOnly',
  },
  // As versions up to 0.1.70 said it.
  {
    words:
      '\nThis approves it once only: the script it runs could not be read, so the same command is asked about again.',
    holds: 'onceOnly',
  },
];

const NOTE = '\nNote from them:\n';

/** What parts two messages that went in together. */
export const JOINT = '\n\n';

/** An `@` typed into a program would name a file there, so the daemon writes it wide. */
const plainAt = (text: string) => text.replaceAll('＠', '@');

/** The decision `text` begins with, and all that stands after its first line; null for none. */
function begunAs(text: string, from: TeamSpeaker): { said: Verdict; after: string } | null {
  const sentence = SENTENCES.find(({ words }) => text.startsWith(words));
  if (!sentence?.from.includes(from)) return null;
  const rest = text.slice(sentence.words.length).trimEnd();
  if (rest === '') return { said: sentence.said, after: '' };
  const line = ` ${sentence.words.startsWith(YES) ? RUN_ONCE : LEAVE_IT}\n`;
  return rest.startsWith(line) ? { said: sentence.said, after: rest.slice(line.length) } : null;
}

/** Who decided what, where `text` begins by telling it, whatever comes after; null for none. */
export function verdictOf(text: string, from: TeamSpeaker): Verdict | null {
  return begunAs(text, from)?.said ?? null;
}

/** Whether `text` begins as the daemon tells of a decision, even where the rest is not known. */
export function beginsAsDecided(text: string): boolean {
  return SENTENCES.some(({ words }) => text.startsWith(words));
}

/** What the daemon says after a command that ends at `end`; null where none can end there. */
function saidAt(text: string, end: number): { holds: Decided['holds']; until: number } | null {
  const held = HOLDS.find(({ words }) => text.startsWith(words, end));
  const until = end + (held?.words.length ?? 0);
  const isOver =
    until === text.length || text.startsWith(NOTE, until) || text.startsWith(JOINT, until);
  return isOver ? { holds: held?.holds ?? null, until } : null;
}

/** Where a command the member asked about is the one `text` begins with, for each that can be. */
function askedAt(text: string, asked: readonly string[]): { command: string; end: number }[] {
  // Typed into a program, a tab would be a key: it comes as a space.
  const typed = (words: string) => plainAt(words).replaceAll('\t', ' ');
  const plain = typed(text);
  const found = new Map<number, string>();
  for (const words of asked) {
    const command = words.trim().replaceAll('\r\n', '\n');
    const end = command.length;
    if (end > 0 && plain.startsWith(typed(command)) && saidAt(text, end)) found.set(end, command);
  }
  return [...found].map(([end, command]) => ({ command, end }));
}

/** Everywhere `words` stand in `text`. */
function placesOf(words: string, text: string): { at: number; until: number }[] {
  const places: { at: number; until: number }[] = [];
  for (let at = text.indexOf(words); at >= 0; at = text.indexOf(words, at + words.length)) {
    places.push({ at, until: at + words.length });
  }
  return places;
}

/**
 * Where the command `text` begins with ends, by the daemon's words after it alone; null where they
 * leave it open: words of its that stand there twice or in no order of its own, or a blank line,
 * which may be the command's as well as the one before the next message.
 */
function endOf(text: string, row: RowFacts | null): number | null {
  const next = row ? row.nextMessage(text, 0) : -1;
  const own = next < 0 ? text : text.slice(0, next);
  const [held, ...moreHeld] = HOLDS.flatMap(({ words }) => placesOf(words, own));
  const [note, ...moreNotes] = placesOf(NOTE, own);
  if (moreHeld.length > 0 || moreNotes.length > 0) return null;
  if (note) return !held || held.until === note.at ? (held ?? note).at : null;
  if (held && saidAt(text, held.at)) return held.at;
  return row && own.includes(JOINT) ? null : own.length;
}

/**
 * What came of the command a member asked about, where `text`, which came as `from`'s words
 * (駕駛員's without their frame), begins by telling it, and what is left of the row; null for
 * anything else, and where nothing tells for certain what the command is. Without `row`, `text` is
 * that message and nothing more.
 */
export function cutDecided(
  text: string,
  from: TeamSpeaker,
  row: RowFacts | null,
): CutDecided | null {
  const begun = begunAs(text, from);
  if (!begun) return null;
  const { said, after } = begun;
  const [asked, ...others] = row ? askedAt(after, row.asked()) : [];
  // What stands after the shorter of two may be the person's words as well as the longer's end.
  if (others.length > 0) return null;
  const end = asked?.end ?? endOf(after, row);
  const told = end === null ? null : saidAt(after, end);
  if (end === null || !told) return null;
  const decided: Decided = {
    said,
    command: asked?.command ?? plainAt(after.slice(0, end)),
    holds: told.holds,
    note: null,
  };
  const tail = after.slice(told.until);
  if (!tail.startsWith(NOTE)) return { decided, openNote: null, rest: tail.slice(JOINT.length) };
  const next = row ? row.nextMessage(tail, NOTE.length) : -1;
  const note = plainAt(tail.slice(NOTE.length, next < 0 ? undefined : next)).trim();
  const rest = next < 0 ? '' : tail.slice(next + JOINT.length);
  return row && note.includes(JOINT)
    ? { decided, openNote: note, rest }
    : { decided: { ...decided, note: note || null }, openNote: null, rest };
}

/** The same, where `text` is that message alone, as an agent's transcript keeps each. */
export function decidedWords(text: string, from: TeamSpeaker): Decided | null {
  return cutDecided(text, from, null)?.decided ?? null;
}
