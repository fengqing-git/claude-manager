// Where the person was as the app closed: an account, and the tab it had on screen. The next start
// goes back there (`ReturnPage`).
import type { InstanceId } from '@/ipc/types';

const KEY = 'cm:last-place';

export interface LastPlace {
  account: InstanceId;
  /** The tab on screen; null when there was none that comes back. */
  tab: string | null;
}

export function lastPlace(): LastPlace | null {
  try {
    const stored = JSON.parse(localStorage.getItem(KEY) ?? '{}') as Record<string, unknown>;
    const { account, tab } = stored;
    if (typeof account !== 'string' || account === '') return null;
    return { account, tab: typeof tab === 'string' ? tab : null };
  } catch {
    return null;
  }
}

let isHeld = false;

/**
 * As the app quits its tabs go before it does: held, the place stays what it was then. Let go
 * again when the app stays after all.
 */
export function holdLastPlace(hold: boolean): void {
  isHeld = hold;
}

/** Null on a page that is no account's: the next start opens at every account's. */
export function keepLastPlace(place: LastPlace | null): void {
  if (isHeld) return;
  try {
    if (place) localStorage.setItem(KEY, JSON.stringify(place));
    else localStorage.removeItem(KEY);
  } catch {
    // Without storage the app opens at every account's page.
  }
}
