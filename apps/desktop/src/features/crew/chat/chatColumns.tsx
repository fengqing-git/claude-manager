// 對話's two side columns, each widened or narrowed by dragging its edge: the goals on the left
// and the panel on the right, which remembers one width for the task list and one for a task's
// conversation. While a drag lasts only a CSS variable on the grid changes, so nothing inside the
// columns draws again; the width is kept once the drag ends. Dragged past its narrow end a column
// folds under the pointer, and is hidden if let go there.
import { type CSSProperties, type RefObject, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  CREW_GOALS_WIDTHS,
  CREW_RAIL_WIDTHS,
  CREW_TASK_WIDTHS,
  getUiPreferences,
  setUiPreferences,
  useUiPreferences,
} from '@/app/uiPreferences';
import { isWindows } from '@/lib/platform';
import { EdgeResizer } from '@/ui/EdgeResizer';
import type { EdgeSize, WidthLimits } from '@/ui/edgeSize';
import styles from './ChatTab.module.css';
import type { Sides } from './useSides';

export type SideColumn = 'goals' | 'panel';
/** What the panel shows, each at a width of its own. */
export type PanelMode = 'list' | 'task';

/**
 * The conversation between the two never gets narrower than this; the sides give way first. Beside
 * a task's own conversation it makes do with a little less.
 */
export const MIDDLE_MIN: Readonly<Record<PanelMode, number>> = { list: 440, task: 400 };

const GOALS = { limits: CREW_GOALS_WIDTHS, preference: 'crewGoalsWidth' } as const;

const PANEL = {
  list: { limits: CREW_RAIL_WIDTHS, preference: 'crewRailWidth' },
  task: { limits: CREW_TASK_WIDTHS, preference: 'crewTaskWidth' },
} as const;

/** The grid's variables for a column: how wide it is, and how narrow it may get. */
const VARIABLES = {
  goals: { width: '--goals-w', floor: '--goals-floor' },
  panel: { width: '--panel-w', floor: '--panel-floor' },
} as const;

/** How wide an element is now, followed while no drag is under way (it would draw each step). */
function useShownWidth(element: RefObject<HTMLElement | null>, isPaused: boolean): number | null {
  const [width, setWidth] = useState<number | null>(null);
  useEffect(() => {
    const target = element.current;
    if (!target || isPaused) return;
    const measure = () => {
      // Nothing laid out yet (or hidden) says nothing about the room there is.
      const next = Math.round(target.getBoundingClientRect().width) || null;
      setWidth((last) => (last === next ? last : next));
    };
    measure();
    if (typeof ResizeObserver !== 'function') return;
    const observer = new ResizeObserver(measure);
    observer.observe(target);
    return () => observer.disconnect();
  }, [element, isPaused]);
  return width;
}

/** What each of the columns needs at least, with the panel showing that. */
export function columnMins(mode: PanelMode): { goals: number; middle: number; panel: number } {
  return { goals: GOALS.limits.min, middle: MIDDLE_MIN[mode], panel: PANEL[mode].limits.min };
}

export interface ChatColumns {
  /** The grid's own variables: each side's chosen width. */
  style: CSSProperties;
  resizing: SideColumn | null;
  edge: (column: SideColumn, controls: string) => React.ReactNode;
}

/**
 * The widths the two sides show, the variables the grid takes them from, and their edges. A
 * width chosen wider than the window leaves room for is kept, and the grid shows what fits.
 */
export function useChatColumns(
  chat: RefObject<HTMLElement | null>,
  { boxes: sides, mode, hide }: Pick<Sides, 'boxes' | 'mode' | 'hide'>,
): ChatColumns {
  const { t } = useTranslation();
  const preferences = useUiPreferences();
  const [resizing, setResizing] = useState<SideColumn | null>(null);
  const isPaused = resizing !== null;
  const chatWidth = useShownWidth(chat, isPaused);
  const shown = {
    goals: useShownWidth(sides.goals, isPaused),
    panel: useShownWidth(sides.panel, isPaused),
  };
  const of = { goals: GOALS, panel: PANEL[mode] } as const;
  const chosen = {
    goals: preferences[GOALS.preference] ?? GOALS.limits.default,
    panel: preferences[PANEL[mode].preference] ?? PANEL[mode].limits.default,
  };

  const preview = (column: SideColumn, size: EdgeSize | null) => {
    const { limits, preference } = of[column];
    const { width, floor } = VARIABLES[column];
    const style = chat.current?.style;
    // Ended or cancelled: back to the kept width, which a finished drag replaces right after.
    const kept = getUiPreferences()[preference] ?? limits.default;
    const isFolded = size?.collapsed === true;
    style?.setProperty(width, `${isFolded ? 0 : (size?.width ?? kept)}px`);
    if (isFolded) style?.setProperty(floor, '0px');
    else style?.removeProperty(floor);
    sides[column].current?.toggleAttribute('data-folded', isFolded);
    setResizing(size ? column : null);
  };

  const edge = (column: SideColumn, controls: string) => {
    const { limits, preference } = of[column];
    const other: SideColumn = column === 'goals' ? 'panel' : 'goals';
    // As wide as leaves the conversation its room, beside the other side as it shows now.
    const room =
      chatWidth === null ? limits.max : chatWidth - (shown[other] ?? 0) - MIDDLE_MIN[mode];
    const fitted: WidthLimits = {
      min: limits.min,
      default: limits.default,
      max: Math.max(limits.min, Math.min(limits.max, room)),
    };
    const width = Math.min(shown[column] ?? chosen[column], fitted.max);
    return (
      <EdgeResizer
        className={column === 'goals' ? styles.goalsEdge : styles.panelEdge}
        size={{ width, collapsed: false }}
        limits={fitted}
        controls={controls}
        isResizing={resizing === column}
        side={column === 'goals' ? 'start' : 'end'}
        look="line"
        words={{
          name: t(`crew.columns.${column}`),
          hint: t('crew.columns.hint'),
          keys: t(isWindows() ? 'crew.columns.windows.keys' : 'crew.columns.keys'),
          value: (size) => t('nav.sidebarWidth', { width: size.width }),
        }}
        onPreview={(size) => preview(column, size)}
        onChange={(size, next) => {
          if (size.collapsed) hide(column);
          else setUiPreferences({ [preference]: next });
        }}
      />
    );
  };

  return {
    style: {
      '--goals-w': `${chosen.goals}px`,
      '--panel-w': `${chosen.panel}px`,
      '--panel-min': `${PANEL[mode].limits.min}px`,
      '--middle-min': `${MIDDLE_MIN[mode]}px`,
    } as CSSProperties,
    resizing,
    edge,
  };
}
