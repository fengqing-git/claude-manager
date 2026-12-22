import { type RefObject, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { canAnimate, motionDuration, motionEasing, motionScale } from '@/lib/motion/tokens';
import type { Slot } from '../model/pile';

/** As long as a card takes to its new place; the tokens' `panel`, for the timers beside it. */
export const MOVE_MS = 260;
/** Leaving goes quicker than coming. */
export const LEAVE_MS = 200;
export const ARRIVE_MS = 400;

type Stand = Pick<Slot, 'y' | 'height'>;

/** Where a card stands on screen now, halfway to somewhere or at rest. */
function standOf(element: HTMLElement, before: Stand, running: Animation | null): Stand {
  if (running?.playState !== 'running') return before;
  const style = getComputedStyle(element);
  const y = -new DOMMatrixReadOnly(style.transform).m42;
  const height = Number.parseFloat(style.height);
  return Number.isFinite(y) && Number.isFinite(height) ? { y, height } : before;
}

/**
 * Takes a card from where it stood to where it stands now. The page's own animation, not a
 * transition: React may put the element elsewhere among the others at the same time, which would
 * end a transition halfway. `glides` is false for what follows typing, letter by letter.
 */
export function useGlide(
  element: RefObject<HTMLElement | null>,
  { y, height }: Stand,
  glides: boolean,
): void {
  const last = useRef<Stand | null>(null);
  const running = useRef<Animation | null>(null);
  const isGliding = useRef(glides);
  isGliding.current = glides;
  useLayoutEffect(() => {
    const node = element.current;
    const before = last.current;
    last.current = { y, height };
    if (!before || !canAnimate(node) || (before.y === y && before.height === height)) return;
    const from = standOf(node, before, running.current);
    running.current?.cancel();
    running.current = null;
    if (!isGliding.current || motionScale() === 0) return;
    const frame = (stand: Stand): Keyframe => ({
      transform: `translateY(${-stand.y}px)`,
      height: `${stand.height}px`,
    });
    running.current = node.animate([frame(from), frame({ y, height })], {
      duration: motionDuration('panel'),
      easing: motionEasing('ease'),
    });
  }, [element, y, height]);
}

/** True for `ms` longer than `isOn`, so what goes can be seen going. */
export function useLingering(isOn: boolean, ms: number): boolean {
  const [isLate, setLate] = useState(isOn);
  if (isOn && !isLate) setLate(true);
  useEffect(() => {
    if (isOn || !isLate) return;
    const timer = window.setTimeout(() => setLate(false), ms);
    return () => window.clearTimeout(timer);
  }, [isOn, isLate, ms]);
  return isOn || isLate;
}

/** True from when `key` changes until things have come to rest. */
export function useMoving(key: string, ms: number): boolean {
  const [rest, setRest] = useState(key);
  useEffect(() => {
    if (key === rest) return;
    const timer = window.setTimeout(() => setRest(key), ms);
    return () => window.clearTimeout(timer);
  }, [key, rest, ms]);
  return key !== rest;
}

/**
 * Those of `items` that just went, for as long as they take to leave. They are told apart while
 * rendering, so the element on its way out is the one that was there.
 */
export function useLeaving<Item extends { id: string }>(
  items: readonly Item[],
  ms: number,
): readonly Item[] {
  const [seen, setSeen] = useState<{ items: readonly Item[]; leaving: readonly Item[] }>({
    items,
    leaving: [],
  });
  let { leaving } = seen;
  if (seen.items !== items) {
    const present = new Set(items.map((item) => item.id));
    const left = seen.items.filter((item) => !present.has(item.id));
    const still = seen.leaving.filter(
      (item) => !present.has(item.id) && !left.some((each) => each.id === item.id),
    );
    leaving =
      still.length + left.length === 0 && seen.leaving.length === 0
        ? seen.leaving
        : [...still, ...left];
    setSeen({ items, leaving });
  }
  useEffect(() => {
    if (leaving.length === 0) return;
    const timer = window.setTimeout(() => {
      const gone = new Set(leaving);
      setSeen((now) => ({ ...now, leaving: now.leaving.filter((item) => !gone.has(item)) }));
    }, ms);
    return () => window.clearTimeout(timer);
  }, [leaving, ms]);
  return leaving;
}
