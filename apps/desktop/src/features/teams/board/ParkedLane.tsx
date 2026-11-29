import { Lightbulb } from 'lucide-react';
import { memo, useCallback } from 'react';
import { useTranslation } from 'react-i18next';
import type { Team, TeamJob, TeamMemberName } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useKeptScroll } from '../motion/keptScroll';
import styles from './BoardTab.module.css';
import parked from './ParkedLane.module.css';
import { useScrollEdges } from './scrollEdges';
import { TaskCard } from './TaskCard';

/** 待安排's place among the lanes, which no role id can take (ids are lowercase letters). */
export const PARKED_LANE = '__parked__';

/**
 * 待安排, before the role lanes: tasks waiting on a role the team does not have yet, which a
 * suggestion card would add back. A card opens the task, its card with it.
 */
export const ParkedLane = memo(function ParkedLane({
  jobs,
  team,
  previous,
  isNew,
  onOpen,
}: {
  jobs: readonly TeamJob[];
  team: Team;
  previous: ReadonlyMap<string, TeamMemberName>;
  /** The lane joined the board after it first showed. */
  isNew: boolean;
  onOpen: (job: string) => void;
}) {
  const { t } = useTranslation();
  const kept = useKeptScroll(`${team.id}:board:${PARKED_LANE}`);
  const edges = useScrollEdges('y');
  const cardsRef = useCallback(
    (element: HTMLUListElement | null) => {
      const forget = kept(element);
      const unmark = edges(element);
      return () => {
        forget?.();
        unmark?.();
      };
    },
    [kept, edges],
  );
  const motion = useListMotion(jobs, (job) => job.id);
  return (
    <section
      className={styles.lane}
      aria-label={t('teamsDispatch.board.parkedLabel')}
      data-flip={PARKED_LANE}
      data-arrived={isNew || undefined}
    >
      <header className={styles.laneHead} data-parked="">
        <div className={styles.laneTitle}>
          <span className={parked.tile} aria-hidden="true">
            <Lightbulb />
          </span>
          <h3 className={styles.laneName}>{t('teamsDispatch.board.parked')}</h3>
          <span className={styles.laneCount}>{t('teams.board.tasks', { count: jobs.length })}</span>
        </div>
        <span className={styles.laneMeta}>{t('teamsDispatch.board.parkedHint')}</span>
      </header>
      <ul ref={cardsRef} className={styles.cards} {...motion.listProps}>
        {motion.entries.map((entry) => (
          <li key={entry.key} {...motion.rowProps(entry)}>
            <TaskCard
              job={entry.item}
              team={team}
              previous={previous.get(entry.key)}
              waitsFor={undefined}
              onOpen={onOpen}
            />
          </li>
        ))}
      </ul>
    </section>
  );
});
