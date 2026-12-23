import { isPageInactive, subscribePageSight } from './pageVisibility';

const PRESSES = ['pointerdown', 'wheel', 'keydown'] as const;
const LISTENING = { capture: true, passive: true } as const;

/**
 * Calls `onThere` once, at the first sign from now on that somebody is at the window: it comes to
 * the front, or a key or the pointer is used while it is there. Answers how to stop waiting.
 */
export function onSomebodyThere(onThere: () => void): () => void {
  let last: { x: number; y: number } | null = null;
  const look = () => {
    if (isPageInactive()) return;
    stop();
    onThere();
  };
  // What moves under a pointer that lies still is told as a move of the pointer too.
  const move = ({ screenX: x, screenY: y }: PointerEvent) => {
    const from = last;
    last = { x, y };
    if (from && (from.x !== x || from.y !== y)) look();
  };
  const unsubscribe = subscribePageSight(look);
  for (const press of PRESSES) window.addEventListener(press, look, LISTENING);
  window.addEventListener('pointermove', move, LISTENING);
  const stop = () => {
    unsubscribe();
    for (const press of PRESSES) window.removeEventListener(press, look, LISTENING);
    window.removeEventListener('pointermove', move, LISTENING);
  };
  return stop;
}
