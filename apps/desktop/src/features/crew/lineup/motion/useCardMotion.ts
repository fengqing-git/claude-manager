// The cards' motion: `lib/motion/useListMotion` folds rows of a vertical list, while these wrap in
// a grid, pass from one group to another and are carried by hand. Cards slide from wherever they
// were drawn last, new ones grow in, and one that left fades where it stood while the others close
// the gap. Transform and opacity only; with less motion, a short fade.
import { type RefObject, useLayoutEffect, useRef } from 'react';
import { canAnimate, motionDuration, motionEasing, motionScale } from '@/lib/motion/tokens';

interface Seen {
  element: HTMLElement;
  left: number;
  top: number;
  width: number;
  height: number;
}

const MOTION_ID = 'crew-card';

export const cardsIn = (box: HTMLElement | null) => [
  ...(box?.querySelectorAll<HTMLElement>('[data-card]') ?? []),
];

function measure(box: HTMLElement | null): Map<string, Seen> {
  const seen = new Map<string, Seen>();
  if (!box) return seen;
  const origin = box.getBoundingClientRect();
  for (const element of cardsIn(box)) {
    const key = element.dataset.card;
    if (!key) continue;
    const { left, top, width, height } = element.getBoundingClientRect();
    seen.set(key, { element, left: left - origin.left, top: top - origin.top, width, height });
  }
  return seen;
}

function play(element: HTMLElement, frames: Keyframe[], duration: number, easing: string) {
  for (const running of element.getAnimations?.() ?? []) {
    if (running.id === MOTION_ID) running.cancel();
  }
  const animation = element.animate(frames, { duration, easing, id: MOTION_ID });
  // A hidden window may hold the timeline still; nothing may stay out of place.
  setTimeout(() => animation.cancel(), duration + 40);
}

function slide(element: HTMLElement, dx: number, dy: number): void {
  play(
    element,
    [{ transform: `translate(${dx}px, ${dy}px)` }, { transform: 'translate(0px, 0px)' }],
    motionDuration('panel'),
    motionEasing('ease-out'),
  );
}

function arrive(element: HTMLElement, scale: number): void {
  play(
    element,
    [
      { opacity: 0, transform: `scale(${1 - 0.06 * scale})` },
      { opacity: 1, transform: 'none' },
    ],
    motionDuration(scale === 0 ? 'fade' : 'panel'),
    motionEasing('ease-out'),
  );
}

/** The card fades where it stood, as a picture of itself that nothing can reach. */
function leave(box: HTMLElement, seen: Seen, scale: number): void {
  const ghost = seen.element.cloneNode(true) as HTMLElement;
  ghost.removeAttribute('data-card');
  ghost.inert = true;
  ghost.setAttribute('aria-hidden', 'true');
  Object.assign(ghost.style, {
    position: 'absolute',
    left: `${seen.left}px`,
    top: `${seen.top}px`,
    width: `${seen.width}px`,
    height: `${seen.height}px`,
    margin: '0',
    transform: 'none',
    pointerEvents: 'none',
    zIndex: '0',
  });
  box.append(ghost);
  const duration = motionDuration(scale === 0 ? 'fade' : 'short');
  ghost.animate(
    [
      { opacity: 1, transform: 'none' },
      { opacity: 0, transform: `scale(${1 - 0.06 * scale})` },
    ],
    { duration, easing: motionEasing('ease-in'), fill: 'forwards' },
  );
  setTimeout(() => ghost.remove(), duration);
}

/**
 * Moves the `[data-card]` elements in `box` (positioned) when `signature`, their keys in order,
 * changes. A new `scope` (another project) simply shows. `carried` is the card in hand: the drag
 * moves that one.
 */
export function useCardMotion(
  box: RefObject<HTMLElement | null>,
  scope: string,
  signature: string,
  carried: RefObject<string | null>,
): void {
  const committed = useRef<{ scope: string; signature: string } | null>(null);
  const before = useRef<Map<string, Seen> | null>(null);
  const was = committed.current;
  // Read before React changes the page: this render still sees the old order.
  if (was && was.scope === scope && was.signature !== signature && before.current === null) {
    before.current = canAnimate(box.current) ? measure(box.current) : null;
  }
  useLayoutEffect(() => {
    const seen = before.current;
    before.current = null;
    committed.current = { scope, signature };
    const element = box.current;
    if (!seen || !element) return;
    const scale = motionScale();
    const now = measure(element);
    for (const [key, place] of now) {
      if (key === carried.current) continue;
      const old = seen.get(key);
      if (!old) {
        arrive(place.element, scale);
        continue;
      }
      const dx = old.left - place.left;
      const dy = old.top - place.top;
      if (scale > 0 && (Math.abs(dx) >= 0.5 || Math.abs(dy) >= 0.5)) slide(place.element, dx, dy);
    }
    for (const [key, old] of seen) if (!now.has(key)) leave(element, old, scale);
  }, [box, scope, signature, carried]);
}
