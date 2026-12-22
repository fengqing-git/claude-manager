import { isPageUnseen, subscribePageSight, UNSEEN } from '@/lib/pageVisibility';
import { onCapsuleShown } from './capsuleShell';

/**
 * Keeps `UNSEEN` on `root` while nobody can see the capsule, so its endless motion waits. The
 * shell's word counts beside the page's own: on Windows a page stays visible in a hidden window.
 * The window never takes the focus, so whether it is in front plays no part.
 */
export function markUnseenCapsule(root: HTMLElement): () => void {
  let isShown = false;
  const mark = () => root.toggleAttribute(UNSEEN, !isShown || isPageUnseen());
  const stopShown = onCapsuleShown((shown) => {
    isShown = shown;
    mark();
  });
  const stopSight = subscribePageSight(mark);
  return () => {
    stopShown();
    stopSight();
  };
}
