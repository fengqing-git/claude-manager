// Where toasts stand while one of them waits for an answer: above the message box, which it would
// otherwise cover, Send and all, for as long as nobody answers. So does one that comes just as the
// person goes on in the box (`leavesBoxFree`).
import { useLayoutEffect, useState } from 'react';

/** The toasts' column at the window's right edge, as Toast.module.css draws it. */
const WIDTH = 380;
const MARGIN = 20;
/** Between the message box and the toasts over it. */
const GAP = 10;
/** What a very tall box leaves them at least: a question, under the title bar. */
const ROOM = 220;

const boxes = new Set<HTMLElement>();
const watchers = new Set<() => void>();

function changed(): void {
  for (const watch of watchers) watch();
}

/** A ref for a message box at the window's foot, or for what holds it and the cards over it. */
export function keepsToastsAbove(box: HTMLElement | null): (() => void) | undefined {
  if (!box) return;
  boxes.add(box);
  changed();
  return () => {
    boxes.delete(box);
    changed();
  };
}

/** Where `box` is once the page or the drawer it is in has slid in: offsets know no transforms. */
function placeOf(box: HTMLElement): { top: number; right: number } {
  const padding = Number.parseFloat(getComputedStyle(box).paddingRight) || 0;
  let top = box.offsetTop;
  let right = box.offsetLeft + box.offsetWidth - padding;
  for (let at = box.offsetParent; at instanceof HTMLElement; at = at.offsetParent) {
    top += at.offsetTop + at.clientTop;
    right += at.offsetLeft + at.clientLeft;
  }
  return { top, right };
}

/** How far up the boxes in the toasts' way reach; 0 when none is in it. */
function reach(): number {
  const start = window.innerWidth - MARGIN - WIDTH - GAP;
  let foot = 0;
  for (const box of boxes) {
    // In a drawer folded away.
    if (box.offsetWidth === 0) continue;
    const { top, right } = placeOf(box);
    if (right > start) foot = Math.max(foot, window.innerHeight - top + GAP);
  }
  return Math.min(foot, Math.max(0, window.innerHeight - ROOM));
}

/**
 * How far from the window's foot toasts leave the message box free, followed as it grows, comes
 * and goes. Known before any toast shows, so the first one appears where it stays.
 */
export function useToastFoot(): number {
  const [foot, setFoot] = useState(0);
  useLayoutEffect(() => {
    if (typeof ResizeObserver !== 'function') return;
    const measure = () => setFoot(reach());
    const sizes = new ResizeObserver(measure);
    const watch = () => {
      sizes.disconnect();
      for (const box of boxes) {
        sizes.observe(box);
        // A box as wide as it gets only moves when the room around it changes.
        if (box.parentElement) sizes.observe(box.parentElement);
      }
      measure();
    };
    watch();
    watchers.add(watch);
    window.addEventListener('resize', measure);
    return () => {
      watchers.delete(watch);
      window.removeEventListener('resize', measure);
      sizes.disconnect();
    };
  }, []);
  return foot;
}
