// What the app holds of each followed task's transcript: its events in `seq` order, from the
// daemon's pages and its `crew.taskEvents`. Only tasks someone is looking at are held, and each
// only up to MAX_EVENTS, the oldest going first.
import type {
  TeamInput,
  TeamJobEvent,
  TeamJobEvents,
  TeamTranscript,
  TeamTranscriptQuery,
} from '@/ipc/types';

export const MAX_EVENTS = 5000;
/** One page of the daemon: what opening a task reads, and each "earlier" asks for. */
export const PAGE = 400;
/** What filling a gap asks for at a time; the daemon's most. */
const CATCH_UP_PAGE = 1000;
/** A task nobody looks at any more is kept this long, for a view that comes right back. */
const KEEP_MS = 15_000;

export type TranscriptStatus = 'loading' | 'ready' | 'failed';

export interface TranscriptState {
  /** Ascending by `seq`, each once. */
  events: readonly TeamJobEvent[];
  /** The `seq` the next event will get; 0 until the daemon has said. */
  next: number;
  /** The oldest `seq` the daemon still keeps: older ones were dropped to save room. */
  first: number;
  /** Kept events come before the first one held. */
  hasEarlier: boolean;
  isLoadingEarlier: boolean;
  input: TeamInput | null;
  status: TranscriptStatus;
}

export type FetchTranscript = (query: TeamTranscriptQuery) => Promise<TeamTranscript>;

const EMPTY: TranscriptState = {
  events: [],
  next: 0,
  first: 1,
  hasEarlier: false,
  isLoadingEarlier: false,
  input: null,
  status: 'loading',
};

interface Held {
  state: TranscriptState;
  views: number;
  release: ReturnType<typeof setTimeout> | null;
  /** Bumped whenever what is held starts over, so an answer to an older request is ignored. */
  generation: number;
  isCatchingUp: boolean;
  /** A gap that asking did not fill: not asked about again until the next resync. */
  deadEnd: number | null;
}

function lastSeq(events: readonly TeamJobEvent[]): number {
  return events[events.length - 1]?.seq ?? 0;
}

/** Both runs in `seq` order, each event once; the held copy wins. */
export function mergeEvents(
  held: readonly TeamJobEvent[],
  incoming: readonly TeamJobEvent[],
): readonly TeamJobEvent[] {
  if (incoming.length === 0) return held;
  const sorted = [...incoming].sort((a, b) => a.seq - b.seq);
  const first = sorted[0];
  if (first && first.seq > lastSeq(held)) {
    const fresh = sorted.filter((event, index) => sorted[index - 1]?.seq !== event.seq);
    return held.length === 0 ? fresh : [...held, ...fresh];
  }
  const merged: TeamJobEvent[] = [];
  let a = 0;
  let b = 0;
  while (a < held.length || b < sorted.length) {
    const left = held[a];
    const right = sorted[b];
    const next = !right || (left && left.seq <= right.seq) ? left : right;
    if (!next) break;
    if (next === left) a += 1;
    else b += 1;
    if (merged[merged.length - 1]?.seq !== next.seq) merged.push(next);
  }
  return merged;
}

/** Where the first event missing among those held would go, after `seq`; null with none missing. */
export function firstGap(events: readonly TeamJobEvent[], next: number): number | null {
  for (let index = 1; index < events.length; index += 1) {
    const before = events[index - 1];
    const event = events[index];
    if (before && event && event.seq !== before.seq + 1) return before.seq;
  }
  const last = lastSeq(events);
  return events.length > 0 && next > last + 1 ? last : null;
}

export class TranscriptStore {
  private readonly held = new Map<string, Held>();
  private readonly listeners = new Set<() => void>();

  constructor(
    private readonly fetch: FetchTranscript,
    private readonly maxEvents = MAX_EVENTS,
  ) {}

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  get(job: string): TranscriptState | undefined {
    return this.held.get(job)?.state;
  }

  /** Someone looks at the task: its transcript is read and kept current until they stop. */
  open(job: string): () => void {
    let held = this.held.get(job);
    if (!held) {
      held = {
        state: EMPTY,
        views: 0,
        release: null,
        generation: 0,
        isCatchingUp: false,
        deadEnd: null,
      };
      this.held.set(job, held);
      this.loadLatest(job, held);
      this.notify();
    } else if (held.state.status === 'failed') this.loadLatest(job, held);
    const entry = held;
    entry.views += 1;
    if (entry.release !== null) clearTimeout(entry.release);
    entry.release = null;
    let isOpen = true;
    return () => {
      if (!isOpen) return;
      isOpen = false;
      entry.views -= 1;
      if (entry.views > 0) return;
      entry.release = setTimeout(() => {
        if (entry.views > 0 || this.held.get(job) !== entry) return;
        this.held.delete(job);
        this.notify();
      }, KEEP_MS);
    };
  }

  /** What `crew.taskEvents` brought; repeats and overlaps change nothing, a gap is filled. */
  receive(batch: TeamJobEvents): void {
    const held = this.held.get(batch.job);
    if (!held) return;
    this.update(held, {
      next: Math.max(held.state.next, batch.next),
      input: batch.input,
      ...this.capped(mergeEvents(held.state.events, batch.events)),
    });
    if (held.state.status === 'ready') this.fillGaps(batch.job, held);
  }

  /** The event stream started again: what came meanwhile is read. */
  resync(job: string): void {
    const held = this.held.get(job);
    if (!held) return;
    held.deadEnd = null;
    if (held.state.status === 'failed') this.loadLatest(job, held);
    else if (held.state.status === 'ready') this.catchUp(job, held, lastSeq(held.state.events));
  }

  /** The task was deleted: what was held of it goes, and late answers are ignored. */
  forget(job: string): void {
    const held = this.held.get(job);
    if (!held) return;
    held.generation += 1;
    if (held.release !== null) clearTimeout(held.release);
    this.held.delete(job);
    this.notify();
  }

  retry(job: string): void {
    const held = this.held.get(job);
    if (held && held.state.status === 'failed') this.loadLatest(job, held);
  }

  /** The page before the first event held, while there is one and room for it. */
  loadEarlier(job: string): void {
    const held = this.held.get(job);
    const oldest = held?.state.events[0];
    if (!held || !oldest || !held.state.hasEarlier || held.state.isLoadingEarlier) return;
    const room = Math.min(PAGE, this.maxEvents - held.state.events.length);
    if (room <= 0) return;
    const { generation } = held;
    this.update(held, { isLoadingEarlier: true });
    this.fetch({ job, before: oldest.seq, limit: room }).then(
      (page) => {
        if (held.generation !== generation) return;
        this.update(held, {
          events: mergeEvents(held.state.events, page.events),
          hasEarlier: page.hasEarlier,
          first: page.first,
          isLoadingEarlier: false,
        });
      },
      () => {
        if (held.generation === generation) this.update(held, { isLoadingEarlier: false });
      },
    );
  }

  private loadLatest(job: string, held: Held): void {
    const generation = ++held.generation;
    if (held.state.status !== 'loading') this.update(held, { status: 'loading' });
    this.fetch({ job, limit: PAGE }).then(
      (page) => {
        if (held.generation !== generation) return;
        this.update(held, {
          next: Math.max(held.state.next, page.next),
          first: page.first,
          hasEarlier: page.hasEarlier,
          input: page.input,
          status: 'ready',
          ...this.capped(mergeEvents(held.state.events, page.events)),
        });
        this.fillGaps(job, held);
      },
      () => {
        if (held.generation !== generation) return;
        this.update(held, { status: held.state.events.length > 0 ? 'ready' : 'failed' });
      },
    );
  }

  private restart(job: string, held: Held): void {
    held.deadEnd = null;
    held.isCatchingUp = false;
    this.update(held, { ...EMPTY });
    this.loadLatest(job, held);
  }

  private fillGaps(job: string, held: Held): void {
    if (held.isCatchingUp) return;
    const gap = firstGap(held.state.events, held.state.next);
    if (gap !== null && gap !== held.deadEnd) this.catchUp(job, held, gap);
  }

  /** Everything after `after`, a page at a time while the daemon has more. */
  private catchUp(job: string, held: Held, after: number): void {
    if (held.isCatchingUp) return;
    held.isCatchingUp = true;
    const { generation } = held;
    this.fetch({ job, after, limit: CATCH_UP_PAGE }).then(
      (page) => {
        if (held.generation !== generation) return;
        held.isCatchingUp = false;
        // The daemon does not know an event that was held: its record started over.
        if (page.next <= after) {
          this.restart(job, held);
          return;
        }
        const before = held.state.events;
        const events = mergeEvents(before, page.events);
        held.deadEnd = events.length === before.length ? after : null;
        this.update(held, {
          next: Math.max(held.state.next, page.next),
          input: page.input,
          ...this.capped(events),
        });
        this.fillGaps(job, held);
      },
      () => {
        if (held.generation !== generation) return;
        held.isCatchingUp = false;
        held.deadEnd = after;
      },
    );
  }

  /** At most `maxEvents`, the oldest going first: the daemon still has them. */
  private capped(events: readonly TeamJobEvent[]): Partial<TranscriptState> {
    if (events.length <= this.maxEvents) return { events };
    return { events: events.slice(events.length - this.maxEvents), hasEarlier: true };
  }

  private update(held: Held, patch: Partial<TranscriptState>): void {
    held.state = { ...held.state, ...patch };
    this.notify();
  }

  private notify(): void {
    for (const listener of [...this.listeners]) listener();
  }
}
