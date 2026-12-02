// The background tasks panel's left edge: drag it to widen or narrow the panel while it lies
// beside the conversation. While a drag lasts only the slot's width variable changes.
import { type RefObject, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  CHAT_TASKS_WIDTHS,
  getUiPreferences,
  setUiPreferences,
  useUiPreferences,
} from '@/app/uiPreferences';
import { isWindows } from '@/lib/platform';
import { EdgeResizer } from '@/ui/EdgeResizer';
import { SIDE_PANEL_EDGE } from '../kit/SidePanel';

/** The conversation beside the panel keeps at least this much. */
const CHAT_MIN = 520;

/** How wide the slot's parent (the conversation and the panel together) is, between drags. */
function useRoom(slot: RefObject<HTMLElement | null>, isPaused: boolean): number | null {
  const [room, setRoom] = useState<number | null>(null);
  useEffect(() => {
    const parent = slot.current?.parentElement;
    if (!parent || isPaused) return;
    const measure = () => setRoom(parent.clientWidth || null);
    measure();
    if (typeof ResizeObserver !== 'function') return;
    const observer = new ResizeObserver(measure);
    observer.observe(parent);
    return () => observer.disconnect();
  }, [slot, isPaused]);
  return room;
}

export function useTasksPanelEdge(
  slot: RefObject<HTMLDivElement | null>,
  controls: string,
  isDocked: boolean,
): { width: number; isResizing: boolean; edge: React.ReactNode } {
  const { t } = useTranslation();
  const chosen = useUiPreferences().chatTasksWidth ?? CHAT_TASKS_WIDTHS.default;
  const [isResizing, setResizing] = useState(false);
  const room = useRoom(slot, isResizing);
  const max =
    room === null
      ? CHAT_TASKS_WIDTHS.max
      : Math.max(CHAT_TASKS_WIDTHS.min, Math.min(CHAT_TASKS_WIDTHS.max, room - CHAT_MIN));
  const width = Math.min(chosen, max);
  const edge = isDocked ? (
    <EdgeResizer
      className={SIDE_PANEL_EDGE}
      size={{ width, collapsed: false }}
      limits={{ ...CHAT_TASKS_WIDTHS, max }}
      controls={controls}
      isResizing={isResizing}
      canHide={false}
      side="end"
      look="line"
      words={{
        name: t('chat.tasks.resize'),
        hint: t('nav.resizeColumnHint'),
        keys: t(isWindows() ? 'nav.windows.resizeColumnKeys' : 'nav.resizeColumnKeys'),
        value: (size) => t('nav.sidebarWidth', { width: size.width }),
      }}
      onPreview={(size) => {
        const kept = getUiPreferences().chatTasksWidth ?? CHAT_TASKS_WIDTHS.default;
        slot.current?.style.setProperty('--panel-width', `${size ? size.width : kept}px`);
        setResizing(size !== null);
      }}
      onChange={(_, next) => setUiPreferences({ chatTasksWidth: next })}
    />
  ) : null;
  return { width, isResizing, edge };
}
