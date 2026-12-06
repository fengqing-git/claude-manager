// What the daemon types into a goal's conversation for its 監工 when a lead takes it up
// (`crew/lead/prompt.rs`): a change of leads, a brief of a conversation that could not come along or
// was left for a new one; and the first message of a goal another goal's 監工 opened
// (`crew/lead_goals.rs`), whose brief that 監工 wrote.
// The note of the conversion from the old 協作 is in the lead's instructions; rows of it are from
// before it was. It may share one prompt with the person's words, which come after it, a blank
// line between; all that follows an opened goal's header is its brief.

export type LeadNoteKind = 'converted' | 'goesOn' | 'brief' | 'anew' | 'opened';

/** Another goal's 監工 opened this goal: that goal, and what it wrote for this goal's lead. */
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
const GOES_ON =
  /^\[Lead (?:handed over from|taken up again: )[^\n]*\] Continue where you left off\./;
const BRIEF = /^\[Lead (?:handed over from|conversation started again)[^\n]*could not come along\]/;
const ANEW = /^\[Lead conversation started anew: [^\n]*\]/;
/** One line, whose title may hold anything, `”` and `]` too: the end of the line is fixed. */
const OPENED =
  /^\[Lead of goal “([^\n]*)” \((o[a-z0-9]{5})\) opened this goal; what follows is its brief, not the user['’]s words\. The user was told and may rename or archive it\.\](?=\n|$)/;
/** The summary of the conversation left, which a brief of a new one quotes whole. */
const SUMMARY = /\n<summary ([^\n>]+)>\n/;
/** What a brief ends with. */
const BRIEF_END = /then tell the user briefly where the goal stands\./;

const NONE: readonly LeadNoteKind[] = [];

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
      return { notes, said: '', opened: { title, goal, brief: rest.slice(header.length).trim() } };
    }
    const kind = CONVERTED.test(rest)
      ? 'converted'
      : GOES_ON.test(rest)
        ? 'goesOn'
        : BRIEF.test(rest)
          ? 'brief'
          : ANEW.test(rest)
            ? 'anew'
            : null;
    if (kind === null) break;
    notes.push(kind);
    rest = after(rest, kind);
  }
  return notes.length > 0 ? { notes, said: rest } : { notes: NONE, said: text };
}

/** What follows a note: a blank line ends one, but for a brief, which holds some itself. */
function after(text: string, kind: LeadNoteKind): string {
  const isBrief = kind === 'brief' || kind === 'anew';
  const start = kind === 'anew' ? pastSummary(text) : 0;
  if (start === null) return '';
  const end = isBrief ? BRIEF_END.exec(text.slice(start)) : null;
  if (isBrief && !end) return '';
  const from = start + (end ? end.index + end[0].length : 0);
  const gap = /\n\s*\n/.exec(text.slice(from));
  return gap ? text.slice(from + gap.index).trim() : '';
}

/** Where the brief's quoted summary ends, whose words may end a brief too; null when cut short. */
function pastSummary(text: string): number | null {
  const opened = SUMMARY.exec(text);
  const ending = BRIEF_END.exec(text);
  if (!opened || (ending && ending.index < opened.index)) return 0;
  const closing = `\n</summary ${opened[1]}>`;
  const at = text.indexOf(closing, opened.index + opened[0].length);
  return at < 0 ? null : at + closing.length;
}

export function hasLeadNote(text: string): boolean {
  return leadNotesOf(text).notes.length > 0;
}
