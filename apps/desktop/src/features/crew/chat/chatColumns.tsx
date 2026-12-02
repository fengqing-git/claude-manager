// 對話's two side columns, each widened or narrowed by dragging its edge: the goals on the left
// and the panel on the right, which remembers one width for the task list and one for a task's
// conversation. While a drag lasts only a CSS variable on the grid changes, so nothing inside the
// columns draws again; the width is kept once the drag ends.
import { type CSSProperties, type RefObject, useCallback, useEffect, useState } from 'react';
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

export type SideColumn = 'goals' | 'panel';
/** What the panel shows, each at a width of its own. */
export type PanelMode = 'list' | 'task';

/**
 * The conversation between the two never gets narrower than this; the sides give way first. Beside
 * a task's own conversation it makes do with a little less.
 */
export const MIDDLE_MIN: Readonly<Record<PanelMode, number>> = { list: 440, task: 400 };

const GOALS = {
  limits: CREW_GOALS_WIDTHS,
  variable: '--goals-w',
  preference: 'crewGoalsWidth',
} as const;

const PANEL = {
  list: { limits: CREW_RAIL_WIDTHS, variable: '--panel-w', preference: 'crewRailWidth' },
  task: { limits: CREW_TASK_WIDTHS, variable: '--panel-w', preference: 'crewTaskWidth' },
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
  sides: Record<SideColumn, RefObject<HTMLElement | null>>,
  mode: PanelMode,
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

  const preview = useCallback(
    (column: SideColumn, size: EdgeSize | null) => {
      const element = chat.current;
      const { variable, preference, limits } = column === 'goals' ? GOALS : PANEL[mode];
      if (size) {
        element?.style.setProperty(variable, `${size.width}px`);
        setResizing((current) => (current === column ? current : column));
        return;
      }
      // Ended or cancelled: back to the kept width, which a finished drag replaces right after.
      const kept = getUiPreferences()[preference] ?? limits.default;
      element?.style.setProperty(variable, `${kept}px`);
      setResizing(null);
    },
    [chat, mode],
  );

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
        canHide={false}
        side={column === 'goals' ? 'start' : 'end'}
        look="line"
        words={{
          name: t(`crew.columns.${column}`),
          hint: t('nav.resizeColumnHint'),
          keys: t(isWindows() ? 'nav.windows.resizeColumnKeys' : 'nav.resizeColumnKeys'),
          value: (size) => t('nav.sidebarWidth', { width: size.width }),
        }}
        onPreview={(size) => preview(column, size)}
        onChange={(_, next) => setUiPreferences({ [preference]: next })}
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
