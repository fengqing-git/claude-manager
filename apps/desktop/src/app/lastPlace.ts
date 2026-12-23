// Where the person was as the app closed: an account, and the tab it had on screen. The next start
// goes back there (`ReturnPage`), unless the page went while that place was still opening: what it
// shows may be what ended it.
import type { InstanceId } from '@/ipc/types';

const KEY = 'cm:last-place';

/** How long a place has to stand before the app goes back to it. */
export const SETTLE_MS = 5000;

export interface LastPlace {
  account: InstanceId;
  /** The tab on screen; null when there was none that comes back. */
  tab: string | null;
}

function stored(): Record<string, unknown> {
  try {
    return (JSON.parse(localStorage.getItem(KEY) ?? '{}') ?? {}) as Record<string, unknown>;
  } catch {
    return {};
  }
}

function store(value: LastPlace | { isOpening: true } | null): void {
  try {
    if (value) localStorage.setItem(KEY, JSON.stringify(value));
    else localStorage.removeItem(KEY);
  } catch {
    // Without storage the app opens at every account's page.
  }
}

export function lastPlace(): LastPlace | null {
  const { account, tab } = stored();
  if (typeof account !== 'string' || account === '') return null;
  return { account, tab: typeof tab === 'string' ? tab : null };
}

/** The page went before the last place it opened had settled. */
export function hasLastPlaceFailed(): boolean {
  return stored().isOpening === true;
}

let isHeld = false;
/** The place on screen that has not settled yet. */
let opening: { place: LastPlace; timer: number } | null = null;

/** The place being opened is not gone back to: the window failed to draw. */
export function dropOpeningPlace(): void {
  if (opening) window.clearTimeout(opening.timer);
  opening = null;
}

/** Keeps the place being opened: it has stood long enough, or the page goes on in order. */
export function settleLastPlace(): void {
  const place = opening?.place;
  dropOpeningPlace();
  if (place) store(place);
}

/**
 * As the app quits its tabs go before it does: held, the place stays what it was then. Let go
 * again when the app stays after all.
 */
export function holdLastPlace(hold: boolean): void {
  if (hold) settleLastPlace();
  isHeld = hold;
}

/**
 * The place now on screen, kept once it has settled. Null on a page that is no account's: the next
 * start opens at every account's.
 */
export function keepLastPlace(place: LastPlace | null): void {
  if (isHeld) return;
  dropOpeningPlace();
  store(place && { isOpening: true });
  if (place) opening = { place, timer: window.setTimeout(settleLastPlace, SETTLE_MS) };
}
