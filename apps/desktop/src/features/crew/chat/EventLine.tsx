import { Clock, Flag } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { TeamHandoverCause } from '@/ipc/types';
import { useWhen } from '../useWhen';
import styles from './EventLine.module.css';
import type { LeadEvent } from './leadRows';

const LIMITS: ReadonlySet<TeamHandoverCause> = new Set(['five_hour_limit', 'weekly_limit']);

/**
 * A line set into the conversation between its rows, hairlines either side: another account leads
 * from here on (「Work 5 小時額度用完，改由 Personal 擔任監工」).
 */
export function EventLine({
  event,
  isNew = false,
}: {
  event: LeadEvent;
  /** Set into the conversation just now: it comes in gently. */
  isNew?: boolean;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const { change } = event;
  const time = when.clock(event.at);
  const cause = t(`crew.cause.${change.cause ?? 'other'}`);
  let text: string;
  if (!change.from) text = t('crew.lead.took', { to: change.to.name, time });
  else {
    text = t(change.contextLost ? 'crew.lead.changedFresh' : 'crew.lead.changed', {
      from: change.from.name,
      cause,
      to: change.to.name,
      time,
    });
  }
  const Icon = change.cause && LIMITS.has(change.cause) ? Clock : Flag;
  return (
    <div
      className={styles.line}
      data-kind="lead"
      data-lead-event
      data-arrived={isNew || undefined}
      role="note"
    >
      <span className={styles.text}>
        <Icon className={styles.icon} size={14} strokeWidth={1.7} aria-hidden="true" />
        {text}
      </span>
    </div>
  );
}
