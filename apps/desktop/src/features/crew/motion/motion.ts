import { canAnimate, motionScale } from '@/lib/motion/tokens';

/** Whether movement may play: an engine that animates, and no request for less motion. */
export function mayMove(): boolean {
  return canAnimate(document.body) && motionScale() > 0;
}
