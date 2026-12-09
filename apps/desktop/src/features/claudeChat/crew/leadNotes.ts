// What the daemon types into a goal's conversation for its 駕駛員 when a lead takes it up
// (`crew/lead/prompt.rs`): a change of leads, a brief of a conversation that could not come along or
// was left for a new one, and the ask for a handover note before a planned switch; and the
// first message of a goal another goal's 駕駛員 opened (`opened` there), whose brief that 駕駛員
// wrote, quoted whole under its header.
// The note of the conversion from the old 協作 is in the lead's instructions; rows of it are from
// before it was. It may share one prompt with the person's words, which come after it, a blank
// line between.

export type LeadNoteKind = 'converted' | 'goesOn' | 'brief' | 'anew' | 'handoverAsk' | 'opened';

/** Another goal's 駕駛員 opened this goal: that goal, and what it wrote for this goal's lead. */
export interface OpenedBy {
  /** That goal's title when it did. */
  title: string;
  goal: string;
  /** Neither the daemon's words nor the person's. */
  brief: string;
}

export interface LeadNotes {
  notes: readonly LeadNoteKind[];
  /** The person's own words. */
  said: string;
  /** With an `opened` note. */
  opened?: OpenedBy;
}

const CONVERTED = /^\[Claude Manager\] 協作 was rewritten with this update\./;
// Pilot as the daemon writes them now, Lead as it did while the role was called lead.
const GOES_ON =
  /^\[(?:Pilot|Lead) (?:handed over from|taken up again: )[^\n]*\] Continue where you left off\./;
const BRIEF =
  /^\[(?:Pilot|Lead) (?:handed over from|conversation started again)[^\n]*could not come along\]/;
const ANEW = /^\[(?:Pilot|Lead) conversation started anew: [^\n]*\]/;
/** One line, whose title may hold anything, `”` and `]` too: the end of the line is fixed. */
const OPENED =
  /^\[(?:Pilot|Lead) of goal “([^\n]*)” \((o[a-z0-9]{5})\) opened this goal; its brief to you is below, that (?:pilot|lead)['’]s words and not the user['’]s\. The user was told and may rename or archive it\.\](?=\n|$)/;
/** What opens the brief under that header. */
const OPENED_BRIEF = /^\n<brief ([^\n>]+)>\n/;
/** Asked of the lead before the goal goes to another lead card or a new conversation. */
const HANDOVER_ASK = /^\[Claude Manager\] [^\n]*?\breply\s+with\s+a\s+short\s+handover\s+note\b/;
/**
 * What a brief quotes whole, in the order it may: the summary of the conversation left, then what
 * the lead before left and where the goal stands.
 */
const QUOTED = ['summary', 'handover'] as const;
/** What a brief ends with. */
const BRIEF_END = /then tell the user briefly where the goal stands\./;
/** The line a brief names its goal on, right after the one it opens with. */
const GOAL_LINE = /^[^\n]*\n\nGoal: [^\n]*\n/;

const NONE: readonly LeadNoteKind[] = [];

function kindOf(text: string): LeadNoteKind | null {
  if (CONVERTED.test(text)) return 'converted';
  if (GOES_ON.test(text)) return 'goesOn';
  if (BRIEF.test(text)) return 'brief';
  if (ANEW.test(text)) return 'anew';
  return HANDOVER_ASK.test(text) ? 'handoverAsk' : null;
}

/** The daemon's own words at the start of a message, and what is left of it. */
export function leadNotesOf(text: string): LeadNotes {
  if (!text.trimStart().startsWith('[')) return { notes: NONE, said: text };
  const notes: LeadNoteKind[] = [];
  let rest = text.trim();
  for (;;) {
    const opened = OPENED.exec(rest);
    if (opened) {
      const [header, title = '', goal = ''] = opened;
      notes.push('opened');
      const { brief, said } = quotedBrief(rest.slice(header.length));
      return { notes, said, opened: { title, goal, brief } };
    }
    const kind = kindOf(rest);
    if (kind === null) break;
    notes.push(kind);
    rest = after(rest, kind);
  }
  return notes.length > 0 ? { notes, said: rest } : { notes: NONE, said: text };
}

/**
 * The brief under an opened goal's header, and the person's words after it. Nothing in it closes
 * it early: its closing line carries a boundary the daemon keeps out of it. Cut short, or not
 * quoted, all of it is the brief.
 */
function quotedBrief(text: string): { brief: string; said: string } {
  const opening = OPENED_BRIEF.exec(text);
  if (!opening) return { brief: text.trim(), said: '' };
  const closing = `\n</brief ${opening[1]}>`;
  const closed = text.indexOf(closing, opening[0].length - 1);
  if (closed < 0) return { brief: text.slice(opening[0].length).trim(), said: '' };
  return {
    brief: text.slice(opening[0].length, closed).trim(),
    said: text.slice(closed + closing.length).trim(),
  };
}

/** What follows a note: a blank line ends one, but for a brief, which holds some itself. */
function after(text: string, kind: LeadNoteKind): string {
  const isBrief = kind === 'brief' || kind === 'anew';
  const start = isBrief ? pastQuoted(text) : 0;
  if (start === null) return '';
  const end = isBrief ? BRIEF_END.exec(text.slice(start)) : null;
  if (isBrief && !end) return '';
  const from = start + (end ? end.index + end[0].length : 0);
  const gap = /\n\s*\n/.exec(text.slice(from));
  return gap ? text.slice(from + gap.index).trim() : '';
}

/**
 * Where a brief's own end is looked for: past its goal's line, whose title, like who handed
 * over, may hold the words it ends with, and past the blocks it quotes, which may too; null when
 * one is cut short. A block counts only before the brief's own end, and nothing in it closes it
 * early: its closing line carries a boundary the daemon keeps out of what it quotes.
 */
function pastQuoted(text: string): number | null {
  let start = GOAL_LINE.exec(text)?.[0].length ?? 0;
  let names: readonly string[] = QUOTED;
  while (names.length > 0) {
    const rest = text.slice(start);
    const ending = BRIEF_END.exec(rest);
    const first = firstOpened(rest, names);
    if (!first || (ending && ending.index < first.opened.index)) return start;
    const closing = `\n</${first.name} ${first.opened[1]}>`;
    const closed = rest.indexOf(closing, first.opened.index + first.opened[0].length);
    if (closed < 0) return null;
    start += closed + closing.length;
    names = names.slice(names.indexOf(first.name) + 1);
  }
  return start;
}

/** Which of `names` opens first in `text`: a block quoted inside another is part of that one. */
function firstOpened(text: string, names: readonly string[]) {
  let first: { name: string; opened: RegExpExecArray } | null = null;
  for (const name of names) {
    const opened = new RegExp(`\\n<${name} ([^\\n>]+)>\\n`).exec(text);
    if (opened && (!first || opened.index < first.opened.index)) first = { name, opened };
  }
  return first;
}

export function hasLeadNote(text: string): boolean {
  return leadNotesOf(text).notes.length > 0;
}
