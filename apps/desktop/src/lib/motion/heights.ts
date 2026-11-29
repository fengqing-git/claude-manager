import { motionDuration, motionEasing, motionScale } from './tokens';

/** Marks the animations these helpers start, so a later one can take over from them. */
export const MOTION_ID = 'cm-list-motion';

/**
 * The keyframes that fold a block to nothing: its height and padding, so whatever follows moves
 * up with it instead of jumping when it goes. Margins stay, as a `Collapse` uses one to take in
 * its parent's gap.
 */
export function foldedFrames(element: HTMLElement): [Keyframe, Keyframe] {
  const style = getComputedStyle(element);
  const open: Keyframe = {
    height: `${element.getBoundingClientRect().height}px`,
    minHeight: '0px',
    paddingTop: style.paddingTop,
    paddingBottom: style.paddingBottom,
  };
  const folded: Keyframe = {
    height: '0px',
    minHeight: '0px',
    paddingTop: '0px',
    paddingBottom: '0px',
  };
  return [open, folded];
}

/** Stops what these helpers had running on an element, leaving it where it is now. */
export function cancelMotion(element: HTMLElement): void {
  if (typeof element.getAnimations !== 'function') return;
  for (const animation of element.getAnimations()) {
    if (animation.id === MOTION_ID) animation.cancel();
  }
}

export interface Unfold {
  /** Ends the animation at once (a hidden window may hold the timeline still). */
  finish(): void;
}

/** The opening under way on each block, so a fold that overtakes it can end it first. */
const unfolding = new WeakMap<HTMLElement, Unfold>();

/**
 * Opens a block from nothing to its own height while it fades in. The block keeps its natural
 * height in the layout; only the animation holds it small, so nothing is left behind if the
 * timeline never runs. `frames` are its `foldedFrames`, when they were measured with others.
 */
export function unfold(element: HTMLElement, frames?: [Keyframe, Keyframe]): Unfold {
  unfolding.get(element)?.finish();
  const [open, folded] = frames ?? foldedFrames(element);
  const overflow = element.style.overflow;
  element.style.overflow = 'hidden';
  const size = element.animate([folded, open], {
    duration: motionDuration('short'),
    easing: motionEasing('ease-out'),
    id: MOTION_ID,
  });
  const fade = element.animate([{ opacity: 0 }, { opacity: 1 }], {
    duration: motionDuration('panel'),
    easing: motionEasing('ease-out'),
    id: MOTION_ID,
  });
  let isDone = false;
  const controller: Unfold = {
    finish() {
      if (isDone) return;
      isDone = true;
      if (unfolding.get(element) === controller) unfolding.delete(element);
      element.style.overflow = overflow;
      size.cancel();
      fade.cancel();
    },
  };
  unfolding.set(element, controller);
  setTimeout(controller.finish, Math.max(motionDuration('short'), motionDuration('panel')) + 40);
  return controller;
}

/** Where a block stands before it folds, read with others before any of them moves. */
export interface FoldStart {
  frames: [Keyframe, Keyframe];
  opacity: string;
}

export function measureFold(element: HTMLElement): FoldStart {
  return { frames: foldedFrames(element), opacity: getComputedStyle(element).opacity };
}

/**
 * Fades a block out, then folds it away, from wherever it stands now (even halfway open);
 * `done` runs on a timer once it is gone, whether or not the timeline ran. An opening it
 * overtakes ends first, so that opening never puts anything back later.
 */
export function fold(
  element: HTMLElement,
  done: () => void,
  start: FoldStart = measureFold(element),
): () => void {
  unfolding.get(element)?.finish();
  if (motionScale() === 0) {
    // Reduced motion: a short fade, then the space closes at once.
    const fadeTime = motionDuration('fade');
    element.animate([{ opacity: start.opacity }, { opacity: 0 }], {
      duration: fadeTime,
      fill: 'forwards',
      id: MOTION_ID,
    });
    const timer = setTimeout(done, fadeTime + 20);
    return () => clearTimeout(timer);
  }
  const fadeTime = motionDuration('micro');
  const foldTime = motionDuration('short');
  element.style.overflow = 'hidden';
  element.animate([{ opacity: start.opacity }, { opacity: 0 }], {
    duration: fadeTime + foldTime / 2,
    easing: motionEasing('ease-in'),
    fill: 'forwards',
    id: MOTION_ID,
  });
  element.animate(start.frames, {
    delay: fadeTime,
    duration: foldTime,
    easing: motionEasing('ease'),
    fill: 'forwards',
    id: MOTION_ID,
  });
  const timer = setTimeout(done, fadeTime + foldTime + 20);
  return () => clearTimeout(timer);
}
