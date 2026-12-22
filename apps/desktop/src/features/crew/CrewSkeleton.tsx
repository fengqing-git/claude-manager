import { useUiPreferences } from '@/app/uiPreferences';
import { SkeletonRows } from '@/lib/motion/SkeletonRows';
import styles from './CrewSkeleton.module.css';
import type { CrewTab } from './crewSearch';

const CARDS = [0, 1, 2, 3, 4, 5];

/**
 * The page in outline while the projects load: the top bar's three parts where they will be, and
 * the mode the address asks for in its own shape, without the columns the person hid, so nothing
 * jumps when the project arrives.
 */
export function CrewSkeleton({ tab, label }: { tab: CrewTab; label: string }) {
  const { crewGoalsCollapsed, crewPanelCollapsed } = useUiPreferences();
  return (
    <div className={styles.skeleton} role="status" aria-label={label} aria-busy="true">
      <div className={styles.bar} aria-hidden="true">
        <span className={styles.project}>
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
            {!crewGoalsCollapsed && (
              <SkeletonRows label="" rows={4} lead="avatar" className={styles.goals} />
            )}
            <div className={styles.talk} />
            {!crewPanelCollapsed && (
              <SkeletonRows label="" rows={4} lead="icon" className={styles.rail} />
            )}
          </>
        ) : (
          <>
            <i className={styles.host} />
            <div className={styles.cards}>
              {CARDS.map((card) => (
                <i key={card} className={styles.card} />
              ))}
            </div>
          </>
        )}
      </div>
    </div>
  );
}
