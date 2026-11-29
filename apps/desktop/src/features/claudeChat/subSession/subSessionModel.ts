// Sub-sessions as the app checks and words them. What Claude asks for comes from the model through
// the guest, so it is checked again here and bounded; what the app writes into a conversation on
// another's behalf is an ordinary message: it never opens with what the CLI's box would act on (a
// slash command, `!`, `#`), and its `@` mentions are quieted so they attach no file.
import { isRecord } from '../wireValues';

export const MAX_TITLE_CHARS = 80;
export const MAX_TASK_CHARS = 20_000;
/** Sub-sessions one conversation may have open at once, on automatic. */
export const MAX_CHILDREN = 8;
/** How deep sub-sessions of sub-sessions may go, the top conversation counted. */
export const MAX_DEPTH = 6;
/** Sub-sessions one account may have open at once, however they nest, on automatic. */
export const MAX_ACCOUNT_SUB_SESSIONS = 12;
/** Starts Claude may ask for in one account within `START_WINDOW_MS`, carded or not. */
export const MAX_STARTS = 8;
export const START_WINDOW_MS = 10 * 60_000;

/** How far an account's sub-sessions may go; open counts take ended tabs in too. */
export interface SubSessionCaps {
  /** Open in one conversation. */
  children: number;
  /** Open in the account, however they nest. */
  account: number;
  /** Asked for in the account within `START_WINDOW_MS`. */
  starts: number;
}

/**
 * The caps for an account's 「同時進行的任務」 setting: automatic keeps the defaults; a number
 * caps what is open at it, and lets starts come at least that fast.
 */
export function subSessionCaps(limit: number | null): SubSessionCaps {
  if (limit === null) {
    return { children: MAX_CHILDREN, account: MAX_ACCOUNT_SUB_SESSIONS, starts: MAX_STARTS };
  }
  return { children: limit, account: limit, starts: Math.max(MAX_STARTS, limit) };
}
const MAX_FOLDER_CHARS = 4096;
const MAX_ID_CHARS = 64;
/** A reply shorter than this goes whole; a longer one as its start and its end. */
const EXCERPT_CHARS = 1000;
const EXCERPT_HEAD = 300;
const EXCERPT_TAIL = 600;

export interface StartRequest {
  title: string;
  /** The task, as Claude wrote it. */
  prompt: string;
  /** What the new conversation needs to know besides, since it sees nothing of this one. */
  context: string;
  worktree: boolean;
  /** Absolute Linux path; null for the parent's own folder. */
  folder: string | null;
  /**
   * Claude says the person asked for it. Only its word: the app lets it start without a card
   * only where the person's own message allows it (startConsent.ts).
   */
  isAsked: boolean;
}

/** Why a start was refused before or instead of asking the person. */
export type Refusal =
  | 'invalid'
  | 'folder'
  | 'limit'
  | 'account'
  | 'busy'
  | 'rate'
  | 'depth'
  | 'repo'
  | 'closed';

export interface MessageRequest {
  session: string;
  message: string;
}

// biome-ignore lint/suspicious/noControlCharactersInRegex: control characters are what goes.
const CONTROL = /[\u0000-\u001f\u007f-\u009f\u2028\u2029]+/g;
// biome-ignore lint/suspicious/noControlCharactersInRegex: a path with one is refused.
const PATH_CONTROL = /[\u0000-\u001f\u007f]/;

/** One line: control characters become spaces, and what the box acts on goes from its start. */
export function titleLine(value: unknown): string | null {
  if (typeof value !== 'string') return null;
  const flat = value.replace(CONTROL, ' ').replace(/\s+/g, ' ').trim();
  const plain = flat
    .replace(/^[\s/!#@]+/, '')
    .slice(0, MAX_TITLE_CHARS)
    .trim();
  return plain === '' ? null : plain;
}

function taskText(value: unknown): string | null {
  return typeof value === 'string' && value.trim() !== '' && value.length <= MAX_TASK_CHARS
    ? value
    : null;
}

function isLinuxFolder(value: string): boolean {
  return (
    value.startsWith('/') &&
    value.length <= MAX_FOLDER_CHARS &&
    !PATH_CONTROL.test(value) &&
    !value.split('/').includes('..')
  );
}

/** What the plugin put to the view, checked again; null for anything out of bounds. */
export function parseStartRequest(input: unknown): StartRequest | null {
  if (!isRecord(input)) return null;
  const title = titleLine(input.title);
  const prompt = taskText(input.prompt);
  const context = input.context ?? '';
  const folder = input.folder ?? null;
  if (!title || !prompt) return null;
  if (typeof context !== 'string' || context.length > MAX_TASK_CHARS) return null;
  if (folder !== null && (typeof folder !== 'string' || !isLinuxFolder(folder))) return null;
  return {
    title,
    prompt,
    context,
    worktree: input.worktree === true,
    folder,
    isAsked: input.isAsked === true,
  };
}

export function parseMessageRequest(input: unknown): MessageRequest | null {
  if (!isRecord(input)) return null;
  const { session } = input;
  const message = taskText(input.message);
  if (typeof session !== 'string' || session.length > MAX_ID_CHARS) return null;
  return /^[\w-]+$/.test(session) && message ? { session, message } : null;
}

/** `@` would attach a file where the box takes the text: a full-width one reads the same. */
export function inert(text: string): string {
  return text.replace(/@/g, '＠');
}

/** A reply as the parent hears of it: whole when short, else its start and its end. */
export function excerptOf(reply: string): string {
  const text = reply.trim();
  if (text.length <= EXCERPT_CHARS) return text;
  return `${text.slice(0, EXCERPT_HEAD).trimEnd()}\n…\n${text.slice(-EXCERPT_TAIL).trimStart()}`;
}

function quoted(text: string): string {
  return text
    .split('\n')
    .map((line) => (line.trim() === '' ? '>' : `> ${line}`))
    .join('\n');
}

/**
 * How a sub-session's turn ended; `unstarted`: it closed before its task could go in; `plain` and
 * `plainUnstarted`: it fell back to a plain terminal, after or before its task went in.
 */
export type TurnOutcome =
  | 'answer'
  | 'aborted'
  | 'error'
  | 'other'
  | 'unstarted'
  | 'plain'
  | 'plainUnstarted';

export interface Report {
  /** The sub-session's tab: what `send_to_session` names it by. */
  id: string;
  title: string;
  outcome: TurnOutcome;
  reply: string;
}

const OUTCOME_WORDS: Readonly<Record<TurnOutcome, string>> = {
  answer: 'finished a turn',
  aborted: 'was stopped before it finished',
  error: 'stopped with an error',
  other: 'ended a turn',
  unstarted: 'closed before its task could go in; it did not work on it',
  plain:
    'fell back to a plain terminal: its turns are no longer reported here and it takes no more ' +
    'messages from you; anything waiting for it was dropped. The person can carry on in it',
  plainUnstarted:
    'fell back to a plain terminal before its task could go in; it did not work on it. The ' +
    'person can open it and give it the task',
};

export const REPORT_HEAD = '[Sub-session update]';

/** One message for every report waiting: each sub-session's last word, quoted. */
export function reportMessage(reports: readonly Report[]): string {
  const parts = reports.map((report) => {
    const head = `"${inert(report.title)}" (id ${report.id}) ${OUTCOME_WORDS[report.outcome]}.`;
    const reply = excerptOf(report.reply);
    return reply ? `${head} Its last reply:\n${quoted(inert(reply))}` : head;
  });
  return [REPORT_HEAD, ...parts].join('\n\n');
}

/** A parent's message to one of its sub-sessions, said to be from it. */
export function parentMessage(parent: string, message: string): string {
  return `[Message from the conversation that started this one, "${inert(parent)}"]\n\n${inert(message.trim())}`;
}

/** How a sub-session is doing, in the words `list_sessions` gives the model. */
export type SessionStatus =
  | 'starting'
  | 'working'
  | 'waiting for the person'
  | 'finished, not seen yet'
  | 'idle'
  | 'plain terminal'
  | 'ended'
  | 'failed';
