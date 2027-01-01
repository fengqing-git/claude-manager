import { type RefObject, useEffect } from 'react';
import { motionDuration, motionScale } from '@/lib/motion/tokens';

/**
 * Brings what unfolds under a row into sight once it has its whole height: all of it, or from its
 * beginning where it is taller than what it lies in.
 */
export function useUnfoldedInSight(panel: RefObject<HTMLElement | null>): void {
  useEffect(() => {
    const behavior = motionScale() === 0 ? 'auto' : 'smooth';
    const timer = setTimeout(
      () => panel.current?.scrollIntoView?.({ block: 'nearest', behavior }),
      motionDuration('short') + 20,
    );
    return () => clearTimeout(timer);
  }, [panel]);
}
