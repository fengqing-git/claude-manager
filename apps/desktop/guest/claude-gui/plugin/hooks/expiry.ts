// A card waits on the person only as long as its hook may. Claude Code skips a hook that runs
// past its time (`next.budget`; 1200 s on 2.1.330, its calls to the bridge included) and goes on
// to its own dialog in the terminal, which would leave the card up where no hook waits for its
// answer. So a card is taken back before that, as `expired`: the bridge tells the view it moved to
// the terminal, and the hook hands the call to Claude Code's dialog. A hook skipped all the same
// has its card taken back by its `.catch`. Nothing here ever answers for the person.
import type { EngineInterface } from 'claude-code';
import { call } from './channel.ts';

/**
 * What is left of a hook's time when its card is taken back, at most: one poll may hold 20 s at
 * the bridge and a call 30 s in all, the call that takes the card back may wait on a busy Linux,
 * and Claude Code still has to get the call back.
 */
export const TAKE_BACK_MS = 60_000;
/**
 * The time 2.1.330 gave these hooks, calls to the bridge included: the card goes back before it
 * whatever `next.budget` says, as a budget may count the hook's own time alone.
 */
export const HOOK_LIMIT_MS = 1_200_000;
/** The longest one poll of the bridge holds (`POLL_S` there). */
export const POLL_MS = 20_000;
/** How long a hook's `.catch` gives the bridge to take its card back: Claude Code allows it 1 s. */
const CATCH_MS = 700;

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
  startedAt: number;
  /** The bridge's id for the card, once it gave one. */
  id: string | null;
  /** Claude Code went on without the hook: nothing the hook does counts any more. */
  isAbandoned: boolean;
}

const waits: Wait[] = [];

/**
 * How long the next poll may hold, in milliseconds; 0 once the card is to be taken back. A budget
 * keeps a quarter of itself, up to `TAKE_BACK_MS`: one that counts only the hook's own time,
 * which waiting on the bridge does not use, never runs that low.
 */
export function pollFor(budget: Budget | undefined, startedAt: number, now: number): number {
  let wait = Math.min(POLL_MS, startedAt + HOOK_LIMIT_MS - TAKE_BACK_MS - now);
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
  const wait: Wait = {
    kind,
    event,
    call: callOf(event),
    startedAt,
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

/**
 * Takes a card back as expired. The answer the bridge took just before, which no poll read yet,
 * comes back instead; null when there was none.
 */
export async function takeBack($: EngineInterface, id: string): Promise<Answer | null> {
  const left: unknown = await call($, 'POST', `/permission/${id}/cancel`, { reason: 'expired' });
  return isAnswer(left) ? left : null;
}

/** Hands a card to the terminal when its hook fails, rather than leave it up. */
export async function handOver($: EngineInterface, id: string) {
  await call($, 'POST', `/permission/${id}/cancel`, { reason: 'terminal' });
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
