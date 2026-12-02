// What the app put into the prompt box while a turn ran, such as news of a task for the lead,
// starts no turn of its own right after a stop: whoever stopped the turn, with a button or with
// Esc, does not want the next one a second later. Claude Code makes what it had queued the next
// prompt by itself; a turn that begins with nothing but the app's own words is ended before it
// asks the model. The words stay in the conversation, for the next prompt to go with.

/** The app's own messages remembered at once. */
const MAX_OWN = 16;
const MAX_PROMPTS = 32;

let own: string[] = [];
let prompts: string[] = [];
let isStopped = false;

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

/** A main turn ended. */
export function noteTurnEnd(reason: string) {
  isStopped = reason === 'aborted';
  if (!isStopped) forget();
}

/** Whether the main turn that starts now is to be ended: nobody but the app asked for it. */
export function isOwnTurn(): boolean {
  const isOwn = isStopped && prompts.length > 0 && prompts.every((prompt) => own.includes(prompt));
  forget();
  return isOwn;
}

function forget() {
  own = [];
  prompts = [];
  isStopped = false;
}
