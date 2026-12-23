// `mcp__cm__set_session_model`: what Claude asked of its sub-sessions and what came of it, read
// from the call alone. Its answer is the same English text live and in a conversation opened
// again: a line for each sub-session, a blank line, then words for Claude. The daemon, the plugin
// and this page read those lines alike (`crates/cm-daemon/tests/fixtures/sub_session_switch.json`).
import type { SubSessionSwitchOutcome, SubSessionSwitchReason } from '@/gen/proto';
import type { ToolChild } from '../chatModel';

export const SWITCH_TOOL = 'mcp__cm__set_session_model';

export function isSwitchCall(tool: string): boolean {
  return tool === SWITCH_TOOL;
}

export interface SwitchAsk {
  /** How many sub-sessions it named; 0 when it meant every open one. */
  count: number;
  /** An alias or a full id; '' when only the effort was to change. */
  model: string;
  effort: string;
}

/** What became of the model, or of the effort. */
export interface SwitchedPart {
  name: string;
  came: 'switched' | 'already' | 'waiting' | 'failed';
  /** Missing for an effort left alone because the model was. */
  reason?: Exclude<SubSessionSwitchReason, 'unknown'>;
  /** Claude Code's own words for it. */
  said?: string;
}

export interface SwitchedSession {
  /** The id Claude knows it by. */
  id: string;
  title: string;
  /** What it was at, in the tool's English; only of one that waits. */
  status?: string;
  model?: SwitchedPart;
  effort?: SwitchedPart;
  isClosed?: true;
}

export interface SwitchRefusal {
  kind: 'notAsked' | 'notMain' | 'noneOpen' | 'noReach' | 'nothing' | 'noModel' | 'noEffort';
  /** What it was asked for and does not know; '' for the others. */
  name: string;
}

const text = (value: unknown): string => (typeof value === 'string' ? value.trim() : '');

export function switchAsk(input: unknown): SwitchAsk {
  const given = typeof input === 'object' && input !== null ? input : {};
  const { sessions, model, effort } = given as Record<string, unknown>;
  const count = Array.isArray(sessions) ? new Set(sessions).size : 0;
  return { count, model: text(model), effort: text(effort).toLowerCase() };
}

type How = Omit<SwitchedPart, 'name'>;

const HOWS: ReadonlyMap<string, How> = new Map<string, How>([
  ['switched', { came: 'switched' }],
  ['already so', { came: 'already' }],
  ['waits', { came: 'waiting' }],
  ['not switched, as the model was not', { came: 'failed' }],
  [
    'not switched, fast mode is on there and this model has none',
    { came: 'failed', reason: 'noFast' },
  ],
  ['not switched, its model menu does not have it', { came: 'failed', reason: 'modelNotOffered' }],
  ['not switched, this model does not take it', { came: 'failed', reason: 'effortNotOffered' }],
  ['not switched, Claude Code turned it down', { came: 'failed', reason: 'refused' }],
  ['not known, Claude Code did not answer in time', { came: 'failed', reason: 'unanswered' }],
  [
    'not switched, something else was chosen there meanwhile',
    { came: 'failed', reason: 'overridden' },
  ],
]);
const SAID = /^not switched, Claude Code said "(.*)"$/;

const HOW = `(${[...HOWS.keys(), 'not switched, Claude Code said ".*?"'].join('|')})`;
/** `[; <status>][; model <name>: <how>][; effort <word>: <how>]` */
const OUTCOME = new RegExp(
  `^(?:; ([a-z][a-z, ]*))?(?:; model (.+?): ${HOW})?(?:; effort (\\S+): ${HOW})?$`,
);
const HEAD = /^- (\S+): "/;
const TITLE_END = '" — ';

function partOf(name: string, how: string): SwitchedPart {
  const said = SAID.exec(how)?.[1];
  if (said !== undefined) return { name, came: 'failed', reason: 'refused', said };
  return { name, ...(HOWS.get(how) ?? { came: 'failed' }) };
}

function readOutcome(words: string): Omit<SwitchedSession, 'id' | 'title'> | null {
  if (words === 'not open') return { isClosed: true };
  const [, status, model, modelHow, effort, effortHow] = OUTCOME.exec(`; ${words}`) ?? [];
  if (!model && !effort) return null;
  return {
    ...(status ? { status } : {}),
    ...(model && modelHow ? { model: partOf(model, modelHow) } : {}),
    ...(effort && effortHow ? { effort: partOf(effort, effortHow) } : {}),
  };
}

/** One line of the answer. A title's own quotes and dashes end it only where the rest reads whole. */
export function readSwitchLine(line: string): SwitchedSession | null {
  const [head, id] = HEAD.exec(line) ?? [];
  if (!head || !id) return null;
  const rest = line.slice(head.length);
  for (let at = rest.indexOf(TITLE_END); at >= 0; at = rest.indexOf(TITLE_END, at + 1)) {
    const outcome = readOutcome(rest.slice(at + TITLE_END.length));
    if (outcome) return { id, title: rest.slice(0, at), ...outcome };
  }
  return null;
}

/**
 * What came of each sub-session, in the answer's order. Null without an answer, and for one with
 * a line that does not read so: half a list would say less than was done, or more.
 */
export function switchedSessions({ state, output }: ToolChild): readonly SwitchedSession[] | null {
  if (state === 'running' || state === 'error') return null;
  const [listed = ''] = output.trim().split(/\n\s*\n/, 1);
  const rows: SwitchedSession[] = [];
  for (const line of listed.split('\n')) {
    const row = readSwitchLine(line.trimEnd());
    if (!row) return null;
    rows.push(row);
  }
  return rows;
}

const REFUSED = /Not switched: ([\s\S]*)/;

/** Whether the answer says of the whole call that nothing was switched. */
export function isSwitchRefused({ state, output }: ToolChild): boolean {
  return state === 'error' && REFUSED.test(output);
}

const REFUSALS: readonly [SwitchRefusal['kind'], RegExp][] = [
  ['notAsked', /^the person did not ask for it/],
  ['notMain', /^only the main conversation can switch/],
  ['noneOpen', /^this conversation has no open sub-sessions/],
  ['noReach', /^the chat view could not reach the sub-sessions/],
  ['nothing', /^name a model, an effort or both/],
  ['noModel', /^the model menu here has no "(.+?)"/],
  ['noEffort', /^"(.+?)" is no effort/],
];

/** Why nothing was switched; null for a reason this page has no words of its own for. */
export function switchRefusal(output: string): SwitchRefusal | null {
  const why = REFUSED.exec(output)?.[1] ?? '';
  for (const [kind, words] of REFUSALS) {
    const found = words.exec(why);
    if (found) return { kind, name: found[1] ?? '' };
  }
  return null;
}

const NOT_HEARD = /The Claude Manager chat view could not be reached/;

/** Nothing says what came of it: no answer came, or the app was lost before it gave one. */
export function isSwitchUnanswered(item: ToolChild): boolean {
  const { state, output } = item;
  if (state === 'running' || switchedSessions(item)) return false;
  return state === 'stopped' || !output.trim() || NOT_HEARD.test(output);
}

const CUT_SHORT = /The turn was stopped before every sub-session had answered/;

/** The turn was stopped while some had yet to answer: those that were asked switch all the same. */
export function isSwitchCutShort({ tool, state, output }: ToolChild): boolean {
  return isSwitchCall(tool) && state !== 'running' && CUT_SHORT.test(output);
}

export type Came = Exclude<SubSessionSwitchOutcome, 'unknown'>;

/** What came of one sub-session, counted as the daemon counts it (`outcome_of`). */
export function cameOf({ isClosed, model, effort }: SwitchedSession): Came {
  if (isClosed) return 'closed';
  const parts = [model?.came, effort?.came];
  if (parts.includes('waiting')) return 'waiting';
  if ((model ?? effort)?.came === 'failed') return 'failed';
  if (effort?.came === 'failed') return 'modelOnly';
  return parts.includes('switched') ? 'switched' : 'already';
}

const isLeft = (came: Came) => came === 'failed' || came === 'closed';

/** An answered call that switched nothing. */
export function hasSwitchedNone(item: ToolChild): boolean {
  return isSwitchCall(item.tool) && switchedSessions(item)?.map(cameOf).every(isLeft) === true;
}

/** An answered call that left something as it was, or whose answer does not say. */
export function hasSwitchedInPart(item: ToolChild): boolean {
  if (!isSwitchCall(item.tool)) return false;
  const came = switchedSessions(item)?.map(cameOf);
  return came?.some((each) => isLeft(each) || each === 'modelOnly') ?? true;
}
