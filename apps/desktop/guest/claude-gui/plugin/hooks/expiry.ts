// A card waits on the person only as long as its hook may. Claude Code 2.1.330 skipped a hook that
// ran past 1200 s, its calls to the bridge included, and went on to its own dialog in the terminal,
// which would leave the card up where no hook waits for its answer. On such a Claude Code a card is
// taken back before that, as `expired`: the bridge tells the view it moved to the terminal, and the
// hook hands the call to Claude Code's dialog. From `UNBOUNDED_FROM` on, nothing limits a
// permission request's hook, and a question's or a plan's hook waits through the plugin's own
// wait tool, whose time Claude Code does not count: their cards stay up until the person answers.
// A poll that fails is made again, and gets the answer it may have lost: the bridge keeps it for a
// while. A hook skipped all the same has its card taken back by its `.catch`. Nothing here ever
// answers for the person.
import type { EngineInterface } from 'claude-code';
import { call, freshStreak, retryAfter, type Streak } from './channel.ts';

/**
 * What is left of a hook's time when its card is taken back, at most: one poll may hold 20 s at
 * the bridge and a call 30 s in all, the call that takes the card back may wait on a busy Linux,
 * and Claude Code still has to get the call back.
 */
export const TAKE_BACK_MS = 60_000;
/**
 * The time 2.1.330 gave these hooks, calls to the bridge included: where it still applies, the
 * card goes back before it whatever `next.budget` says, as a budget may count the hook's own time
 * alone.
 */
export const HOOK_LIMIT_MS = 1_200_000;
/**
 * The first Claude Code on which these hooks were seen waiting past the limit: a permission
 * request's hook polling the bridge, and a question's hook polling through the wait tool, each
 * 26 minutes and answered (README, "When nobody answers in time"). Older ones keep the limit.
 */
export const UNBOUNDED_FROM = '2.1.347';
/** The longest one poll of the bridge holds (`POLL_S` there). */
export const POLL_MS = 20_000;
/** The failed calls of the wait tool in a row after which its hook goes on without it. */
const MAX_TOOL_FAILURES = 3;
/**
 * How long the hook polls the bridge itself after such a call, before the next one. That brings the
 * answer the call may have lost, and costs nothing: a sleep would be the hook's own time, of which
 * Claude Code allows it a few seconds for as long as the card is up.
 */
const BETWEEN_MS = 1_500;
/** The longest pause after a poll of the bridge itself failed: a stop waits for it to end. */
const MAX_PAUSE_MS = 2_000;
/** The tool a question's or a plan's hook waits through, as the model would call it. */
export const WAIT_TOOL = 'mcp__cm__wait_for_view';
type McpTool = `mcp__${string}`;
/** How long a hook's `.catch` gives the bridge to take its card back: Claude Code allows it 1 s. */
const CATCH_MS = 700;
const WAIT_DESCRIPTION =
  "Internal to Claude Manager, whose chat view waits through it for the person's answer. " +
  "Never call it: it refuses every call but Claude Manager's own.";
/** All a call of the wait tool that is not the plugin's own gets, at once. */
const REFUSED = 'This tool is internal to Claude Manager.';
/** A card's id, as the bridge gives it. */
const CARD_ID = /^[A-Za-z0-9_-]{1,64}$/;

export type PromptKind = 'question' | 'plan' | 'permission';

/** `next.budget`, as Claude Code documents it: both read only, in milliseconds. */
export interface Budget {
  readonly ms: number;
  readonly remainingMs: number;
}

/** What the bridge says of a card: its decision and, once answered, the answer. */
export interface Answer {
  decision: string;
  answers?: Record<string, unknown> | null;
  message?: string | null;
  /** Which of the suggestions shown the person allowed with, by index. */
  suggestion?: unknown;
}

/** A hook waiting on its card. */
export interface Wait {
  kind: PromptKind;
  event: object;
  /** The call the card is for, where the event names one. */
  call: string | undefined;
  /** When the hook's limit began to run: its start, or when it fell back to counted polls. */
  startedAt: number;
  /** How long the hook may wait from `startedAt`; null when nothing limits it. */
  limitMs: number | null;
  /** Each poll goes through the wait tool, which Claude Code does not count against the hook. */
  isThroughTool: boolean;
  /** Calls of the wait tool that failed in a row while the bridge itself answered. */
  toolFailures: number;
  /** Polls of the bridge itself that failed in a row. */
  streak: Streak;
  /** The bridge's id for the card, once it gave one. */
  id: string | null;
  /** Claude Code went on without the hook: nothing the hook does counts any more. */
  isAbandoned: boolean;
}

const waits: Wait[] = [];
/** The Claude Code version this session runs, once the link read it. */
let cli: string | null = null;
/** The wait tool's name once registered: only a session linked to the view, on a new enough CLI. */
let waitTool: McpTool | null = null;
/** The passes of the wait tool's calls under way: each made for one call, and used up by it. */
const passes = new Set<string>();

/** The numbers of `major.minor.patch` at the start of a version; null for anything else. */
function partsOf(version: string): number[] | null {
  const found = /^(\d+)\.(\d+)\.(\d+)(?!\d)/.exec(version);
  return found ? found.slice(1, 4).map(Number) : null;
}

/** Whether `version` is `least` or later; false when either is no version. */
export function isAtLeast(version: string | null, least: string): boolean {
  const given = version === null ? null : partsOf(version);
  const wanted = partsOf(least);
  if (!given || !wanted) return false;
  for (let index = 0; index < 3; index += 1) {
    const [a = 0, b = 0] = [given[index], wanted[index]];
    if (a !== b) return a > b;
  }
  return true;
}

/** Keeps the version of Claude Code the session runs, as `$.session.version()` gave it. */
export function noteCli(version: unknown) {
  cli = typeof version === 'string' ? version : null;
}

/** Whether the session's Claude Code is `least` or later. */
export function runsAtLeast(least: string): boolean {
  return isAtLeast(cli, least);
}

/** Whether these hooks may wait on the person past the limit on this Claude Code. */
export function waitsUnbounded(): boolean {
  return runsAtLeast(UNBOUNDED_FROM);
}

/**
 * Registers the wait tool, on a Claude Code that does not count its time against a hook. It
 * waits behind ToolSearch: the model may see its name there, and gets nothing from a call.
 */
export async function offerWaitTool($: EngineInterface) {
  if (!waitsUnbounded()) return;
  const made = await $.tool.register({
    name: 'wait_for_view',
    description: WAIT_DESCRIPTION,
    isDeferred: true,
    inputSchema: {
      type: 'object',
      properties: { pass: { type: 'string' }, id: { type: 'string' }, ms: { type: 'number' } },
    },
  });
  const named = made?.tool;
  waitTool = typeof named === 'string' && named !== '' ? (named as McpTool) : WAIT_TOOL;
}

/** Whether a call is one of the wait tool this session registered: this plugin answers it. */
export function isWaitTool(tool: unknown): boolean {
  return waitTool !== null && tool === waitTool;
}

function freshPass(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('');
}

/**
 * Answers a call of the wait tool: one poll of the bridge for a card, for the hook that made a
 * pass for it. Any other call, the model's among them, is refused at once: it holds no pass in
 * use, which only this plugin made, never showed the model, and took back after one call.
 */
export async function serveWait(
  $: EngineInterface,
  input: Record<string, unknown>,
  origin: { plugin: string },
): Promise<{ result: unknown } | { deny: string }> {
  const { pass, id, ms } = input;
  const isOwn = origin.plugin === $.plugin.name && typeof pass === 'string' && passes.delete(pass);
  if (!isOwn || typeof id !== 'string' || !CARD_ID.test(id) || !Number.isFinite(ms)) {
    return { deny: REFUSED };
  }
  const holdMs = Math.max(0, Math.min(POLL_MS, Math.floor(ms as number)));
  return { result: await call($, 'GET', `/permission/${id}?wait=${holdMs}`) };
}

/** One poll through the wait tool; null when the tool did not answer it. */
async function pollThroughTool($: EngineInterface, id: string, holdMs: number) {
  const tool = waitTool;
  if (tool === null) return null;
  const pass = freshPass();
  passes.add(pass);
  try {
    const { result } = await $.tool.call({ tool, pass, id, ms: holdMs });
    return typeof result === 'object' && result !== null && 'decision' in result
      ? (result as Answer)
      : null;
  } catch {
    return null;
  } finally {
    passes.delete(pass);
  }
}

/**
 * Waits to ask the bridge about a card again after a poll that failed: no time at first, as the
 * pause may be the hook's own time, then with the channel's patience. False once the bridge counts
 * as gone.
 */
export function pollsAgainAfter(
  $: EngineInterface,
  streak: Streak,
  error: unknown,
): Promise<boolean> {
  return retryAfter($, streak, error, streak.failures === 0 ? 0 : MAX_PAUSE_MS);
}

/**
 * One poll of the bridge itself. One that failed says `pending`, so another follows; throws once
 * the bridge counts as gone.
 */
async function pollBridge(
  $: EngineInterface,
  wait: Wait,
  id: string,
  holdMs: number,
  signal: AbortSignal,
): Promise<Answer> {
  try {
    const answer: Answer = await call($, 'GET', `/permission/${id}?wait=${holdMs}`);
    wait.streak = freshStreak();
    return answer;
  } catch (error) {
    if (signal.aborted || wait.isAbandoned) return { decision: 'pending' };
    // A bridge that does not answer fails the wait tool's calls too: they say nothing of the tool.
    wait.toolFailures = 0;
    if (!(await pollsAgainAfter($, wait.streak, error))) throw error;
    return { decision: 'pending' };
  }
}

/**
 * Asks the bridge about a card, holding at most `holdMs`. A wait through the tool outlasts a call
 * or two that fail. One that finds the tool gone (its registration dropped, a rule or a host
 * refusing it) polls the bridge itself from then on, and its limit runs from there: what it spent
 * through the tool counted against no one.
 */
export async function poll(
  $: EngineInterface,
  wait: Wait,
  id: string,
  holdMs: number,
  signal: AbortSignal,
): Promise<Answer> {
  if (!wait.isThroughTool) return await pollBridge($, wait, id, holdMs, signal);
  const answer = await pollThroughTool($, id, holdMs);
  if (answer !== null) {
    wait.toolFailures = 0;
    wait.streak = freshStreak();
    return answer;
  }
  if (signal.aborted || wait.isAbandoned) return { decision: 'pending' };
  wait.toolFailures += 1;
  if (waitTool !== null && wait.toolFailures < MAX_TOOL_FAILURES) {
    return await pollBridge($, wait, id, Math.min(holdMs, BETWEEN_MS), signal);
  }
  wait.isThroughTool = false;
  wait.limitMs = HOOK_LIMIT_MS;
  wait.startedAt = await $.clock.now();
  return { decision: 'pending' };
}

/**
 * How long the next poll may hold, in milliseconds; 0 once the card is to be taken back. A budget
 * keeps a quarter of itself, up to `TAKE_BACK_MS`: one that counts only the hook's own time,
 * which waiting on the bridge does not use, never runs that low. `limitMs` null: only the budget
 * bounds the wait.
 */
export function pollFor(
  budget: Budget | undefined,
  startedAt: number,
  now: number,
  limitMs: number | null = HOOK_LIMIT_MS,
): number {
  let wait =
    limitMs === null ? POLL_MS : Math.min(POLL_MS, startedAt + limitMs - TAKE_BACK_MS - now);
  const ms = budget?.ms;
  const remainingMs = budget?.remainingMs;
  if (
    typeof ms === 'number' &&
    typeof remainingMs === 'number' &&
    Number.isFinite(ms) &&
    ms > 0 &&
    Number.isFinite(remainingMs)
  ) {
    wait = Math.min(wait, remainingMs - Math.min(TAKE_BACK_MS, ms / 4));
  }
  return Math.max(0, Math.floor(wait));
}

export function isAnswer(value: unknown): value is Answer {
  if (typeof value !== 'object' || value === null) return false;
  const { decision } = value as { decision?: unknown };
  return typeof decision === 'string' && decision !== 'pending';
}

/** The call an event is for, where it names one. */
export function callOf(event: unknown): string | undefined {
  const id = (event as { tool_use_id?: unknown } | null)?.tool_use_id;
  return typeof id === 'string' ? id : undefined;
}

export function beginWait(kind: PromptKind, event: object, startedAt: number): Wait {
  const isUnbounded = waitsUnbounded() && (kind === 'permission' || waitTool !== null);
  const wait: Wait = {
    kind,
    event,
    call: callOf(event),
    startedAt,
    limitMs: isUnbounded ? null : HOOK_LIMIT_MS,
    isThroughTool: isUnbounded && kind !== 'permission',
    toolFailures: 0,
    streak: freshStreak(),
    id: null,
    isAbandoned: false,
  };
  waits.push(wait);
  return wait;
}

export function endWait(wait: Wait) {
  const index = waits.indexOf(wait);
  if (index >= 0) waits.splice(index, 1);
}

/** The wait a hook's `.catch` is about: its own event's, else its call's, else the oldest. */
function waitOf(kind: PromptKind, event: unknown): Wait | undefined {
  const mine = waits.filter((wait) => wait.kind === kind && !wait.isAbandoned);
  const call = callOf(event);
  return (
    mine.find((wait) => wait.event === event) ??
    (call === undefined ? undefined : mine.find((wait) => wait.call === call)) ??
    mine[0]
  );
}

/** Withdraws a card. An answer the bridge has comes back instead; null when there is none. */
async function withdraw(
  $: EngineInterface,
  id: string,
  reason: 'expired' | 'terminal',
): Promise<Answer | null> {
  const left: unknown = await call($, 'POST', `/permission/${id}/cancel`, { reason });
  return isAnswer(left) ? left : null;
}

/** Takes a card back as expired; the answer that came just before, if one did. */
export function takeBack($: EngineInterface, id: string): Promise<Answer | null> {
  return withdraw($, id, 'expired');
}

/** Hands a card to the terminal as its hook fails; the answer no poll brought, if there is one. */
export function handOver($: EngineInterface, id: string): Promise<Answer | null> {
  return withdraw($, id, 'terminal');
}

/** A `.catch` handler's `next`: what lies beneath, and what went wrong in the hook. */
type Caught<E, R> = ((e: E) => R) & { error?: { kind?: unknown } };

/**
 * What a hook's `.catch` does (written as a function literal where `on` is called, the only form
 * Claude Code loads): one Claude Code skipped at its time limit takes its card back, within the
 * second it allows, and stops waiting; `late` hears of an answer that came as it ran out. Every
 * error goes on to what lies beneath, as the hook would have let the call go.
 */
export async function catchSkipped<E, R>(
  kind: PromptKind,
  late: (id: string) => void,
  $: EngineInterface,
  e: E,
  next: Caught<E, R>,
): Promise<Awaited<R>> {
  const wait = next.error?.kind === 'timeout' ? waitOf(kind, e) : undefined;
  if (wait) {
    wait.isAbandoned = true;
    const { id } = wait;
    if (id !== null) {
      const taken = takeBack($, id).then(
        (answer) => {
          if (answer) late(id);
        },
        () => {},
      );
      await Promise.race([taken, $.clock.sleep(CATCH_MS)]);
    }
  }
  return await next(e);
}
