// The plugin's side of the wire to the bridge beside it. Events wait in one queue and go out in
// order, one call at a time, so a slow bridge never holds up the model's stream.
import type { EngineInterface } from 'claude-code';

/** The most of one result's text an event carries. */
export const MAX_RESULT_CHARS = 16 * 1024;
const MAX_QUEUE = 4096;
const MAX_BATCH = 256;
/** The bridge refuses a body over 4 MiB, and the whole batch with it. */
const MAX_BATCH_BYTES = 2_000_000;
/** The bridge drops a line to the app over 1 MiB. */
const MAX_EVENT_CHARS = 900_000;
/** The most of a call's input, as JSON, that goes whole; `translate/card.rs` knows it too. */
export const MAX_INPUT_CHARS = 32 * 1024;
/**
 * Calls to the bridge that fail in a row are tried again, the first few at once and then slower,
 * for about ten minutes before the bridge counts as gone. A Linux that stalls under load, or a
 * bridge busy for a moment, comes back; a link given up stays down for the rest of the session,
 * and the chat view, and any message the app holds for it, with it.
 */
const MAX_FAILURES = 128;
/**
 * A bridge that has ended leaves no socket, and one that was killed refuses the connection: five
 * such calls in a row, about a second, and the hooks pass through to the terminal again.
 */
const MAX_UNREACHED = 5;
const RETRY_MS = 250;
const MAX_RETRY_MS = 5000;
/** What a refused or missing socket is called in the error of a call that never got there. */
const UNREACHED_CODES = /\b(?:ECONNREFUSED|ENOENT|ENOTSOCK)\b/;

interface Link {
  socket: string;
  token: string;
}

let link: Link | null = null;
let queue: Record<string, unknown>[] = [];
let lost = 0;
let wake: (() => void) | null = null;

/**
 * `text` cut to at most `limit` UTF-16 units, never inside a character: half of a surrogate pair
 * would reach the bridge as a lone surrogate, which no UTF-8 line can carry. Every text this
 * plugin bounds is cut here.
 */
export function cutText(text: string, limit: number): string {
  if (text.length <= limit) return text;
  const last = text.charCodeAt(limit - 1);
  return text.slice(0, last >= 0xd800 && last <= 0xdbff ? limit - 1 : limit);
}

export function openLink(socket: string, token: string) {
  link = { socket, token };
}

export function closeLink() {
  link = null;
}

export function hasLink(): boolean {
  return link !== null;
}

/** How long to wait after `failures` failed calls in a row: 250 ms four times, then doubling. */
export function retryDelay(failures: number): number {
  return Math.min(MAX_RETRY_MS, RETRY_MS * 2 ** Math.max(0, failures - 4));
}

/**
 * A call that failed. `isUnreached`: it never got to a bridge (its socket is gone, or nothing
 * listens there), so nothing it carried was taken.
 */
export class BridgeCallError extends Error {
  readonly isUnreached: boolean;

  constructor(message: string, isUnreached: boolean) {
    super(message);
    this.isUnreached = isUnreached;
  }
}

export function isUnreached(error: unknown): boolean {
  return error instanceof BridgeCallError && error.isUnreached;
}

/** Whether a fetch that threw names a refused or missing socket. */
export function namesUnreached(error: unknown): boolean {
  const code =
    typeof error === 'object' && error !== null ? (error as { code?: unknown }).code : '';
  return UNREACHED_CODES.test(`${String(error)} ${String(code)}`);
}

/** Failed calls in a row, and how many of the latest of them reached no bridge at all. */
export interface Streak {
  failures: number;
  unreached: number;
}

export function freshStreak(): Streak {
  return { failures: 0, unreached: 0 };
}

/**
 * Waits to try the bridge again after `error` failed one more call, `mostMs` at most; false once it
 * counts as gone: after about a second of calls that reached no bridge, or `MAX_FAILURES` of any
 * kind, about ten minutes where `mostMs` cuts no wait short.
 */
export async function retryAfter(
  $: EngineInterface,
  streak: Streak,
  error: unknown,
  mostMs = MAX_RETRY_MS,
): Promise<boolean> {
  streak.failures += 1;
  streak.unreached = isUnreached(error) ? streak.unreached + 1 : 0;
  if (streak.failures >= MAX_FAILURES || streak.unreached >= MAX_UNREACHED) return false;
  await $.clock.sleep(Math.min(mostMs, retryDelay(streak.failures)));
  return true;
}

/** Whether a fetch that threw never reached the bridge: its error says so, or the socket is gone. */
async function wasUnreached($: EngineInterface, socket: string, error: unknown): Promise<boolean> {
  if (namesUnreached(error)) return true;
  return !(await $.fs.exists(socket).catch(() => true));
}

export async function call($: EngineInterface, method: string, path: string, body?: unknown) {
  const current = link;
  if (!current) throw new BridgeCallError('no bridge', true);
  let response: Awaited<ReturnType<EngineInterface['http']['fetch']>>;
  try {
    response = await $.http.fetch(`http://bridge${path}`, {
      method,
      socketPath: current.socket,
      headers: { authorization: `Bearer ${current.token}`, 'content-type': 'application/json' },
      ...(body === undefined ? {} : { body: JSON.stringify(body) }),
    });
  } catch (error) {
    const unreached = await wasUnreached($, current.socket, error);
    throw new BridgeCallError(
      `the bridge could not be reached: ${cutText(String(error), 200)}`,
      unreached,
    );
  }
  if (!response.ok) throw new BridgeCallError(`the bridge answered ${response.status}`, false);
  return JSON.parse(response.text);
}

function charsOf(value: unknown): number {
  try {
    return (JSON.stringify(value) ?? '').length;
  } catch {
    return Number.POSITIVE_INFINITY;
  }
}

/** The size of `text` as UTF-8, which is never less than its length. */
function utf8Length(text: string): number {
  let bytes = text.length;
  for (let index = 0; index < text.length; index += 1) {
    const unit = text.charCodeAt(index);
    if (unit >= 0x80) bytes += unit < 0x800 || (unit >= 0xd800 && unit <= 0xdfff) ? 1 : 2;
  }
  return bytes;
}

/** The size of an event's JSON as UTF-8. */
function bytesOf(event: unknown): number {
  let text: string;
  try {
    text = JSON.stringify(event) ?? '';
  } catch {
    // Its call fails all the same, and the batch is counted as failed.
    return 0;
  }
  return utf8Length(text);
}

/** An event as it may be queued: one too large for a line of its own loses its `detail`. */
function sized(event: Record<string, unknown>): Record<string, unknown> {
  if (event.detail === undefined || charsOf(event) <= MAX_EVENT_CHARS) return event;
  const { detail: _detail, ...rest } = event;
  return rest;
}

export function push(given: Record<string, unknown>) {
  if (!link) return;
  const event = sized(given);
  if (queue.length >= MAX_QUEUE) {
    queue.shift();
    lost += 1;
  }
  const last = queue[queue.length - 1];
  const canMerge = event.kind === 'text' || event.kind === 'thinking';
  if (canMerge && last && last.kind === event.kind && last.block === event.block) {
    last.text = `${last.text}${event.text}`;
  } else {
    queue.push(event);
  }
  wake?.();
}

/**
 * `value` whole when its JSON fits, else the start of that JSON as `truncated`, marked with the
 * whole's size in UTF-8 bytes (`totalBytes`): what is approved past the start was never sent, so
 * the view must never take the start for the whole.
 */
export function bounded(value: unknown): unknown {
  const text = JSON.stringify(value) ?? 'null';
  if (text.length <= MAX_INPUT_CHARS) return value;
  return { truncated: cutText(text, MAX_INPUT_CHARS), totalBytes: utf8Length(text) };
}

/** The events at the head of the queue that fit in one call: always one at least. */
function takeBatch(): Record<string, unknown>[] {
  let count = 0;
  let bytes = 2;
  while (count < queue.length && count < MAX_BATCH) {
    const weight = bytesOf(queue[count]) + 1;
    if (count > 0 && bytes + weight > MAX_BATCH_BYTES) break;
    bytes += weight;
    count += 1;
  }
  const batch = queue.slice(0, count);
  queue = queue.slice(count);
  return batch;
}

/** Events that never reached the bridge go first again, the queue's bound kept by the oldest. */
function requeue(events: Record<string, unknown>[]) {
  queue = [...events, ...queue];
  const over = queue.length - MAX_QUEUE;
  if (over > 0) {
    queue = queue.slice(over);
    lost += over;
  }
}

export async function pump($: EngineInterface) {
  const streak = freshStreak();
  while (link) {
    if (queue.length === 0) {
      await new Promise<void>((resolve) => {
        wake = resolve;
      });
      wake = null;
    }
    const batch = takeBatch();
    const events = batch.slice();
    const carried = lost;
    lost = 0;
    if (carried > 0) batch.push({ kind: 'gap', lost: carried });
    try {
      await call($, 'POST', '/events', batch);
      Object.assign(streak, freshStreak());
    } catch (error) {
      lost += carried;
      // A call the bridge may have taken is not made twice: the view hears what is missing.
      if (isUnreached(error)) requeue(events);
      else lost += events.length;
      if (!(await retryAfter($, streak, error))) link = null;
    }
  }
}
