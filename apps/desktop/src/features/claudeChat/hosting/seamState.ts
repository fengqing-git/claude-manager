// The seam the tab side installed, if it has: see `hostSeam.ts`. Kept apart so that the bridge
// and the record can read it without importing what installing it starts.
import type { HostSeam } from '../hostSeam';

let installed: HostSeam | null = null;

export function currentSeam(): HostSeam | null {
  return installed;
}

export function setSeam(seam: HostSeam | null): void {
  installed = seam;
}

/** The host that holds the tab's programs; null with no seam, or while the tab has none. */
export function heldHostOf(tabId: string): string | null {
  return installed?.hostOf(tabId) ?? null;
}
