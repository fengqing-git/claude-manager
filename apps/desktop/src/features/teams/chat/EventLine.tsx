import { ArrowLeftRight, Clock, Flag, Route } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { Team, TeamHandoverCause } from '@/ipc/types';
import { reroutedWords, roleWord } from '../dispatch/words';
import { causeWord, useWhen } from '../words';
import styles from './EventLine.module.css';
import type { LeadEvent } from './leadRows';

const LIMITS: ReadonlySet<TeamHandoverCause> = new Set(['five_hour_limit', 'weekly_limit']);

/**
 * A line set into the conversation between its rows, hairlines either side: 監工 changed
 * (「Work 5 小時額度用完，改由 Personal 擔任監工，對話接續」) or one of the goal's tasks changed hands.
 */
export function EventLine({
  event,
  team,
  isNew = false,
}: {
  event: Exclude<LeadEvent, { kind: 'suggestion' | 'flow' }>;
  team: Team;
  /** Set into the conversation just now: it comes in gently. */
  isNew?: boolean;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const time = when.clock(event.at);
  let text: string;
  let cause: TeamHandoverCause | undefined;
  if (event.kind === 'lead') {
    const { change } = event;
    cause = change.cause;
    const words = causeWord(change.cause, t);
    if (!change.from) text = t('teams.lead.took', { to: change.to.name, time });
    else if (change.contextLost) {
      text = t('teams.lead.changedFresh', {
        from: change.from.name,
        cause: words,
        to: change.to.name,
        time,
      });
    } else {
      text = t('teams.lead.changed', {
        from: change.from.name,
        cause: words,
        to: change.to.name,
        time,
      });
    }
  } else if (event.kind === 'rerouted') {
    text = t('teamsDispatch.activity.line', { text: reroutedWords(event.entry, team, t), time });
  } else {
    const { entry } = event;
    const what = entry.what.kind === 'handedOver' ? entry.what : null;
    cause = what?.cause;
    text = t('teams.lead.handover', {
      from: what?.from.name ?? '',
      cause: causeWord(what?.cause, t),
      role: roleWord(team, entry.role, t),
      to: entry.worker?.name ?? '',
      time,
    });
  }
  const Icon =
    event.kind === 'rerouted'
      ? Route
      : cause && LIMITS.has(cause)
        ? Clock
        : event.kind === 'lead'
          ? Flag
          : ArrowLeftRight;
  return (
    <div
      className={styles.line}
      data-kind={event.kind}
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
