import { SkeletonRows } from '@/lib/motion/SkeletonRows';
import styles from './TeamsSkeleton.module.css';
import type { TeamsTab } from './teamsSearch';

/**
 * The page in outline while the teams load: the top bar's three parts where they will be, and
 * the mode the address asks for in its own shape, so nothing jumps when the team arrives.
 */
export function TeamsSkeleton({ tab, label }: { tab: TeamsTab; label: string }) {
  return (
    <div className={styles.skeleton} role="status" aria-label={label} aria-busy="true">
      <div className={styles.bar} aria-hidden="true">
        <span className={styles.team}>
          <i className={styles.mark} />
          <i className={styles.name} />
        </span>
        <i className={styles.modes} />
        <span className={styles.end}>
          <i className={styles.pill} />
          <i className={styles.pill} />
        </span>
      </div>
      <div className={styles.body} data-tab={tab} aria-hidden="true">
        {tab === 'chat' ? (
          <>
            <SkeletonRows label="" rows={4} lead="avatar" className={styles.goals} />
            <div className={styles.talk} />
            <SkeletonRows label="" rows={5} lead="icon" className={styles.scene} />
          </>
        ) : tab === 'lineup' ? (
          [0, 1, 2, 3].map((lane) => <i key={lane} className={styles.lane} />)
        ) : (
          [0, 1, 2, 3].map((column) => <i key={column} className={styles.column} />)
        )}
      </div>
    </div>
  );
}
