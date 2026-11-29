import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { useTeamOutcomes } from '@/ipc/teamsQueries';
import type { TeamMemberRef, TeamOutcomeStat } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { kindName } from '../dispatch/words';
import popoverStyles from '../lineup/MemberPopover.module.css';
import styles from './Outcomes.module.css';
import { memberOutcomes, outcomeFacts, outcomeNote } from './outcomesModel';

/**
 * 成績 in a member's popover: each kind of work it has done, with how often it passed review the
 * first time, its rounds and its time, grouped by the model class it ran on; what the scheduler
 * makes of each (not counted below three tasks, able by its record). Read as the popover opens;
 * a daemon from before records shows nothing.
 */
export function OutcomesField({
  team,
  worker,
  name,
  isOpen,
}: {
  team: string;
  worker: TeamMemberRef;
  name: string;
  isOpen: boolean;
}) {
  const { t } = useTranslation();
  const titleId = useId();
  const { data, isPending, isError } = useTeamOutcomes(team, isOpen);
  if (data === null) return null;
  const groups = memberOutcomes(data, worker);
  return (
    <section className={popoverStyles.field} aria-labelledby={titleId}>
      <div className={popoverStyles.fieldHead}>
        <span id={titleId} className={popoverStyles.fieldLabel}>
          {t('teamsLearning.outcomes.title')}
        </span>
        {groups.length > 0 && (
          <span className={popoverStyles.aside}>{t('teamsLearning.outcomes.hint')}</span>
        )}
      </div>
      {data === undefined ? (
        <p className={styles.quiet} role={isError ? undefined : 'status'}>
          {isError || !isPending
            ? t('teamsLearning.outcomes.failed')
            : t('teamsLearning.outcomes.loading')}
        </p>
      ) : groups.length === 0 ? (
        <p className={styles.quiet}>{t('teamsLearning.outcomes.none')}</p>
      ) : (
        <div className={styles.groups}>
          {groups.map((group) => (
            <div key={group.class} className={styles.group}>
              {groups.length > 1 && (
                <p className={styles.groupHead} aria-hidden="true">
                  {t(`teamsDispatch.class.${group.class}`)}
                </p>
              )}
              <ul
                className={styles.list}
                aria-label={
                  groups.length > 1
                    ? `${t('teamsLearning.outcomes.listLabel', { name })} · ${t(
                        `teamsDispatch.class.${group.class}`,
                      )}`
                    : t('teamsLearning.outcomes.listLabel', { name })
                }
              >
                {group.stats.map((stat) => (
                  <OutcomeItem key={stat.kind} stat={stat} />
                ))}
              </ul>
            </div>
          ))}
        </div>
      )}
    </section>
  );
}

function OutcomeItem({ stat }: { stat: TeamOutcomeStat }) {
  const { t } = useTranslation();
  const format = useFormat();
  const note = outcomeNote(stat);
  const facts = outcomeFacts(stat, t, format).join(' · ');
  return (
    <li className={styles.item} data-note={note ?? undefined}>
      <div className={styles.line}>
        <span className={styles.kind}>{kindName(stat.kind, t)}</span>
        {note && (
          <span className={styles.note} data-note={note}>
            {t(`teamsLearning.outcomes.${note}`)}
          </span>
        )}
        <span className={styles.count}>
          {t('teamsLearning.outcomes.tasks', { count: stat.tasks })}
        </span>
      </div>
      <p className={styles.facts} title={facts}>
        {facts}
      </p>
    </li>
  );
}
