import { type CSSProperties, type KeyboardEvent, useLayoutEffect, useRef, useState } from 'react';
import { Focusable } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { Tooltip } from '@/ui/Tooltip';
import { modeShortcut } from '../teamsKeys';
import { TEAMS_TABS, type TeamsTab } from '../teamsSearch';
import styles from './TeamTabs.module.css';

interface Thumb {
  x: number;
  width: number;
  /** False on the first measure: the thumb starts where it is instead of gliding there. */
  glides: boolean;
}

/** Where the chosen mode's raised card sits, measured again when the mode or the words change. */
function useThumb(list: React.RefObject<HTMLDivElement | null>, tab: TeamsTab, words: string) {
  const [thumb, setThumb] = useState<Thumb | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the words change the tabs' widths.
  useLayoutEffect(() => {
    const element = list.current;
    const chosen = element?.querySelector<HTMLElement>(`[data-tab="${tab}"]`);
    if (!element || !chosen) return;
    const measure = () =>
      setThumb((last) => {
        const next = { x: chosen.offsetLeft, width: chosen.offsetWidth };
        if (last && last.x === next.x && last.width === next.width) return last;
        return { ...next, glides: last !== null };
      });
    measure();
    const grows = typeof ResizeObserver === 'function' ? new ResizeObserver(measure) : null;
    grows?.observe(element);
    return () => grows?.disconnect();
  }, [list, tab, words]);
  return thumb;
}

/**
 * The three modes, 對話 · 陣容 · 任務, as one segmented control in the middle of the top bar.
 * Arrow keys move between them and show the one they reach, as a tab list does.
 */
export function TeamTabs({
  tab,
  panel,
  onChange,
}: {
  tab: TeamsTab;
  /** The id of the panel the selected mode shows. */
  panel: string;
  onChange: (tab: TeamsTab) => void;
}) {
  const { t } = useTranslation();
  const list = useRef<HTMLDivElement>(null);
  const words = TEAMS_TABS.map((id) => t(`teams.modes.${id}`)).join('|');
  const thumb = useThumb(list, tab, words);

  const move = (event: KeyboardEvent<HTMLDivElement>) => {
    const keys: Record<string, number> = { ArrowRight: 1, ArrowLeft: -1 };
    const at = TEAMS_TABS.indexOf(tab);
    let next: number | null = null;
    if (event.key in keys)
      next = (at + (keys[event.key] ?? 0) + TEAMS_TABS.length) % TEAMS_TABS.length;
    else if (event.key === 'Home') next = 0;
    else if (event.key === 'End') next = TEAMS_TABS.length - 1;
    if (next === null) return;
    event.preventDefault();
    const target = TEAMS_TABS[next] as TeamsTab;
    onChange(target);
    list.current?.querySelector<HTMLButtonElement>(`[data-tab="${target}"]`)?.focus();
  };

  return (
    <div
      ref={list}
      role="tablist"
      aria-label={t('teams.modes.label')}
      className={styles.list}
      data-thumb={thumb ? '' : undefined}
      onKeyDown={move}
    >
      {thumb && (
        <span
          className={styles.thumb}
          data-glides={thumb.glides || undefined}
          style={{ '--_x': `${thumb.x}px`, '--_w': `${thumb.width}px` } as CSSProperties}
          aria-hidden="true"
        />
      )}
      {TEAMS_TABS.map((id) => {
        const isSelected = id === tab;
        return (
          <Tooltip key={id} content={t(`teams.modes.${id}`)} shortcut={modeShortcut(id).display}>
            <Focusable>
              <button
                type="button"
                role="tab"
                data-tab={id}
                aria-selected={isSelected}
                aria-controls={isSelected ? panel : undefined}
                tabIndex={isSelected ? 0 : -1}
                className={styles.tab}
                onClick={() => onChange(id)}
              >
                {t(`teams.modes.${id}`)}
              </button>
            </Focusable>
          </Tooltip>
        );
      })}
    </div>
  );
}
