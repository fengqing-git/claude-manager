/** What the page measured of a frame it answered, in microseconds. */
export interface FrameTiming {
  /** From the frame reaching the page to the answer: unpacking and uploading it. */
  work: number;
  /**
   * From the answer to the surface's previous frame until the page drew that frame; null when
   * this frame replaced it before it was drawn (or there was none).
   */
  paint: number | null;
  /** The serial of that previous frame, so the shell pairs the paint even if answers cross. */
  paintSerial: number | null;
}

/**
 * Times frames through the page for the shell's smoothness statistics: how long each took to
 * take in, and how long it then waited for the animation frame that drew it. Only times, never
 * pixels; a few map entries per window.
 */
export class FrameClock {
  /** Each surface's last answered frame: when, and how long until it was drawn. */
  private readonly answered = new Map<
    number,
    { serial: number; at: number; paint: number | null }
  >();
  private lastDraw = Number.NEGATIVE_INFINITY;

  constructor(private readonly now: () => number = () => performance.now()) {}

  /** A frame reached the page; pass the result to `answer`. */
  start(): number {
    return this.now();
  }

  answer(id: number, serial: number, started: number): FrameTiming {
    const now = this.now();
    const previous = this.answered.get(id);
    // A hidden page draws the moment the pixels are in, before the answer.
    const isDrawn = this.lastDraw >= started;
    this.answered.set(id, { serial, at: now, paint: isDrawn ? 0 : null });
    return {
      work: micros(now - started),
      paint: previous?.paint ?? null,
      paintSerial: previous?.serial ?? null,
    };
  }

  /** The canvas was drawn: every answered frame not drawn yet is on it now. */
  drew(): void {
    const now = this.now();
    this.lastDraw = now;
    for (const entry of this.answered.values()) {
      if (entry.paint === null) entry.paint = micros(now - entry.at);
    }
  }

  forget(id: number): void {
    this.answered.delete(id);
  }
}

function micros(milliseconds: number): number {
  return Math.max(0, Math.round(milliseconds * 1000));
}
