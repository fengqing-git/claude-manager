// Putting a card elsewhere in its group by hand: past a few pixels it lifts and follows the
// pointer, and the others make room as it passes. Pointer events rather than HTML drag and drop,
// which the shell's file drops take over on Windows. Escape puts it back; a press that never moved
// stays a click.
import {
  type PointerEvent,
  type RefObject,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';
import { canAnimate, motionDuration, motionEasing, motionScale } from '@/lib/motion/tokens';

const SLOP_PX = 5;
/** This near the scroller's ends it scrolls along. */
const EDGE_PX = 56;
const EDGE_STEP_PX = 9;

export interface CardDrag {
  /** The card in hand. */
  card: string;
  /** Its group's cards as they would be. */
  order: readonly string[];
}

interface Point {
  x: number;
  y: number;
}

interface Session {
  pointer: number;
  card: string;
  element: HTMLElement;
  scroller: HTMLElement | null;
  start: Point;
  startScroll: number;
  last: Point;
  home: Point;
  /** The middle of each place in the group, as laid out when it was picked up. */
  slots: Point[];
  size: { width: number; height: number };
  order: string[];
  isActive: boolean;
  frame: number;
}

const placeOf = (element: HTMLElement): Point => ({
  x: element.offsetLeft,
  y: element.offsetTop,
});

/** The place nearest to `at`. */
export function nearestSlot(slots: readonly Point[], at: Point): number {
  let nearest = 0;
  let best = Number.POSITIVE_INFINITY;
  slots.forEach((slot, index) => {
    const distance = (slot.x - at.x) ** 2 + (slot.y - at.y) ** 2;
    if (distance < best) {
      best = distance;
      nearest = index;
    }
  });
  return nearest;
}

/** `order` with `card` at `index`. */
export function placed(order: readonly string[], card: string, index: number): string[] {
  const rest = order.filter((each) => each !== card);
  return rest.toSpliced(index, 0, card);
}

export function useCardDrag({
  onMove,
}: {
  /** The card now comes before `before`, or last. */
  onMove: (card: string, before: string | undefined) => void;
}) {
  const [drag, setDrag] = useState<CardDrag | null>(null);
  const session = useRef<Session | null>(null);
  /** The card the drag moves; the others' motion leaves it alone. */
  const carried = useRef<string | null>(null);
  /** A drag just ended: the click its release makes opens nothing. */
  const swallowClick = useRef(false);
  const latest = useRef(onMove);
  latest.current = onMove;

  const wanted = useCallback((current: Session): Point => {
    const scrolled = (current.scroller?.scrollTop ?? 0) - current.startScroll;
    return {
      x: current.home.x + current.last.x - current.start.x,
      y: current.home.y + current.last.y - current.start.y + scrolled,
    };
  }, []);

  /** Holds the card under the pointer, wherever its place is laid out now. */
  const hold = useCallback(
    (current: Session) => {
      const at = wanted(current);
      const place = placeOf(current.element);
      current.element.style.transform = `translate(${at.x - place.x}px, ${at.y - place.y}px)`;
    },
    [wanted],
  );

  const end = useCallback((commit: boolean) => {
    const current = session.current;
    session.current = null;
    if (!current?.isActive) return;
    cancelAnimationFrame(current.frame);
    window.setTimeout(() => {
      swallowClick.current = false;
    }, 0);
    const { element, card, order } = current;
    const from = element.getBoundingClientRect();
    element.style.transform = '';
    setDrag(null);
    if (commit) {
      latest.current(card, order[order.indexOf(card) + 1]);
    }
    // Once the new order is laid out, it glides from under the pointer to its place.
    requestAnimationFrame(() => {
      carried.current = null;
      if (!element.isConnected || !canAnimate(element) || motionScale() === 0) return;
      const to = element.getBoundingClientRect();
      const animation = element.animate(
        [
          { transform: `translate(${from.left - to.left}px, ${from.top - to.top}px)` },
          { transform: 'none' },
        ],
        { duration: motionDuration('panel'), easing: motionEasing('ease-out') },
      );
      setTimeout(() => animation.cancel(), motionDuration('panel') + 40);
    });
  }, []);

  // The others moved aside: its own place moved too, so it is held again before this is drawn.
  useLayoutEffect(() => {
    const current = session.current;
    if (drag && current?.isActive) hold(current);
  }, [drag, hold]);

  useEffect(() => {
    if (!drag) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return;
      event.preventDefault();
      event.stopPropagation();
      end(false);
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [drag, end]);

  useEffect(() => {
    const follow = (current: Session) => {
      hold(current);
      const at = wanted(current);
      const index = nearestSlot(current.slots, {
        x: at.x + current.size.width / 2,
        y: at.y + current.size.height / 2,
      });
      if (current.order.indexOf(current.card) === index) return;
      current.order = placed(current.order, current.card, index);
      setDrag({ card: current.card, order: current.order });
    };
    const scroll = () => {
      const current = session.current;
      if (!current?.isActive) return;
      const box = current.scroller?.getBoundingClientRect();
      if (box && current.scroller) {
        const step =
          current.last.y < box.top + EDGE_PX
            ? -EDGE_STEP_PX
            : current.last.y > box.bottom - EDGE_PX
              ? EDGE_STEP_PX
              : 0;
        const top = current.scroller.scrollTop;
        if (step !== 0) current.scroller.scrollTop = top + step;
        if (current.scroller.scrollTop !== top) follow(current);
      }
      current.frame = requestAnimationFrame(scroll);
    };
    const move = (event: globalThis.PointerEvent) => {
      const current = session.current;
      if (!current || event.pointerId !== current.pointer) return;
      // The release was lost (outside the window, or to the system): nothing is held any more.
      if (event.buttons === 0) {
        end(false);
        return;
      }
      current.last = { x: event.clientX, y: event.clientY };
      if (!current.isActive) {
        const distance = Math.hypot(
          event.clientX - current.start.x,
          event.clientY - current.start.y,
        );
        if (distance < SLOP_PX) return;
        current.isActive = true;
        swallowClick.current = true;
        carried.current = current.card;
        setDrag({ card: current.card, order: current.order });
        current.frame = requestAnimationFrame(scroll);
      }
      follow(current);
    };
    const finish = (commit: boolean) => (event: globalThis.PointerEvent) => {
      if (session.current && event.pointerId === session.current.pointer) end(commit);
    };
    const up = finish(true);
    const cancel = finish(false);
    const lost = () => end(false);
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', cancel);
    window.addEventListener('blur', lost);
    return () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', cancel);
      window.removeEventListener('blur', lost);
    };
  }, [end, hold, wanted]);

  const start = useCallback((card: string, event: PointerEvent<HTMLElement>) => {
    if (event.button !== 0) return;
    swallowClick.current = false;
    const element = event.currentTarget;
    const group = element.parentElement;
    const cards = group
      ? ([...group.children].filter(
          (each) => each instanceof HTMLElement && each.dataset.card !== undefined,
        ) as HTMLElement[])
      : [];
    if (cards.length < 2) return;
    const scroller = element.closest<HTMLElement>('[data-lineup-scroll]');
    session.current = {
      pointer: event.pointerId,
      card,
      element,
      scroller,
      start: { x: event.clientX, y: event.clientY },
      startScroll: scroller?.scrollTop ?? 0,
      last: { x: event.clientX, y: event.clientY },
      home: placeOf(element),
      slots: cards.map((each) => ({
        x: each.offsetLeft + each.offsetWidth / 2,
        y: each.offsetTop + each.offsetHeight / 2,
      })),
      size: { width: element.offsetWidth, height: element.offsetHeight },
      order: cards.map((each) => each.dataset.card ?? ''),
      isActive: false,
      frame: 0,
    };
  }, []);

  /** Lets the click through unless a drag just ended. */
  const takesClick = useCallback(() => {
    if (!swallowClick.current) return true;
    swallowClick.current = false;
    return false;
  }, []);

  return { drag, start, takesClick, carried: carried as RefObject<string | null> };
}
