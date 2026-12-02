import type {
  TeamInput,
  TeamJobEvent,
  TeamJobItem,
  TeamTranscript,
  TeamTranscriptQuery,
} from '../../types';
import type { MockRuntime } from '../runtime';

const DEFAULT_PAGE = 400;
const MAX_PAGE = 1000;
/** Like the daemon, a task keeps only its latest events. */
const MAX_KEPT = 5000;
/** Events go out a few times a second, gathered, as the daemon sends them. */
const BATCH_MS = 250;
const MAX_BATCH = 500;

interface Log {
  events: TeamJobEvent[];
  next: number;
  unsent: TeamJobEvent[];
}

/** Each agent task's transcript, numbered from 1, paged by `crew.transcript`, sent as `crew.taskEvents`. */
export class MockTranscripts {
  private readonly logs = new Map<string, Log>();
  private flushing: (() => void) | null = null;

  constructor(
    private readonly runtime: MockRuntime,
    private readonly inputOf: (task: string) => TeamInput,
  ) {}

  has(job: string): boolean {
    return this.logs.has(job);
  }

  /** What happened before anyone asked, spread evenly from `from` to `to`; nothing is sent. */
  seed(job: string, items: readonly TeamJobItem[], from: number, to: number): void {
    const log = this.log(job);
    const span = Math.max(0, to - from);
    items.forEach((item, index) => {
      const at = items.length > 1 ? from + (span * index) / (items.length - 1) : to;
      this.keep(log, {
        seq: log.next,
        at: new Date(at).toISOString(),
        item: structuredClone(item),
      });
    });
  }

  /** What just happened: kept now, sent with the next batch. */
  append(job: string, items: readonly TeamJobItem[]): void {
    if (items.length === 0) return;
    const log = this.log(job);
    const at = this.runtime.timestamp();
    for (const item of items) {
      const event = { seq: log.next, at, item: structuredClone(item) };
      this.keep(log, event);
      log.unsent.push(event);
    }
    this.flushing ??= this.runtime.schedule(BATCH_MS, () => this.flush());
  }

  /**
   * A page of the transcript in `seq` order: without `after` or `before` the latest events;
   * `after` the ones following it, oldest first; `before` the latest ones ahead of it.
   */
  page({ job, after, before, limit }: TeamTranscriptQuery): TeamTranscript {
    const log = this.log(job);
    const size = Math.min(Math.max(Math.floor(limit ?? DEFAULT_PAGE), 1), MAX_PAGE);
    const kept = log.events;
    const first = kept[0]?.seq ?? log.next;
    let events: TeamJobEvent[];
    let hasLater = false;
    if (after !== undefined) {
      const newer = kept.filter(
        (event) => event.seq > after && (before === undefined || event.seq < before),
      );
      events = newer.slice(0, size);
      hasLater = newer.length > size;
    } else {
      const older = before === undefined ? kept : kept.filter((event) => event.seq < before);
      events = older.slice(-size);
    }
    const start = events[0]?.seq ?? (after !== undefined ? after + 1 : (before ?? log.next));
    return {
      job,
      events: structuredClone(events),
      next: log.next,
      first,
      hasEarlier: kept.length > 0 && first < start,
      hasLater,
      input: this.inputOf(job),
    };
  }

  private log(job: string): Log {
    let log = this.logs.get(job);
    if (!log) {
      log = { events: [], next: 1, unsent: [] };
      this.logs.set(job, log);
    }
    return log;
  }

  private keep(log: Log, event: TeamJobEvent): void {
    log.events.push(event);
    log.next = event.seq + 1;
    if (log.events.length > MAX_KEPT) log.events.splice(0, log.events.length - MAX_KEPT);
  }

  private flush(): void {
    this.flushing = null;
    for (const [job, log] of this.logs) {
      if (log.unsent.length === 0) continue;
      // A batch too large to send loses its start; the client fills the gap with `after`.
      const events = log.unsent.slice(-MAX_BATCH);
      log.unsent = [];
      this.runtime.emit({
        event: 'crew.taskEvents',
        data: structuredClone({ job, events, next: log.next, input: this.inputOf(job) }),
      });
    }
  }
}
