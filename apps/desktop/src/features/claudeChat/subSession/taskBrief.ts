// A sub-session's first message: the brief it starts from. The app types it into the new
// conversation as one ordinary message (so the CLI keeps its `/rewind` checkpoint), and the chat
// view draws it as a card in its place, read back from the text alone, so the conversation taken
// up from history shows the same card. Its title goes first: the conversation goes by it.
import { inert, type StartRequest } from './subSessionModel';

const RULE = '\n\n---\n\n';
const BACKGROUND_HEAD = 'Background from the conversation that started this one:\n\n';
const FOOTER_HEAD = '(Claude Manager: this is a sub-session started from the conversation "';
const FOOTER_REST =
  '". Each time you finish a turn, your last reply is passed back to that conversation, so end ' +
  'with a short summary of what you did and found.)';
const NOTES_HEAD =
  'Shared notes folder for this group of sessions (outside the repo; read siblings’ notes there, ' +
  'leave hand-over notes or large findings there instead of pasting them into messages): ';

export interface TaskBrief {
  title: string;
  /** The task, as Claude wrote it. */
  task: string;
  /** What the sub-session needs to know besides; empty when none was given. */
  context: string;
  /** What the conversation that started it went by. */
  parent: string;
  /** The group's shared notes folder in Linux; null when it could not be made. */
  notes: string | null;
}

/** The first message of a sub-session started from the conversation `parent` went by. */
export function taskMessage(
  request: Pick<StartRequest, 'title' | 'prompt' | 'context'>,
  parent: string,
  notes: string | null = null,
): string {
  const context = request.context.trim();
  return [
    `${inert(request.title)}\n\n${inert(request.prompt.trim())}`,
    context === '' ? '' : `${RULE}${BACKGROUND_HEAD}${inert(context)}`,
    `${RULE}${FOOTER_HEAD}${inert(parent)}${FOOTER_REST}`,
    notes === null ? '' : `\n\n${NOTES_HEAD}${notes}`,
  ].join('');
}

/** Whether a message reads as a sub-session's brief, before taking it apart. */
export function isTaskBrief(text: string): boolean {
  return text.includes(`${RULE}${FOOTER_HEAD}`);
}

/** A sub-session's brief taken back apart; null for any other message. */
export function parseTaskBrief(text: string): TaskBrief | null {
  const footerAt = text.lastIndexOf(`${RULE}${FOOTER_HEAD}`);
  if (footerAt < 0) return null;
  const footer = text.slice(footerAt + RULE.length + FOOTER_HEAD.length);
  const parentEnd = footer.indexOf(FOOTER_REST);
  if (parentEnd < 0) return null;
  const parent = footer.slice(0, parentEnd);
  const notesAt = footer.indexOf(`\n\n${NOTES_HEAD}`, parentEnd);
  const notes =
    notesAt < 0
      ? null
      : (footer
          .slice(notesAt + 2 + NOTES_HEAD.length)
          .split('\n')[0]
          ?.trim() ?? null);
  const head = text.slice(0, footerAt);
  const backgroundAt = head.indexOf(`${RULE}${BACKGROUND_HEAD}`);
  const said = backgroundAt < 0 ? head : head.slice(0, backgroundAt);
  const context =
    backgroundAt < 0 ? '' : head.slice(backgroundAt + RULE.length + BACKGROUND_HEAD.length);
  const titleEnd = said.indexOf('\n\n');
  return {
    title: (titleEnd < 0 ? said : said.slice(0, titleEnd)).trim(),
    task: titleEnd < 0 ? '' : said.slice(titleEnd + 2).trim(),
    context: context.trim(),
    parent,
    notes: notes || null,
  };
}
