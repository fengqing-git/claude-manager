// How soon 駕駛員 needs the answer, on the question's card: a word when it is not of normal
// urgency, and by when in plain words, in amber as it nears and in red once it passed.
import { Clock3 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { CrewUrgency } from '@/ipc/types';
import { useNow } from '@/lib/useFormat';
import { dueStageOf } from '../../model/due';
import { useWhen } from '../../useWhen';
import styles from './InboxCard.module.css';

export function DueLine({
  urgency,
  due,
  at,
}: {
  urgency?: CrewUrgency | undefined;
  due?: string | undefined;
  /** When it was asked. */
  at: string;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const now = useNow(30_000, due !== undefined);
  const marked = urgency === 'high' || urgency === 'low' ? urgency : undefined;
  if (!marked && !due) return null;
  const stage = due ? dueStageOf(due, at, now) : undefined;
  return (
    <p className={styles.due} data-stage={stage}>
      {marked && (
        <span className={styles.urgency} data-urgency={marked}>
          {t(`crewRail.tray.urgency.${marked}`)}
        </span>
      )}
      {due && (
        <span className={styles.dueWords}>
          <Clock3 className={styles.dueIcon} aria-hidden="true" />
          {stage === 'overdue'
            ? t('crewRail.tray.due.overdue', { late: when.span(due, now), time: when.clock(due) })
            : t('crewRail.tray.due.by', { time: when.clock(due), left: when.until(due, now) })}
        </span>
      )}
    </p>
  );
}
