import type { DaemonClient } from '@/ipc/client';

/**
 * Watches one terminal session from the side: how much output arrived, how much the terminal
 * has parsed (its acknowledgements), and where a marker line ended. Development self-test only.
 */
export class TerminalProbe {
  received = 0;
  parsed = 0;
  chunks = 0;
  isReady = false;
  private readonly marker: Uint8Array;
  private matched = 0;
  private armed = false;
  /** Offset in the output just past the marker, once it arrived. */
  private markerEnd: number | null = null;
  private markerArrivedAt = 0;
  private waiting: ((at: number) => void) | null = null;
  /** Chunks not yet parsed: where each ends in the output, and when it arrived. */
  private unparsed: { end: number; arrivedAt: number }[] = [];
  private lagTotal = 0;
  private lagCount = 0;
  private lagMax = 0;

  constructor(marker: string) {
    this.marker = new TextEncoder().encode(marker);
  }

  /** The next marker to arrive after this call counts, and parse delays start over. */
  arm(): void {
    this.armed = true;
    this.matched = 0;
    this.markerEnd = null;
    this.lagTotal = 0;
    this.lagCount = 0;
    this.lagMax = 0;
  }

  /** How long output waited between arriving and being parsed, since `arm`. */
  get lag(): { average: number; max: number } {
    return { average: this.lagTotal / Math.max(this.lagCount, 1), max: this.lagMax };
  }

  /** Resolves with the time the marker was parsed, or rejects after `timeoutMs`. */
  markerParsed(timeoutMs: number): Promise<number> {
    return new Promise((resolve, reject) => {
      const timer = window.setTimeout(() => {
        this.waiting = null;
        reject(new Error(`the marker did not arrive within ${timeoutMs / 1000} s`));
      }, timeoutMs);
      this.waiting = (at) => {
        window.clearTimeout(timer);
        resolve(at);
      };
      this.check();
    });
  }

  /** Where the marker ended in the output, and when it arrived. */
  get marked(): { end: number; arrivedAt: number } | null {
    return this.markerEnd === null
      ? null
      : { end: this.markerEnd, arrivedAt: this.markerArrivedAt };
  }

  /** Wraps `client` so its terminal sessions report to this probe. */
  wrap(client: DaemonClient): DaemonClient {
    return {
      ...client,
      attachTerminal: (params, handlers) => {
        const session = client.attachTerminal(params, {
          onEvent: (event) => {
            if ('ready' in event) this.isReady = true;
            handlers.onEvent(event);
          },
          onData: (data) => {
            this.scan(data);
            handlers.onData(data);
          },
        });
        return {
          ...session,
          ack: (bytes) => {
            this.parsed += bytes;
            this.measureLag();
            this.check();
            session.ack(bytes);
          },
        };
      },
    };
  }

  private measureLag(): void {
    const now = performance.now();
    while (this.unparsed.length > 0 && (this.unparsed[0]?.end ?? 0) <= this.parsed) {
      const chunk = this.unparsed.shift();
      if (!chunk) break;
      const lag = now - chunk.arrivedAt;
      this.lagTotal += lag;
      this.lagCount += 1;
      this.lagMax = Math.max(this.lagMax, lag);
    }
  }

  private scan(data: Uint8Array): void {
    const base = this.received;
    this.received += data.byteLength;
    this.chunks += 1;
    this.unparsed.push({ end: this.received, arrivedAt: performance.now() });
    if (!this.armed || this.markerEnd !== null) return;
    const first = this.marker[0] ?? 0;
    let index = 0;
    while (index < data.length) {
      if (this.matched === 0) {
        const start = data.indexOf(first, index);
        if (start === -1) return;
        index = start;
      }
      if (data[index] === this.marker[this.matched]) {
        this.matched += 1;
        index += 1;
        if (this.matched === this.marker.length) {
          this.markerEnd = base + index;
          this.markerArrivedAt = performance.now();
          return;
        }
      } else {
        // A mismatch may itself start the marker; look at this byte again from scratch.
        if (this.matched === 0) index += 1;
        this.matched = 0;
      }
    }
  }

  private check(): void {
    if (this.waiting && this.markerEnd !== null && this.parsed >= this.markerEnd) {
      const done = this.waiting;
      this.waiting = null;
      done(performance.now());
    }
  }
}
