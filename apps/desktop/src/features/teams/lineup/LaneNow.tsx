import { ArrowRight } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { TeamActivity, TeamGoal, TeamJob } from '@/ipc/types';
import { useTeamsNav } from '../useTeamsNav';
import styles from './LaneNow.module.css';
import { type Handover, laneNow, leadNow, type NowTone, recentHandovers } from './lineupModel';

function Dot({ tone }: { tone: NowTone }) {
  return <span className={styles.dot} data-tone={tone} aria-hidden="true" />;
}

function HandoverLine({ handover }: { handover: Handover }) {
  const { t } = useTranslation();
  return (
    <li className={styles.item} data-quiet="">
      <ArrowRight className={styles.arrow} aria-hidden="true" />
      <span className={styles.title}>
        {t('teamsSettings.now.handover', {
          from: handover.from,
          to: handover.to,
          cause: t(`teamsSettings.now.cause.${handover.cause ?? 'other'}`),
        })}
      </span>
    </li>
  );
}

/** A role's 現在: its tasks under way and waiting, and who just took over from whom. */
export function LaneNow({
  team,
  role,
  roleName,
  jobs,
  activity,
  now,
}: {
  team: string;
  role: string;
  roleName: string;
  jobs: readonly TeamJob[] | undefined;
  activity: readonly TeamActivity[] | undefined;
  now: number;
}) {
  const { t } = useTranslation();
  const go = useTeamsNav();
  const state = laneNow(team, role, jobs, now);
  const handovers = recentHandovers(activity, role, now);
  const counts = [
    state.running > 0 ? t('teamsSettings.now.running', { count: state.running }) : null,
    state.queued > 0 ? t('teamsSettings.now.queued', { count: state.queued }) : null,
    state.review > 0 ? t('teamsSettings.now.review', { count: state.review }) : null,
  ].filter((part): part is string => part !== null);
  return (
    <div className={styles.now}>
      <span className={styles.label}>
        {counts.length > 0 ? counts.join(' · ') : t('teamsSettings.now.idle')}
      </span>
      {(state.items.length > 0 || handovers.length > 0) && (
        <ul
          className={styles.list}
          aria-label={t('teamsSettings.now.listLabel', { role: roleName })}
        >
          {state.items.map((item) => (
            <li
              key={item.id}
              className={styles.item}
              data-quiet={item.tone === 'idle' || undefined}
            >
              <Dot tone={item.tone} />
              <button
                type="button"
                className={styles.task}
                onClick={() => go({ job: item.id }, { push: true })}
              >
                <span className={styles.title}>{item.title}</span>
                {item.note && (
                  <span className={styles.note}>{t(`teamsSettings.now.note.${item.note}`)}</span>
                )}
              </button>
              {item.minutes !== null && (
                <span className={styles.minutes}>
                  {t('teamsSettings.now.minutes', { count: item.minutes })}
                </span>
              )}
            </li>
          ))}
          {state.more > 0 && (
            <li className={styles.more}>{t('teamsSettings.now.more', { count: state.more })}</li>
          )}
          {handovers.map((handover) => (
            <HandoverLine key={handover.seq} handover={handover} />
          ))}
        </ul>
      )}
    </div>
  );
}

/** 監工's 現在: the team's goals it hosts, the running ones first. */
export function LeadNow({ team, goals }: { team: string; goals: readonly TeamGoal[] | undefined }) {
  const { t } = useTranslation();
  const go = useTeamsNav();
  const state = leadNow(goals, team);
  return (
    <div className={styles.now}>
      <span className={styles.label}>
        {t('teamsSettings.now.hosting', { count: state.hosting })}
      </span>
      {state.items.length > 0 && (
        <ul className={styles.list} aria-label={t('teamsSettings.now.goalsLabel')}>
          {state.items.map((goal) => (
            <li
              key={goal.id}
              className={styles.item}
              data-quiet={goal.tone === 'idle' || undefined}
            >
              <Dot tone={goal.tone} />
              <button
                type="button"
                className={styles.task}
                onClick={() => go({ tab: 'chat', goal: goal.id }, { push: true })}
              >
                <span className={styles.title}>{goal.title}</span>
                {goal.tone === 'rest' && (
                  <span className={styles.note}>{t('teamsSettings.now.note.waitingLead')}</span>
                )}
              </button>
            </li>
          ))}
          {state.more > 0 && (
            <li className={styles.more}>{t('teamsSettings.now.more', { count: state.more })}</li>
          )}
        </ul>
      )}
    </div>
  );
}
