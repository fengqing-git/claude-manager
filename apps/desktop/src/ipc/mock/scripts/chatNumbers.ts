// The numbers the plugin adds to a main turn's end in the mock: how long it took
// (`turn.complete`'s durationMs), the tokens it used (`usage`) and what that cost at list price,
// counted from what the turn did. A billed-by-usage account's readings carry no rate-limit window.
import type { MockChatSwitches } from '../chatSwitches';

/** Dollars per token at list price. */
const PRICE = { input: 5e-6, output: 25e-6, cacheRead: 0.5e-6, cacheWrite: 6.25e-6 };

interface Tally {
  startedAt: number;
  /** The main loop's calls. */
  calls: number;
  /** The characters Claude wrote. */
  written: number;
  /** The output tokens the status line counted last. */
  counted: number;
}

export interface TurnUsage {
  input: number;
  output: number;
  cacheRead: number;
  cacheWrite: number;
}

/** What a turn that made `calls` calls and wrote `written` characters used. */
export function usageOf(calls: number, written: number, counted: number): TurnUsage {
  return {
    input: 30 + calls * 900,
    output: Math.max(counted, 40 + calls * 120 + Math.ceil(written * 0.6)),
    cacheRead: calls * 9_000,
    cacheWrite: calls * 1_100,
  };
}

export function costOf(usage: TurnUsage): number {
  const dollars =
    usage.input * PRICE.input +
    usage.output * PRICE.output +
    usage.cacheRead * PRICE.cacheRead +
    usage.cacheWrite * PRICE.cacheWrite;
  return Math.round(dollars * 1e6) / 1e6;
}

type Event = Record<string, unknown> & { kind?: unknown };

function eventOf(message: unknown): Event | null {
  const { type, event } = (message ?? {}) as { type?: unknown; event?: unknown };
  return type === 'event' && typeof event === 'object' && event !== null ? (event as Event) : null;
}

/**
 * `send` puts a line on its way; the module sends the latest `usage` reading again when the
 * account's billing changes on the developer page, so an open tab reads it at once.
 */
export function createChatNumbers(
  switches: MockChatSwitches,
  send: (message: unknown) => void,
  now: () => number = () => Date.now(),
) {
  const tallies = new Map<string, Tally>();
  let latest: Tally | null = null;
  let reading: Event | null = null;
  let isBilledByUsage = switches.current.isBilledByUsage;
  const stopSwitches = switches.onChange(() => {
    if (switches.current.isBilledByUsage === isBilledByUsage) return;
    isBilledByUsage = switches.current.isBilledByUsage;
    if (reading) send({ type: 'event', event: reading });
  });

  /** A turn's end with its numbers; an interrupted or failed one has its duration only. */
  const ended = (event: Event): Event => {
    const tally = typeof event.turn === 'string' ? tallies.get(event.turn) : undefined;
    if (!tally) return event;
    tallies.delete(event.turn as string);
    if (latest === tally) latest = null;
    const durationMs = Math.max(0, now() - tally.startedAt);
    if (event.reason === 'aborted' || event.reason === 'error') return { ...event, durationMs };
    const usage = usageOf(tally.calls, tally.written, tally.counted);
    return { ...event, durationMs, usage, costUsd: costOf(usage) };
  };

  return {
    /** What the plugin makes of a line before it leaves. */
    stamp(message: unknown): unknown {
      const event = eventOf(message);
      if (!event) return message;
      switch (event.kind) {
        case 'turn_start':
          if (typeof event.turn === 'string') {
            latest = { startedAt: now(), calls: 0, written: 0, counted: 0 };
            tallies.set(event.turn, latest);
          }
          return message;
        case 'tool_start':
          if (latest && event.agent === null) latest.calls += 1;
          return message;
        case 'text': {
          const tally = typeof event.turn === 'string' ? tallies.get(event.turn) : undefined;
          if (tally && typeof event.text === 'string') tally.written += event.text.length;
          return message;
        }
        case 'tokens':
          if (latest && typeof event.output === 'number') latest.counted = event.output;
          return message;
        case 'turn_end':
          return { type: 'event', event: ended(event) };
        case 'usage':
          reading = event;
          return switches.current.isBilledByUsage
            ? { type: 'event', event: { ...event, rateLimits: [] } }
            : message;
        default:
          return message;
      }
    },

    dispose(): void {
      stopSwitches();
    },
  };
}
