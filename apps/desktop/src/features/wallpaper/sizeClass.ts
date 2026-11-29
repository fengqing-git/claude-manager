import { useSyncExternalStore } from 'react';

/**
 * Longest edges, in device pixels, the wallpaper is asked for: the smallest that covers the
 * screen. A few steps, so windows on alike screens share one copy and moving between them
 * rarely loads another; the background service keeps at most the largest.
 */
export const SIZE_CLASSES = [1280, 1920, 2560, 3840, 5120] as const;
const LARGEST = 5120;

export function sizeClassFor(width: number, height: number, scale: number): number {
  const needed = Math.max(width, height) * (Number.isFinite(scale) && scale > 0 ? scale : 1);
  return SIZE_CLASSES.find((edge) => edge >= needed) ?? LARGEST;
}

function current(): number {
  return sizeClassFor(window.screen.width, window.screen.height, window.devicePixelRatio);
}

function subscribe(listener: () => void): () => void {
  // A window moved to another screen resizes; a new scale may come alone.
  const scale = window.matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`);
  window.addEventListener('resize', listener);
  scale.addEventListener('change', listener);
  return () => {
    window.removeEventListener('resize', listener);
    scale.removeEventListener('change', listener);
  };
}

/** The size class of the screen this window is on. */
export function useSizeClass(): number {
  return useSyncExternalStore(subscribe, current, () => 1920);
}
