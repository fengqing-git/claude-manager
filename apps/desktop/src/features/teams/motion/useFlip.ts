// Why this sits beside `lib/motion/useListMotion`: 陣容's member cards are a horizontal row that
// wraps, and a card is dragged by its own transform. The shared helper folds rows' heights and
// measures the rows themselves, which would squash a card and lose where the pointer let it go.
// This one only slides the marked elements, cards and arrows alike, from wherever they were seen
// last — the dragged card from under the pointer — on the same tokens and rules: transform only,
// Web Animations, no movement under reduced motion, and a timer that ends it even if a hidden
// window holds the timeline still.
import { type RefObject, useLayoutEffect, useRef } from 'react';
import { canAnimate, motionDuration, motionEasing, motionScale } from '@/lib/motion/tokens';

type Places = Map<string, { x: number; y: number }>;

const FLIP_ID = 'teams-flip';

/** Where each item marked `data-<name>` inside `box` is, relative to the box, as drawn. */
function measure(box: HTMLElement | null, name: string): Places {
  const places: Places = new Map();
  if (!box) return places;
  const origin = box.getBoundingClientRect();
  for (const item of box.querySelectorAll<HTMLElement>(`[data-${name}]`)) {
    const key = item.getAttribute(`data-${name}`);
    if (!key) continue;
    const rect = item.getBoundingClientRect();
    places.set(key, { x: rect.left - origin.left, y: rect.top - origin.top });
  }
  return places;
}

/** Slides `item` from `dx`, `dy` away back to its place, taking over a slide still running. */
function slide(item: HTMLElement, dx: number, dy: number): void {
  for (const running of item.getAnimations()) {
    if (running.id === FLIP_ID) running.cancel();
  }
  const duration = motionDuration('panel');
  const animation = item.animate(
    [{ transform: `translate(${dx}px, ${dy}px)` }, { transform: 'translate(0px, 0px)' }],
    { duration, easing: motionEasing('ease-out'), id: FLIP_ID },
  );
  setTimeout(() => animation.cancel(), duration + 40);
}

/**
 * When `signature` (the keys in order) changes, every `[data-<name>="<key>"]` item in `box` that
 * was there before glides from where it was drawn to its new place. Items that just joined are
 * left to their own entrance. Nested lists take their own `name`.
 */
export function useFlip(
  box: RefObject<HTMLElement | null>,
  signature: string,
  name = 'flip',
): void {
  const committed = useRef<string | null>(null);
  const before = useRef<Places | null>(null);
  // Read before React changes the DOM: the render that brings a new order still sees the old one,
  // the dragged card included where the pointer holds it.
  if (committed.current !== null && committed.current !== signature && before.current === null) {
    before.current =
      canAnimate(box.current) && motionScale() > 0 ? measure(box.current, name) : null;
  }
  useLayoutEffect(() => {
    const previous = before.current;
    before.current = null;
    committed.current = signature;
    const element = box.current;
    if (!previous || previous.size === 0 || !element) return;
    const now = measure(element, name);
    for (const [key, place] of now) {
      const was = previous.get(key);
      if (!was) continue;
      const dx = was.x - place.x;
      const dy = was.y - place.y;
      if (Math.abs(dx) < 0.5 && Math.abs(dy) < 0.5) continue;
      const item = element.querySelector<HTMLElement>(`[data-${name}="${CSS.escape(key)}"]`);
      if (item) slide(item, dx, dy);
    }
  }, [box, signature, name]);
}
