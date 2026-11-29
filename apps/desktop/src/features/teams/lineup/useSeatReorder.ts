// Moving a member in its lane's hand-over order by dragging its card: past a few pixels the card
// lifts and follows the pointer, a bar shows where it would land, and letting go keeps the new
// order. Pointer events rather than HTML drag and drop, which the shell's file drops take over
// on Windows. Escape puts it back; a press that never moved stays a click.
import { type PointerEvent, type RefObject, useCallback, useEffect, useRef, useState } from 'react';
import { canAnimate, motionDuration, motionEasing, motionScale } from '@/lib/motion/tokens';

const SLOP_PX = 4;

export interface SeatDrag {
  from: number;
  /** The index it would take in the new order. */
  to: number;
  dx: number;
  dy: number;
  /** Where the bar shows, in the seats' box. */
  bar: { left: number; top: number; height: number } | null;
}

interface Session {
  pointer: number;
  from: number;
  startX: number;
  startY: number;
  /** Where the pointer has carried the card, written on it directly between renders. */
  dx: number;
  dy: number;
  seat: HTMLElement | null;
  rects: DOMRect[];
  box: DOMRect;
  isActive: boolean;
}

/** A card let go where it was: it glides back from under the pointer. */
function settleBack(seat: HTMLElement | null, dx: number, dy: number): void {
  if (!canAnimate(seat) || motionScale() === 0) return;
  const duration = motionDuration('panel');
  const animation = seat.animate(
    [{ transform: `translate(${dx}px, ${dy}px) rotate(-1deg)` }, { transform: 'none' }],
    { duration, easing: motionEasing('ease-out') },
  );
  setTimeout(() => animation.cancel(), duration + 40);
}

/**
 * Where a card dragged from `from` lands with the pointer at (`x`, `y`): before or after the
 * nearest card, by which half of it the pointer is over. Cards may wrap onto several rows.
 */
export function landing(
  rects: readonly Pick<DOMRect, 'left' | 'right' | 'top' | 'bottom'>[],
  from: number,
  x: number,
  y: number,
): { to: number; slot: number; after: boolean } {
  let nearest = from;
  let best = Number.POSITIVE_INFINITY;
  rects.forEach((rect, index) => {
    const cx = (rect.left + rect.right) / 2;
    const cy = (rect.top + rect.bottom) / 2;
    const distance = (cx - x) ** 2 + ((cy - y) * 2) ** 2;
    if (distance < best) {
      best = distance;
      nearest = index;
    }
  });
  const rect = rects[nearest];
  const after = rect ? x > (rect.left + rect.right) / 2 : false;
  const slot = nearest + (after ? 1 : 0);
  // Taken out first, the cards after it move up one.
  const to = slot > from ? slot - 1 : slot;
  return { to, slot, after };
}

export function useSeatReorder({
  box,
  count,
  onMove,
}: {
  box: RefObject<HTMLElement | null>;
  count: number;
  onMove: (from: number, to: number) => void;
}) {
  const [drag, setShown] = useState<SeatDrag | null>(null);
  const shown = useRef<SeatDrag | null>(null);
  const setDrag = useCallback((next: SeatDrag | null) => {
    shown.current = next;
    setShown(next);
  }, []);
  const session = useRef<Session | null>(null);
  /** A drag just ended: the click its release makes opens nothing. */
  const swallowClick = useRef(false);
  const latest = useRef(onMove);
  latest.current = onMove;

  const end = useCallback(
    (commit: boolean) => {
      const current = session.current;
      const last = shown.current;
      session.current = null;
      setDrag(null);
      // The release's own click comes before this; the next press opens as it should.
      if (current?.isActive) {
        window.setTimeout(() => {
          swallowClick.current = false;
        }, 0);
      }
      if (commit && last && current?.isActive && last.to !== last.from) {
        // The new order glides every card into place, this one from under the pointer.
        latest.current(last.from, last.to);
      } else if (current?.isActive) {
        settleBack(current.seat, current.dx, current.dy);
      }
    },
    [setDrag],
  );

  useEffect(() => {
    if (!drag) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        end(false);
      }
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [drag, end]);

  useEffect(() => {
    const move = (event: globalThis.PointerEvent) => {
      const current = session.current;
      if (!current || event.pointerId !== current.pointer) return;
      // The release was lost (outside the window, or to the system): nothing is held any more.
      if (event.buttons === 0) {
        end(false);
        return;
      }
      const dx = event.clientX - current.startX;
      const dy = event.clientY - current.startY;
      if (!current.isActive) {
        if (Math.hypot(dx, dy) < SLOP_PX) return;
        current.isActive = true;
        swallowClick.current = true;
      }
      current.dx = dx;
      current.dy = dy;
      const { to, slot, after } = landing(
        current.rects,
        current.from,
        event.clientX,
        event.clientY,
      );
      const edge = current.rects[Math.min(slot, current.rects.length - 1)];
      const bar =
        edge && to !== current.from
          ? {
              left:
                (after || slot >= current.rects.length ? edge.right + 4 : edge.left - 6) -
                current.box.left,
              top: edge.top - current.box.top,
              height: edge.height,
            }
          : null;
      const last = shown.current;
      // The card follows the pointer every frame; the lane renders only when the landing moves.
      if (last && last.to === to) {
        current.seat?.style.setProperty('--_dx', `${dx}px`);
        current.seat?.style.setProperty('--_dy', `${dy}px`);
        return;
      }
      setDrag({ from: current.from, to, dx, dy, bar });
    };
    const up = (event: globalThis.PointerEvent) => {
      if (session.current && event.pointerId === session.current.pointer) end(true);
    };
    const cancel = (event: globalThis.PointerEvent) => {
      if (session.current && event.pointerId === session.current.pointer) end(false);
    };
    const lost = () => {
      if (session.current) end(false);
    };
    const hidden = () => {
      if (document.visibilityState === 'hidden') lost();
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', cancel);
    window.addEventListener('blur', lost);
    document.addEventListener('visibilitychange', hidden);
    return () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', cancel);
      window.removeEventListener('blur', lost);
      document.removeEventListener('visibilitychange', hidden);
    };
  }, [end, setDrag]);

  const start = (index: number) => (event: PointerEvent<HTMLElement>) => {
    if (event.button !== 0) return;
    swallowClick.current = false;
    if (count < 2 || !box.current) return;
    const seats = [...box.current.querySelectorAll<HTMLElement>('[data-seat]')];
    session.current = {
      pointer: event.pointerId,
      from: index,
      startX: event.clientX,
      startY: event.clientY,
      dx: 0,
      dy: 0,
      seat: seats[index] ?? null,
      rects: seats.map((seat) => seat.getBoundingClientRect()),
      box: box.current.getBoundingClientRect(),
      isActive: false,
    };
  };

  /** Lets the click through unless a drag just ended; true when it may open. */
  const takeClick = () => {
    if (!swallowClick.current) return true;
    swallowClick.current = false;
    return false;
  };

  return { drag, start, takeClick };
}
