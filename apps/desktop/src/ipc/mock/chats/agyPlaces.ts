// How many conversations with Antigravity run at once in the preview: with as many as may all at
// work, waiting for the person or with something left running, what is said in another one waits,
// and goes in its turn as one of them has nothing more to do (`ChatHost.recovery`).
import type { TabChat } from './tabChat';

export interface AgyPlacesDeps {
  /** How many the account may have; null for an agent that has no such number. */
  limitOf(tab: TabChat): number | null;
  all(): Iterable<TabChat>;
  /** The host says that its conversation waits for a place, or no longer. */
  waits(tab: TabChat, isWaiting: boolean): void;
  sendNext(tab: TabChat): void;
}

function isNeeded({ status, tasks }: TabChat): boolean {
  return status.state !== 'idle' || tasks.some(({ state }) => state === 'running');
}

export class AgyPlaces {
  /** Oldest first. */
  private readonly waiting = new Set<TabChat>();

  constructor(private readonly deps: AgyPlacesDeps) {}

  hasPlace(tab: TabChat): boolean {
    const limit = this.deps.limitOf(tab);
    if (limit === null || isNeeded(tab)) return true;
    const others = [...this.deps.all()].filter(
      (one) => one !== tab && !one.isOver && this.isBeside(one, tab) && isNeeded(one),
    );
    return others.length < limit;
  }

  /** `tab` may have something to say now, or nothing any more; the others may have room. */
  settle(tab: TabChat): void {
    const isWaiting = tab.queue.length > 0 && !tab.isOver && !this.hasPlace(tab);
    if (isWaiting && !this.waiting.has(tab)) {
      this.waiting.add(tab);
      this.deps.waits(tab, true);
    }
    for (const one of [...this.waiting]) {
      const isOn = one.queue.length > 0 && !one.isOver;
      if (isOn && !this.hasPlace(one)) continue;
      this.waiting.delete(one);
      this.deps.waits(one, false);
      if (isOn) this.deps.sendNext(one);
    }
  }

  private isBeside(one: TabChat, tab: TabChat): boolean {
    return one.provider === tab.provider && one.chat.instance === tab.chat.instance;
  }
}
