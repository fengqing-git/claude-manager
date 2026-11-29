/** How far back the pace is measured. */
const WINDOW_MS = 20_000;
/** A stage runs this long before any estimate. */
const SETTLE_MS = 6_000;
/** The pace is measured over at least this much time. */
const SPAN_MS = 4_000;
/** The predicted finish must have held this long before it is first shown. */
const STEADY_MS = 3_000;
/** How far the predictions may wander meanwhile: a share of the time left, or a few seconds. */
const WANDER = 0.2;
const WANDER_MIN_MS = 2_000;

interface Sample {
  at: number;
  done: number;
}

interface Prediction {
  at: number;
  finish: number;
}

/**
 * Estimates the time left in one stage of an archive operation from the bytes it reports.
 * It stays quiet until the predicted finish has held steady for a few seconds, and starts
 * over at every stage, so a first burst or a change of stage never shows a wild number.
 */
export class StageClock {
  private stage: string | null = null;
  private startedAt = 0;
  private samples: Sample[] = [];
  private predictions: Prediction[] = [];
  private settled = false;

  /** Seconds left in `stage`, or `null` while there is no steady pace to go by. */
  update(stage: string, done: number, total: number, now: number): number | null {
    if (stage !== this.stage) {
      this.stage = stage;
      this.startedAt = now;
      this.samples = [];
      this.predictions = [];
      this.settled = false;
    }
    if (total <= 0) return null;
    this.samples.push({ at: now, done });
    while (this.samples.length > 2 && now - (this.samples[1]?.at ?? now) >= WINDOW_MS) {
      this.samples.shift();
    }
    const first = this.samples[0];
    if (!first || now - this.startedAt < SETTLE_MS || now - first.at < SPAN_MS) return null;
    const rate = (done - first.done) / (now - first.at);
    if (rate <= 0) return null;
    const left = Math.max(0, (total - done) / rate);
    if (!this.settled) {
      this.predictions.push({ at: now, finish: now + left });
      this.predictions = this.predictions.filter((prediction) => now - prediction.at <= STEADY_MS);
      const oldest = this.predictions[0];
      if (!oldest || now - oldest.at < STEADY_MS * 0.9) return null;
      const finishes = this.predictions.map((prediction) => prediction.finish);
      const wander = Math.max(...finishes) - Math.min(...finishes);
      if (wander > Math.max(WANDER_MIN_MS, WANDER * left)) return null;
      this.settled = true;
      this.predictions = [];
    }
    return left / 1000;
  }
}
