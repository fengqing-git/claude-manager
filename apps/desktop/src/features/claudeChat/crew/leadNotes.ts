// What the daemon types into a goal's conversation for its 監工 when a lead takes it up
// (`crew/lead/prompt.rs`): a change of leads, a brief of a conversation that could not come along.
// The note of the conversion from the old 協作 is in the lead's instructions; rows of it are from
// before it was. It may share one prompt with the person's words, which come after it, a blank
// line between.

export type LeadNoteKind = 'converted' | 'goesOn' | 'brief';

export interface LeadNotes {
  notes: readonly LeadNoteKind[];
  /** The person's own words. */
  said: string;
}

const CONVERTED = /^\[Claude Manager\] 協作 was rewritten with this update\./;
const GOES_ON =
  /^\[Lead (?:handed over from|taken up again: )[^\n]*\] Continue where you left off\./;
const BRIEF = /^\[Lead (?:handed over from|conversation started again)[^\n]*could not come along\]/;
/** What a brief ends with. */
const BRIEF_END = /then tell the user briefly where the goal stands\./;

const NONE: readonly LeadNoteKind[] = [];

/** The daemon's own words at the start of a message, and what is left of it. */
export function leadNotesOf(text: string): LeadNotes {
  if (!text.trimStart().startsWith('[')) return { notes: NONE, said: text };
  const notes: LeadNoteKind[] = [];
  let rest = text.trim();
  for (;;) {
    const kind = CONVERTED.test(rest)
      ? 'converted'
      : GOES_ON.test(rest)
        ? 'goesOn'
        : BRIEF.test(rest)
          ? 'brief'
          : null;
    if (kind === null) break;
    notes.push(kind);
    rest = after(rest, kind);
  }
  return notes.length > 0 ? { notes, said: rest } : { notes: NONE, said: text };
}

/** What follows a note: a blank line ends one, but for a brief, which holds some itself. */
function after(text: string, kind: LeadNoteKind): string {
  const end = kind === 'brief' ? BRIEF_END.exec(text) : null;
  if (kind === 'brief' && !end) return '';
  const from = end ? end.index + end[0].length : 0;
  const gap = /\n\s*\n/.exec(text.slice(from));
  return gap ? text.slice(from + gap.index).trim() : '';
}

export function hasLeadNote(text: string): boolean {
  return leadNotesOf(text).notes.length > 0;
}
