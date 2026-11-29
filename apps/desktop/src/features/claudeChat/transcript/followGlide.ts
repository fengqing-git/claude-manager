// Following the end of a transcript without jumps. The view still goes to the end at once, so
// where it stands (and whether it follows) never changes; only the content is drawn the distance
// below its new place and eases up into it, as a transform, on the Web Animations API. The
// column's children move, not the column: it clips them top and bottom (ChatTranscript.module.css),
// so the drawn-lower content never adds room to scroll into.
import { canAnimate, motionDuration, motionScale } from '@/lib/motion/tokens';

const GLIDE = 'cm-follow-glide';

/** The last item of the log, where it sat in the content: the end as it was last shown. */
export interface EndMark {
  item: Element;
  top: number;
}

/** The log's last item: the deepest `data-item-id`, or its last row. */
export function lastItemOf(log: HTMLElement): Element | null {
  const items = log.querySelectorAll('[data-item-id]');
  return items[items.length - 1] ?? log.lastElementChild;
}

/**
 * Where `item` sits in the scrolled content: the log's own place plus the item's place in the
 * log, both measured so a glide moving the log changes neither.
 */
export function contentTop(log: HTMLElement, item: Element): number {
  return log.offsetTop + item.getBoundingClientRect().top - log.getBoundingClientRect().top;
}

export interface FollowStep {
  /** How far the view went down to reach the end. */
  moved: number;
  /** How far the end last shown moved down in the content since; null once it is gone. */
  shift: number | null;
  /** The view changed height, so the end moved because the box did. */
  isResize: boolean;
}

/**
 * How much of a move to the end is content that arrived below what was last shown, to glide.
 * Rows above that grew (an image loading higher up), the view resizing, or an end that can't be
 * found again jump straight to the end as before: nothing new came in at the bottom.
 */
export function arrivedBelow({ moved, shift, isResize }: FollowStep): number {
  if (isResize || shift === null) return 0;
  return Math.max(0, moved - Math.max(0, shift));
}
/**
 * Under way at once but without the motion tokens' sharp start: a glide taken up mid-way keeps
 * about the speed it had, so text streaming in moves at an even pace.
 */
const FOLLOW_EASING = 'cubic-bezier(0.25, 0.4, 0.3, 1)';

function partsOf(column: Element): HTMLElement[] {
  return [...column.children].filter((child) => canAnimate(child));
}

function glidesOf(part: HTMLElement): Animation[] {
  return part.getAnimations().filter((animation) => animation.id === GLIDE);
}

/** How far below its place the content is drawn right now, while a glide is under way. */
function offsetOf(parts: readonly HTMLElement[]): number {
  const moving = parts.find((part) =>
    glidesOf(part).some((animation) => animation.playState === 'running'),
  );
  if (!moving) return 0;
  const { transform } = getComputedStyle(moving);
  if (!transform || transform === 'none') return 0;
  return new DOMMatrixReadOnly(transform).m42;
}

/** Puts the content in its place at once: the person took the scrolling over. */
export function stopGlide(column: Element | null): void {
  if (!column) return;
  for (const part of partsOf(column)) for (const animation of glidesOf(part)) animation.cancel();
}

/**
 * The view just went `distance` pixels further down at once. The content starts that far below
 * its place (or the most `cap` allows) and eases into it. One already under way is taken up,
 * not queued behind: streamed text keeps the end in sight. Reduced motion leaves the jump.
 */
export function glideDown(column: Element | null, distance: number, cap: number): void {
  if (!column || distance < 1 || motionScale() === 0) return;
  const parts = partsOf(column);
  if (parts.length === 0) return;
  const from = Math.min(offsetOf(parts) + distance, cap);
  stopGlide(column);
  const duration = motionDuration('short');
  const animations = parts.map((part) =>
    part.animate([{ transform: `translateY(${from}px)` }, { transform: 'translateY(0px)' }], {
      duration,
      easing: FOLLOW_EASING,
      id: GLIDE,
    }),
  );
  // A hidden window may hold the timeline still; the content must not stay out of place.
  setTimeout(() => {
    for (const animation of animations) animation.cancel();
  }, duration + 40);
}
