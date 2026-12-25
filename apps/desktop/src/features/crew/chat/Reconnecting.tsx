import { RebuildingNote } from '@/features/claudeChat/recovery/RecoveryNote';
import type { CrewGoal } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { isReconnecting, leadProgram } from './goalWords';
import styles from './Reconnecting.module.css';

/**
 * Over 駕駛員's box while its program broke off and is begun again: the line a chat tab shows then.
 * The goal does not know what broke, so it says what is so with any of it.
 */
export function Reconnecting({ goal }: { goal: CrewGoal }) {
  return (
    <Collapse isOpen={isReconnecting(goal)}>
      <div className={styles.note}>
        <RebuildingNote
          cause="bridgeEnded"
          program={leadProgram(goal.delay?.worker ?? goal.lead)}
        />
      </div>
    </Collapse>
  );
}
