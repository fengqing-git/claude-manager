// The motion tokens (ui/tokens.css) as numbers and strings for the Web Animations API, read at
// the moment of animating so reduced motion is followed as soon as it changes.

type Duration = 'micro' | 'short' | 'panel' | 'long' | 'fade';
type Easing = 'ease' | 'ease-out' | 'ease-in';

const DURATIONS: Record<Duration, number> = {
  micro: 100,
  short: 180,
  panel: 260,
  long: 380,
  fade: 100,
};

const EASINGS: Record<Easing, string> = {
  ease: 'cubic-bezier(0.2, 0, 0, 1)',
  'ease-out': 'cubic-bezier(0.16, 1, 0.3, 1)',
  'ease-in': 'cubic-bezier(0.4, 0, 1, 1)',
};

function token(name: string): string {
  if (typeof document === 'undefined') return '';
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
}

/** `--duration-<name>` in milliseconds: 0 for most of them under reduced motion. */
export function motionDuration(name: Duration): number {
  const value = token(`--duration-${name}`);
  const amount = Number.parseFloat(value);
  if (!Number.isFinite(amount)) return DURATIONS[name];
  return value.endsWith('ms') ? amount : value.endsWith('s') ? amount * 1000 : amount;
}

/** `--ease`, `--ease-out` or `--ease-in`, as the Web Animations API takes it. */
export function motionEasing(name: Easing): string {
  return token(`--${name}`) || EASINGS[name];
}

/** `--motion-scale`: every distance is multiplied by it; reduced motion makes it 0. */
export function motionScale(): number {
  const value = Number.parseFloat(token('--motion-scale'));
  return Number.isFinite(value) ? value : 1;
}

/** Elements can be animated here; jsdom and very old engines can't. */
export function canAnimate(element: Element | null): element is HTMLElement {
  return element instanceof HTMLElement && typeof element.animate === 'function';
}
