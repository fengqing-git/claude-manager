import type { TtySize } from '../types';

/**
 * Terminal output kept past this is cut from the front, as the daemon cuts past 2 MiB; smaller
 * here, so the mock gets there.
 */
export const TERMINAL_LOG_BYTES = 256 * 1024;
/** What the mock draws for output it no longer keeps; the daemon draws the screen itself. */
const SNAPSHOT = new TextEncoder().encode('\x1b[H\x1b[2J\x1b[3J');

type Item =
  | { kind: 'data'; at: number; bytes: Uint8Array }
  | { kind: 'size'; at: number; size: TtySize };

export interface TerminalReplay {
  /** Where the replayed output starts. */
  from: number;
  /** Bytes that redraw the terminal as it stood at `from`; none while nothing was cut. */
  snapshot: Uint8Array;
  /** The size at `from`. */
  size: TtySize;
  /** The kept output from `from`, with the size changes where they happened. */
  items: ({ data: Uint8Array } | { size: TtySize })[];
}

/** A held terminal's output and size changes in order, placed by bytes written so far. */
export class TerminalLog {
  first = 0;
  next = 0;
  private items: Item[] = [];
  private kept = 0;
  private isCut = false;
  /** The size before the first item kept. */
  private startSize: TtySize;
  private current: TtySize;

  constructor(
    size: TtySize,
    private readonly limit = TERMINAL_LOG_BYTES,
  ) {
    this.startSize = { ...size };
    this.current = { ...size };
  }

  get size(): TtySize {
    return { ...this.current };
  }

  write(bytes: Uint8Array): void {
    if (bytes.byteLength === 0) return;
    this.items.push({ kind: 'data', at: this.next, bytes: bytes.slice() });
    this.next += bytes.byteLength;
    this.kept += bytes.byteLength;
    while (this.kept > this.limit) {
      const oldest = this.items.shift();
      if (!oldest) break;
      this.isCut = true;
      if (oldest.kind === 'size') this.startSize = oldest.size;
      else this.kept -= oldest.bytes.byteLength;
    }
    this.first = this.items.find((item) => item.kind === 'data')?.at ?? this.next;
  }

  resize(size: TtySize): void {
    if (size.cols === this.current.cols && size.rows === this.current.rows) return;
    this.current = { ...size };
    this.items.push({ kind: 'size', at: this.next, size: { ...size } });
  }

  /** What a viewer that has `after` bytes gets; one without, or behind what is kept, gets it all. */
  replay(after?: number): TerminalReplay {
    const isBehind = after === undefined || after < this.first;
    const from = isBehind ? this.first : Math.min(after, this.next);
    let size = this.startSize;
    const items: TerminalReplay['items'] = [];
    for (const item of this.items) {
      if (item.kind === 'size') {
        if (item.at <= from) size = item.size;
        else items.push({ size: { ...item.size } });
        continue;
      }
      if (item.at + item.bytes.byteLength <= from) continue;
      items.push({ data: item.bytes.subarray(Math.max(0, from - item.at)) });
    }
    return {
      from,
      snapshot: isBehind && this.isCut ? SNAPSHOT.slice() : new Uint8Array(0),
      size: { ...size },
      items,
    };
  }
}
