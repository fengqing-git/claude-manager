import * as eventsModule from "claude-manager:plugin/events@1.0.0";
import { own, settle } from "./call";
import { EVENT_TYPES, type EventPayloads } from "./generated/events";
import { stopping, unlessStopping } from "./stop";
import { decode } from "./wire";

const host = own(eventsModule);

export type { EventPayloads };
export type EventName = keyof EventPayloads;

/** One event, told apart by its `name`. */
export type Event<N extends EventName = EventName> = {
  [K in N]: {
    readonly name: K;
    /** The account it is about, if it is about one. */
    readonly account: string | undefined;
    /** What it carries, as the API's type; reading it throws when the app's JSON does not fit. */
    readonly payload: EventPayloads[K];
    /** What it carries, as the app sent it. */
    readonly json: string;
  };
}[N];

/**
 * Events with these names, from now on. Each needs the permission the API's docs give for it, and
 * a plugin attached to accounts hears of those accounts alone. Subscribe before reading what you
 * follow, so that nothing is missed in between.
 */
export async function subscribe<const N extends EventName>(names: readonly N[]): Promise<Subscription<N>> {
  return new Subscription<N>(await settle(() => host.subscribe([...names])));
}

/** The events of one subscription: `for await (const event of subscription)`, or `next()`. */
export class Subscription<N extends EventName = EventName> implements AsyncIterable<Event<N>> {
  readonly #events: AsyncIterator<eventsModule.Event>;
  readonly #closed: Promise<undefined>;
  #close: () => void = () => {};
  #ended = false;
  #reading = false;

  constructor(stream: AsyncIterable<eventsModule.Event>) {
    this.#events = stream[Symbol.asyncIterator]();
    this.#closed = new Promise((resolve) => {
      this.#close = () => resolve(undefined);
    });
  }

  /**
   * The next event, or `undefined` when there are no more: the plugin is stopping, the
   * subscription was closed, or the stream ended, as when the plugin fell too far behind. Then,
   * unless stopping, subscribe again and read afresh what you follow.
   */
  async next(): Promise<Event<N> | undefined> {
    if (this.#ended) {
      return undefined;
    }
    this.#reading = true;
    const read = this.#events.next().finally(() => {
      this.#reading = false;
      if (this.#ended) {
        this.#release();
      }
    });
    const next = await Promise.race([unlessStopping(read), this.#closed]);
    if (next === undefined || this.#ended) {
      // A read still under way is left as it is: ending it from a call of the app other than the
      // one that began it, such as `stop`, would end the plugin. The app ends the stream itself.
      this.#ended = true;
      return undefined;
    }
    if (next.value.done === true) {
      this.#ended = true;
      return undefined;
    }
    return eventOf(next.value.value) as Event<N>;
  }

  /** Stops hearing these events; a `next()` under way returns `undefined`. */
  close(): void {
    if (this.#ended) {
      return;
    }
    this.#ended = true;
    this.#close();
    if (!this.#reading) {
      this.#release();
    }
  }

  [Symbol.asyncIterator](): AsyncIterator<Event<N>> {
    return {
      next: async () => {
        const event = await this.next();
        return event === undefined ? { done: true, value: undefined } : { done: false, value: event };
      },
      return: async () => {
        this.close();
        return { done: true, value: undefined };
      },
    };
  }

  /** Lets the stream go, unless the plugin is stopping: then the app ends it. */
  #release(): void {
    if (!stopping()) {
      this.#events.return?.().catch(() => {});
    }
  }
}

function eventOf(raw: eventsModule.Event): Event {
  let payload: unknown;
  let read = false;
  return {
    name: raw.name as EventName,
    account: raw.account ?? undefined,
    json: raw.json,
    get payload() {
      if (!read) {
        payload = decode(EVENT_TYPES[raw.name] ?? null, JSON.parse(raw.json));
        read = true;
      }
      return payload;
    },
  } as Event;
}
