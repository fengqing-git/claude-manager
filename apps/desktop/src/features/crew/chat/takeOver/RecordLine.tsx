import { HardDrive } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewGoal, CrewRecordSize } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { useFormat } from '@/lib/useFormat';
import { triedAgainAt } from '../../model/goalWait';
import { TalkButton } from '../../ui/TalkButton';
import styles from './RecordLine.module.css';
import { TakeOverDialog } from './TakeOverDialog';

/** The wait panel says it itself while the lead could not get ready, unless it was only slow. */
function isSaidElsewhere({ state, waiting }: CrewGoal): boolean {
  const isStuck = waiting?.reason === 'claude_not_ready' && triedAgainAt(waiting) === undefined;
  return state === 'waiting' && isStuck;
}

/**
 * One line under the head once the conversation's record is large: how large, that the lead
 * writes a handover note and goes on in a new conversation by itself, and the way to start one now.
 */
export function RecordLine({ goal }: { goal: CrewGoal }) {
  const record = goal.isArchived || isSaidElsewhere(goal) ? undefined : goal.record;
  return (
    <Collapse isOpen={record !== undefined} className={styles.frame}>
      {record && <Line goal={goal} record={record} />}
    </Collapse>
  );
}

function Line({ goal, record }: { goal: CrewGoal; record: CrewRecordSize }) {
  const { t } = useTranslation();
  const { bytes } = useFormat();
  const [isAsking, setAsking] = useState(false);
  const isOver = record.bytes >= record.limit;
  const size = bytes(record.bytes);
  const words = isOver
    ? t('crew.record.over', { size, limit: bytes(record.limit) })
    : t('crew.record.large', { size });
  return (
    <div className={styles.line} data-over={isOver || undefined} role="status">
      <span className={styles.icon} aria-hidden="true">
        <HardDrive />
      </span>
      <span className={styles.words} title={words}>
        {words}
      </span>
      {!isOver && (
        <TalkButton size="small" className={styles.action} onPress={() => setAsking(true)}>
          {t('crew.anew.start')}
        </TalkButton>
      )}
      <TakeOverDialog goal={goal} isOpen={isAsking} onOpenChange={setAsking} />
    </div>
  );
}
