import {
  type HTMLAttributes,
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
  useLayoutEffect,
  useMemo,
  useRef,
} from 'react';

/**
 * How long a card takes no press after it came, or after what it holds came to stand elsewhere:
 * long enough to see what is under the pointer now.
 */
export const QUIET_MS = 600;

export type GuardProps = Pick<
  HTMLAttributes<HTMLElement>,
  'onPointerDownCapture' | 'onMouseDownCapture' | 'onKeyDownCapture' | 'onClickCapture'
>;

/**
 * Keeps presses that came too soon from every button inside, and from the field, which would
 * take the keyboard away from what the person was doing. `stamp` names all that decides what is
 * under the pointer; when it changes, quiet starts over, and lasts `movesFor` longer while things
 * still move. Null: nothing is in sight yet, so nothing can be pressed.
 */
export function useGuard(stamp: string | null, movesFor = 0): GuardProps {
  const until = useRef(Number.POSITIVE_INFINITY);
  const wentDownFine = useRef(true);
  const moves = useRef(movesFor);
  useLayoutEffect(() => {
    moves.current = movesFor;
  });
  useLayoutEffect(() => {
    until.current =
      stamp === null ? Number.POSITIVE_INFINITY : performance.now() + QUIET_MS + moves.current;
  }, [stamp]);
  return useMemo(() => {
    const isFine = () => performance.now() >= until.current;
    return {
      onPointerDownCapture: (event: PointerEvent) => {
        wentDownFine.current = isFine();
        if (!wentDownFine.current) event.stopPropagation();
      },
      onMouseDownCapture: (event: MouseEvent) => {
        // The default is what moves the focus.
        if (!wentDownFine.current) event.preventDefault();
      },
      onKeyDownCapture: (event: KeyboardEvent) => {
        if (event.key !== 'Enter' && event.key !== ' ') return;
        // A key held down since before the button had the focus is no press of it.
        wentDownFine.current = !event.repeat && isFine();
      },
      onClickCapture: (event: MouseEvent) => {
        // Both as it went down and now: the card may have moved under a finger that waits.
        const isAccepted = wentDownFine.current && isFine();
        wentDownFine.current = true;
        if (isAccepted) return;
        event.preventDefault();
        event.stopPropagation();
      },
    };
  }, []);
}
