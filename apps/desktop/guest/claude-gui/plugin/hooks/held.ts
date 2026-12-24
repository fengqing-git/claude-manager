// What the app put into the prompt box while a turn ran, such as news of a task for the lead,
// starts no turn of its own right after a stop: whoever stopped the turn, with a button or with
// Esc, does not want the next one a second later. Claude Code makes what it had queued the next
// prompt by itself; a turn that begins with nothing but the app's own words is ended before it
// asks the model. The words stay in the conversation, for the next prompt to go with.
//
// Not every turn that ends `aborted` was stopped. Claude Code itself cuts one short when a prompt
// comes in before the first words of its answer, and answers both in the next: that one goes on,
// whoever wrote it. Of a person's stop Claude Code keeps a row, which comes before the turn's end,
// and an abort of this plugin's is noted as it is made. With neither, nobody stopped the turn.
import type { SessionAppendInput } from 'claude-code';
import { runsAtLeast } from './expiry.ts';

/** Up to 2.1.341 Claude Code cuts no turn short by itself: whatever ends one there is a stop. */
const MAY_CUT_FROM = '2.1.342';
/** How the row of a stop begins, whether or not it cut a tool's call short. */
const STOP_ROW = '[Request interrupted by user';
/** The app's own messages remembered at once. */
const MAX_OWN = 16;
const MAX_PROMPTS = 32;
/** Turns remembered at once. Two may be open: one can begin before the last one's end is told. */
const MAX_TURNS = 4;

let own: string[] = [];
let prompts: string[] = [];
let isStopped = false;
/** The main turns whose end is not told yet, and those that were asked to end. */
let running: string[] = [];
let stopped: string[] = [];

function words(text: string): string {
  return text.split(/\s+/).filter(Boolean).join(' ');
}

/** The app entered `text` while a turn ran. */
export function noteOwnWords(text: string) {
  own = [...own.slice(1 - MAX_OWN), words(text)];
}

/** Claude Code folded `text` into the running turn: the app's words in it were read. */
export function noteFolded(text: string) {
  const row = words(text);
  own = own.filter((mine) => !row.includes(mine));
}

/** The row of a prompt that a turn begins with. */
export function notePrompt(text: string) {
  if (own.length > 0) prompts = [...prompts.slice(1 - MAX_PROMPTS), words(text)];
}

/** Whether the row is Claude Code's own of a person's stop. */
export function isStopRow(e: SessionAppendInput, text: string): boolean {
  return e.origin.kind === 'engine' && e.message.type === 'user' && text.startsWith(STOP_ROW);
}

/** A main turn starts. */
export function noteTurnStarts(turnId: string) {
  running = [...running, turnId].slice(-MAX_TURNS);
}

/** The person stopped what ran, or this plugin ends `turnId`. */
export function noteStop(turnId?: string) {
  stopped = [...stopped, ...(turnId === undefined ? running : [turnId])].slice(-MAX_TURNS);
}

/** A main turn ended. Whether Claude Code cut it short by itself: nobody stopped it. */
export function noteTurnEnd(turnId: string, reason: string): boolean {
  const isAborted = reason === 'aborted';
  isStopped = isAborted && (stopped.includes(turnId) || !runsAtLeast(MAY_CUT_FROM));
  running = running.filter((id) => id !== turnId);
  if (!isStopped) forget();
  return isAborted && !isStopped;
}

/** Whether the main turn that starts now is to be ended: nobody but the app asked for it. */
export function isOwnTurn(turnId: string): boolean {
  const isOwn = isStopped && prompts.length > 0 && prompts.every((prompt) => own.includes(prompt));
  forget();
  // The stop before it stands.
  if (isOwn) noteStop(turnId);
  return isOwn;
}

function forget() {
  own = [];
  prompts = [];
  isStopped = false;
}
