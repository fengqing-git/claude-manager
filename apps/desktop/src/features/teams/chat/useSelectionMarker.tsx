import { type ReactNode, type RefObject, useLayoutEffect, useRef } from 'react';
import styles from './GoalList.module.css';

/** Where `row` stands in `box`'s content, as laid out: a row sliding to its place counts there. */
function placeIn(row: HTMLElement, box: HTMLElement): { top: number; height: number } {
  let top = 0;
  let at: HTMLElement | null = row;
  while (at && at !== box) {
    top += at.offsetTop;
    const parent = at.offsetParent as HTMLElement | null;
    if (parent !== box && parent && !box.contains(parent)) break;
    at = parent;
  }
  return { top, height: row.offsetHeight };
}

/** The row is sliding to its place (a reorder's glide): the highlight should slide with it. */
function isGliding(row: HTMLElement): boolean {
  const item = row.closest<HTMLElement>('[data-motion-key]') ?? row;
  if (typeof item.getAnimations !== 'function') return false;
  return item
    .getAnimations()
    .some((animation) =>
      (animation.effect as KeyframeEffect | null)
        ?.getKeyframes()
        .some((frame) => frame.transform !== undefined),
    );
}

/**
 * One highlight under the open row of a column, moved rather than redrawn: it glides to the row
 * opened next and keeps to its row as the rows around it open, fold or change places. Rows mark
 * themselves with `data-goal-nav` and `aria-current="true"`; the box must be the rows' positioned
 * scroller. Returns the highlight, to put first in the box.
 */
export function useSelectionMarker(box: RefObject<HTMLElement | null>): ReactNode {
  const marker = useRef<HTMLSpanElement>(null);
  const shownOn = useRef<HTMLElement | null>(null);

  // Measured only when something can have moved the open row: another row opened, rows came,
  // went or changed places (a change in the list), or a row grew or shrank. Not on every render.
  useLayoutEffect(() => {
    const element = marker.current;
    const list = box.current;
    if (!element || !list) return;
    const place = () => {
      const row = list.querySelector<HTMLElement>('[data-goal-nav][aria-current="true"]');
      if (!row || row.closest('[inert]')) {
        element.dataset.hidden = '';
        shownOn.current = null;
        return;
      }
      const { top, height } = placeIn(row, list);
      // It glides to a newly opened row and with a row sliding to a new place. Otherwise it
      // keeps exactly to its row as rows around it open and fold, and after nothing was open it
      // appears where it belongs.
      const glides = shownOn.current !== null && (shownOn.current !== row || isGliding(row));
      if (!glides) element.dataset.instant = '';
      element.style.setProperty('--_y', `${top}px`);
      element.style.setProperty('--_h', `${height}px`);
      delete element.dataset.hidden;
      if (!glides) {
        void element.offsetWidth;
        delete element.dataset.instant;
      }
      shownOn.current = row;
    };
    const sizes = typeof ResizeObserver === 'function' ? new ResizeObserver(place) : null;
    const watchRows = () => {
      for (const row of list.querySelectorAll('[data-motion-key], [data-goal-nav]')) {
        sizes?.observe(row);
      }
    };
    place();
    watchRows();
    const changes =
      typeof MutationObserver === 'function'
        ? new MutationObserver(() => {
            watchRows();
            place();
          })
        : null;
    changes?.observe(list, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ['aria-current', 'inert'],
    });
    return () => {
      sizes?.disconnect();
      changes?.disconnect();
    };
  }, [box]);

  return <span ref={marker} className={styles.marker} aria-hidden="true" />;
}
