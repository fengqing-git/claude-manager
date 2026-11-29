import { KanbanSquare, Network } from 'lucide-react';
import { type KeyboardEvent, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import type { Team } from '@/ipc/types';
import { BoardTab } from '../board/BoardTab';
import { MapTab } from '../map/MapTab';
import { SeenOnBoard } from '../pageFollowers';
import { TASK_VIEWS, type TaskView } from '../teamsSearch';
import { useTeamsNav } from '../useTeamsNav';
import styles from './TasksTab.module.css';
import { useThumb } from './useThumb';

const ICONS = { board: KanbanSquare, map: Network } as const;

/**
 * The side a view comes in from when the person switches: the map lies right of the board.
 * Null for the view the tab opened with, which arrives with the mode itself.
 */
function useEntrance(view: TaskView): 'start' | 'end' | null {
  const last = useRef(view);
  const side = useRef<'start' | 'end' | null>(null);
  if (last.current !== view) {
    side.current = TASK_VIEWS.indexOf(view) > TASK_VIEWS.indexOf(last.current) ? 'end' : 'start';
    last.current = view;
  }
  return side.current;
}

/**
 * 任務: every task of the team on the board or the map, switched by a small 看板 / 地圖 control;
 * a task opens in its sheet over either.
 */
export function TasksTab({
  team,
  view,
  only,
}: {
  team: Team;
  view: TaskView;
  only: string | undefined;
}) {
  const { t } = useTranslation();
  const go = useTeamsNav();
  const list = useRef<HTMLDivElement>(null);
  const entrance = useEntrance(view);
  const thumb = useThumb(list, `[data-view="${view}"]`);
  const pick = (next: TaskView) => go({ view: next });
  const move = (event: KeyboardEvent<HTMLDivElement>) => {
    const at = TASK_VIEWS.indexOf(view);
    const steps: Record<string, number> = {
      ArrowRight: at + 1,
      ArrowLeft: at - 1,
      Home: 0,
      End: TASK_VIEWS.length - 1,
    };
    if (!(event.key in steps)) return;
    event.preventDefault();
    const next = TASK_VIEWS[((steps[event.key] ?? 0) + TASK_VIEWS.length) % TASK_VIEWS.length];
    if (!next || next === view) return;
    pick(next);
    list.current?.querySelector<HTMLButtonElement>(`[data-view="${next}"]`)?.focus();
  };
  return (
    <div className={styles.tasks}>
      <div className={styles.bar}>
        <div
          ref={list}
          role="tablist"
          aria-label={t('teams.tasksMode.label')}
          className={styles.views}
          {...thumb}
          onKeyDown={move}
        >
          <span className={styles.thumb} aria-hidden="true" />
          {TASK_VIEWS.map((id) => {
            const Icon = ICONS[id];
            return (
              <button
                key={id}
                type="button"
                role="tab"
                data-view={id}
                aria-selected={view === id}
                tabIndex={view === id ? 0 : -1}
                className={styles.view}
                onClick={() => pick(id)}
              >
                <Icon size={14} strokeWidth={1.8} aria-hidden="true" />
                {t(`teams.tasksMode.${id}`)}
              </button>
            );
          })}
        </div>
      </div>
      <div
        key={view}
        className={styles.body}
        role="tabpanel"
        aria-label={t(`teams.tasksMode.${view}`)}
        data-enter={entrance ?? undefined}
      >
        {view === 'map' ? (
          <MapTab team={team} />
        ) : (
          <>
            <SeenOnBoard team={team.id} />
            <BoardTab team={team} only={only} />
          </>
        )}
      </div>
    </div>
  );
}
