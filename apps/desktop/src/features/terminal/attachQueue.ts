/** A job that never says it is done gives its place up after this long. */
const SLOT_TIMEOUT_MS = 30_000;

interface Job {
  key: string;
  run: () => Promise<void>;
}

/** Runs jobs at most `limit` at a time, in order, the urgent ones first. */
export class AttachQueue {
  private readonly running = new Set<string>();
  private waiting: Job[] = [];

  constructor(
    private readonly limit: number,
    private readonly timeoutMs = SLOT_TIMEOUT_MS,
  ) {}

  /** Keys running now. */
  get active(): readonly string[] {
    return [...this.running];
  }

  /** Adds a job unless one for `key` waits or runs already; urgent ones go to the front. */
  add(key: string, run: () => Promise<void>, isUrgent = false): void {
    if (this.running.has(key) || this.waiting.some((job) => job.key === key)) {
      if (isUrgent) this.promote(key);
      return;
    }
    if (isUrgent) this.waiting.unshift({ key, run });
    else this.waiting.push({ key, run });
    this.pump();
  }

  /** Moves a waiting job to the front, as when its tab comes on screen. */
  promote(key: string): void {
    const at = this.waiting.findIndex((job) => job.key === key);
    if (at <= 0) return;
    const [job] = this.waiting.splice(at, 1);
    if (job) this.waiting.unshift(job);
  }

  /** Drops the jobs still waiting; those running finish on their own. */
  clear(): void {
    this.waiting = [];
  }

  private pump(): void {
    while (this.running.size < this.limit) {
      const job = this.waiting.shift();
      if (!job) return;
      this.running.add(job.key);
      let timer: ReturnType<typeof setTimeout> | undefined;
      const timeout = new Promise<void>((resolve) => {
        timer = setTimeout(resolve, this.timeoutMs);
      });
      void Promise.race([Promise.resolve().then(job.run), timeout])
        .catch(() => {})
        .finally(() => {
          clearTimeout(timer);
          this.running.delete(job.key);
          this.pump();
        });
    }
  }
}
