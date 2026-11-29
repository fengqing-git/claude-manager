// Carrying an account or agent from the dock onto a lane: past a few pixels the chip lifts and
// follows the pointer, the lane under it reads 「放開就加入」, and letting go adds it there.
// Pointer events rather than HTML drag and drop, which the shell's file drops take over on
// Windows; the 「＋」 menu and the chip's own menu do the same from the keyboard.
import { type PointerEvent, useCallback, useEffect, useRef, useState } from 'react';
import type { Candidate } from './lineupModel';

const SLOP_PX = 4;

export interface DockDrag {
  candidate: Candidate;
  /** The pointer when the chip lifted, and where on the chip it took hold. */
  x: number;
  y: number;
  grabX: number;
  grabY: number;
  /** The role id of the lane under the pointer. */
  over: string | null;
}

/** Puts the lifted chip under the pointer, straight on the element: no render per move. */
function place(ghost: HTMLElement | null, x: number, y: number, drag: DockDrag): void {
  ghost?.style.setProperty('--_x', `${x - drag.grabX}px`);
  ghost?.style.setProperty('--_y', `${y - drag.grabY}px`);
}

interface Session {
  pointer: number;
  candidate: Candidate;
  startX: number;
  startY: number;
  grabX: number;
  grabY: number;
  isActive: boolean;
}

/** The lane under a point: the nearest element marked `data-lane-drop`. */
function laneAt(x: number, y: number): string | null {
  const element = document.elementFromPoint(x, y);
  return element?.closest<HTMLElement>('[data-lane-drop]')?.dataset.laneDrop ?? null;
}

export function useDockDrag(onDrop: (role: string, candidate: Candidate) => void) {
  const [drag, setShown] = useState<DockDrag | null>(null);
  const shown = useRef<DockDrag | null>(null);
  const ghost = useRef<HTMLElement | null>(null);
  const session = useRef<Session | null>(null);
  const swallowClick = useRef(false);
  const latest = useRef(onDrop);
  latest.current = onDrop;
  const setDrag = useCallback((next: DockDrag | null) => {
    shown.current = next;
    setShown(next);
  }, []);

  const end = useCallback(
    (commit: boolean) => {
      const current = session.current;
      const last = shown.current;
      session.current = null;
      setDrag(null);
      // The release's own click, if it lands on the chip, comes before this; the next press
      // after a drop on a lane, or after Escape, opens as it should.
      if (current?.isActive) {
        window.setTimeout(() => {
          swallowClick.current = false;
        }, 0);
      }
      if (commit && current?.isActive && last?.over) latest.current(last.over, last.candidate);
    },
    [setDrag],
  );

  useEffect(() => {
    const move = (event: globalThis.PointerEvent) => {
      const current = session.current;
      if (!current || event.pointerId !== current.pointer) return;
      // The release was lost (outside the window, or to the system): nothing is held any more.
      if (event.buttons === 0) {
        end(false);
        return;
      }
      if (!current.isActive) {
        const distance = Math.hypot(event.clientX - current.startX, event.clientY - current.startY);
        if (distance < SLOP_PX) return;
        current.isActive = true;
        swallowClick.current = true;
      }
      const over = laneAt(event.clientX, event.clientY);
      const last = shown.current;
      // The chip follows the pointer every frame; the page renders only when the lane under it
      // changes.
      if (last && last.over === over) {
        place(ghost.current, event.clientX, event.clientY, last);
        return;
      }
      const next: DockDrag = last
        ? { ...last, over }
        : {
            candidate: current.candidate,
            x: event.clientX,
            y: event.clientY,
            grabX: current.grabX,
            grabY: current.grabY,
            over,
          };
      setDrag(next);
      place(ghost.current, event.clientX, event.clientY, next);
    };
    const up = (event: globalThis.PointerEvent) => {
      if (session.current?.pointer === event.pointerId) end(true);
    };
    const cancel = (event: globalThis.PointerEvent) => {
      if (session.current?.pointer === event.pointerId) end(false);
    };
    const key = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && session.current?.isActive) {
        event.preventDefault();
        event.stopPropagation();
        end(false);
      }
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
    window.addEventListener('keydown', key, true);
    window.addEventListener('blur', lost);
    document.addEventListener('visibilitychange', hidden);
    return () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', cancel);
      window.removeEventListener('keydown', key, true);
      window.removeEventListener('blur', lost);
      document.removeEventListener('visibilitychange', hidden);
    };
  }, [end, setDrag]);

  const start = (candidate: Candidate) => (event: PointerEvent<HTMLElement>) => {
    if (event.button !== 0) return;
    swallowClick.current = false;
    const rect = event.currentTarget.getBoundingClientRect();
    session.current = {
      pointer: event.pointerId,
      candidate,
      startX: event.clientX,
      startY: event.clientY,
      grabX: event.clientX - rect.left,
      grabY: event.clientY - rect.top,
      isActive: false,
    };
  };

  /** Lets the click through unless a drag just ended; true when it may open. */
  const takeClick = () => {
    if (!swallowClick.current) return true;
    swallowClick.current = false;
    return false;
  };

  return { drag, ghost, start, takeClick };
}
