import { type RefObject, useEffect, useLayoutEffect, useRef } from 'react';
import { canAnimate, motionDuration, motionEasing, motionScale } from '@/lib/motion/tokens';

/**
 * Eases an element from the height it had to the one it has whenever `shape` changes, so a card
 * that swaps what it holds grows or shrinks rather than jumping (and, centered, stays centered
 * all the way). Other changes of height are left to whatever made them.
 */
export function useHeightMorph(ref: RefObject<HTMLElement | null>, shape: string) {
  const height = useRef<number | null>(null);
  const running = useRef<Animation | null>(null);

  useEffect(() => {
    const element = ref.current;
    if (!element || typeof ResizeObserver === 'undefined') return;
    height.current = element.getBoundingClientRect().height;
    const observer = new ResizeObserver(() => {
      if (!running.current) height.current = element.getBoundingClientRect().height;
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [ref]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: only a new shape morphs.
  useLayoutEffect(() => {
    const element = ref.current;
    if (!canAnimate(element)) return;
    // Mid-morph, it leaves from where it is now.
    const from = running.current ? element.getBoundingClientRect().height : height.current;
    running.current?.cancel();
    running.current = null;
    const to = element.getBoundingClientRect().height;
    height.current = to;
    if (from === null || Math.abs(from - to) < 1 || motionScale() === 0) return;
    const duration = motionDuration('panel');
    const animation = element.animate(
      [
        { height: `${from}px`, overflow: 'hidden' },
        { height: `${to}px`, overflow: 'hidden' },
      ],
      { duration, easing: motionEasing('ease-out') },
    );
    running.current = animation;
    const settle = () => {
      window.clearTimeout(deadline);
      if (running.current !== animation) return;
      running.current = null;
      height.current = element.getBoundingClientRect().height;
    };
    // A window behind the browser may hold the timeline still; the card must not stay clipped.
    const deadline = window.setTimeout(() => animation.cancel(), duration + 60);
    animation.addEventListener('finish', settle);
    animation.addEventListener('cancel', settle);
  }, [shape]);

  useEffect(() => () => running.current?.cancel(), []);
}
