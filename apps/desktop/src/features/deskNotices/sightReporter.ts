import type { SetDeskSight } from '@/ipc/types';
import { type OnScreen, sightOf } from './sight';

/** Tabs or goals gone through quickly are told as the one they end on. */
export const SETTLE_MS = 250;

/**
 * Tells the daemon what a window shows, once it changed: a moment later, but at once when the
 * window is no longer the one in front, as from then on everything may get a card. One call at a
 * time, so that an older one never lands last.
 */
export class SightReporter {
  private sight: SetDeskSight;
  /** `sight` as text, which compares by value; `told` is the one the daemon heard last. */
  private wanted: string;
  /** Null when the daemon knows nothing of the window: it forgets as the connection ends. */
  private told: string | null = null;
  private isConnected = false;
  private isTelling = false;
  private timer: ReturnType<typeof setTimeout> | null = null;

  constructor(
    private readonly window: string,
    private readonly tell: (sight: SetDeskSight) => Promise<unknown>,
  ) {
    this.sight = sightOf(window, null);
    this.wanted = JSON.stringify(this.sight);
  }

  /** What is on screen by now; null while the window is not in front. */
  show(shown: OnScreen | null): void {
    const sight = sightOf(this.window, shown);
    const wanted = JSON.stringify(sight);
    if (wanted === this.wanted) return;
    this.sight = sight;
    this.wanted = wanted;
    this.stopTimer();
    if (shown) this.timer = setTimeout(() => this.flush(), SETTLE_MS);
    else this.flush();
  }

  /** The daemon is there, or there again: it is told anew. */
  connected(): void {
    this.isConnected = true;
    this.told = null;
    this.flush();
  }

  disconnected(): void {
    this.isConnected = false;
  }

  private stopTimer(): void {
    if (this.timer !== null) clearTimeout(this.timer);
    this.timer = null;
  }

  private flush(): void {
    this.stopTimer();
    if (!this.isConnected || this.isTelling || this.wanted === this.told) return;
    this.told = this.wanted;
    this.isTelling = true;
    // Refused or lost, it costs a card too many at most: the next change is told all the same.
    const end = () => {
      this.isTelling = false;
      if (this.timer === null) this.flush();
    };
    this.tell(this.sight).then(end, end);
  }
}
