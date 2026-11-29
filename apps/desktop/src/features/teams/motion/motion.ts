// What the page's script-driven motion (FLIP moves, a sheet's settling) needs to know: whether
// this engine animates elements at all (jsdom does not), whether the person asked for less
// motion, and the shared timings in milliseconds. CSS keyframes carry everything else.

/** The shared timings' values before ui/tokens.css names them (micro, short, panel). */
const FALLBACK_MS = { fast: 100, base: 180, slow: 260 } as const;

export type MotionLength = keyof typeof FALLBACK_MS;

/** The soft entrance curve, for Web Animations, which cannot read a custom property. */
export const EASE_ENTER = 'cubic-bezier(0.16, 1, 0.3, 1)';
export const EASE_STANDARD = 'cubic-bezier(0.2, 0, 0, 1)';

export function canAnimate(): boolean {
  return typeof Element !== 'undefined' && typeof Element.prototype.animate === 'function';
}

export function prefersLessMotion(): boolean {
  return window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false;
}

/** Whether movement may play: an engine that animates, and no request for less motion. */
export function mayMove(): boolean {
  return canAnimate() && !prefersLessMotion();
}

/** A shared timing in milliseconds, as the stylesheet sets it now. */
export function motionMs(length: MotionLength): number {
  const fallback = FALLBACK_MS[length];
  if (typeof document === 'undefined') return fallback;
  const raw = getComputedStyle(document.documentElement)
    .getPropertyValue(`--motion-${length}`)
    .trim();
  if (raw === '') return fallback;
  const value = Number.parseFloat(raw);
  if (!Number.isFinite(value)) return fallback;
  return raw.endsWith('ms') ? value : raw.endsWith('s') ? value * 1000 : fallback;
}
