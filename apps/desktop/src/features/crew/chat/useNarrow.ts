import { type RefObject, useLayoutEffect, useState } from 'react';
import { columnMins, type PanelMode } from './chatColumns';

/** Under this the window has no room for a panel beside the conversation: it lies over it. */
export const DRAWER_BELOW = 1000;
export interface Narrow {
  /** The goals open over the conversation on request. */
  isGoalsDrawer: boolean;
  /** The tasks do. */
  isPanelDrawer: boolean;
}

/** `isPanelHidden`: the person hid the tasks, whose room is the goals' then. */
export function narrowOf(
  page: number,
  width: number,
  mode: PanelMode,
  isPanelHidden = false,
): Narrow {
  const { goals, middle, panel } = columnMins(mode);
  const isPanelDrawer = page < DRAWER_BELOW || (width > 0 && width < middle + panel);
  const room = width > 0 ? width : page;
  return {
    isPanelDrawer,
    isGoalsDrawer: room < goals + middle + (isPanelDrawer || isPanelHidden ? 0 : panel),
  };
}

/** Which of 對話's sides fit beside the conversation as wide as it is now. */
export function useNarrow(
  box: RefObject<HTMLElement | null>,
  mode: PanelMode,
  isPanelHidden: boolean,
): Narrow {
  const [narrow, setNarrow] = useState(() => narrowOf(window.innerWidth, 0, mode, isPanelHidden));
  useLayoutEffect(() => {
    const measure = () => {
      const width = box.current?.getBoundingClientRect().width ?? 0;
      setNarrow((last) => {
        const next = narrowOf(window.innerWidth, width, mode, isPanelHidden);
        return last.isGoalsDrawer === next.isGoalsDrawer &&
          last.isPanelDrawer === next.isPanelDrawer
          ? last
          : next;
      });
    };
    measure();
    window.addEventListener('resize', measure);
    const observer = typeof ResizeObserver === 'function' ? new ResizeObserver(measure) : null;
    if (box.current) observer?.observe(box.current);
    return () => {
      window.removeEventListener('resize', measure);
      observer?.disconnect();
    };
  }, [box, mode, isPanelHidden]);
  return narrow;
}
