import { useId } from 'react';
import { Trans, useTranslation } from 'react-i18next';
import { useTeamSuggestions } from '@/ipc/teamsQueries';
import type { Team, TeamActivity, TeamHandoffView, TeamJob } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { actionWords } from '../dispatch/suggestionWords';
import { reroutedWords, roleWord, stepWord } from '../dispatch/words';
import { flowActivityWords } from '../integration/activityWords';
import { isRunning } from '../model/teamJobs';
import { escapedValues } from '../transValues';
import { causeWord, useWhen, windowWord } from '../words';
import styles from './Timeline.module.css';
import { type TimelineEvent, timelineOf, toneOf } from './timelineModel';

const eventKey = (event: TimelineEvent) =>
  event.kind === 'activity' ? `seq-${event.entry.seq}` : `${event.kind}-${event.at}`;

/** 經過: what happened to the task, a dot for each event down a line. */
export function Timeline({
  job,
  team,
  view,
  activity,
  lead,
  isPartial = false,
}: {
  job: TeamJob;
  team: Team;
  view: TeamHandoffView | undefined;
  activity: readonly TeamActivity[] | undefined;
  /** The 監工 that handed it out, when its history names one (`TeamCreated.lead`). */
  lead?: string | null;
  /** The feed was not read back all the way to the task's start. */
  isPartial?: boolean;
}) {
  const { t } = useTranslation();
  const titleId = useId();
  const when = useWhen();
  const events = timelineOf(job, view?.executors ?? [], activity ?? []);
  const motion = useListMotion(events, eventKey);
  const { data: cards } = useTeamSuggestions(team.id, team.dispatch !== undefined);
  // What became of a card since: it asks the person only while it is open.
  const cardWord = (id: string) => {
    switch (cards?.find((card) => card.id === id)?.state) {
      case 'applied':
        return t('teamsDispatch.card.done');
      case 'dismissed':
        return t('teamsDispatch.card.kept');
      case 'obsolete':
        return t('teamsDispatch.card.obsolete');
      default:
        return t('teamsDispatch.wait.needsOwner');
    }
  };
  const words = (event: TimelineEvent): { main: React.ReactNode; sub: string } => {
    switch (event.kind) {
      case 'dispatched':
        return {
          main: (
            <Trans
              i18nKey={lead ? 'teams.history.dispatchedBy' : 'teams.history.dispatched'}
              values={escapedValues({ role: roleWord(team, job.place?.role, t), name: lead ?? '' })}
              components={{ b: <b /> }}
              shouldUnescape
            />
          ),
          sub: event.first
            ? t('teams.history.picked', { name: event.first })
            : t('teams.history.unpicked'),
        };
      case 'left':
        return {
          main: t('teams.history.left', { name: event.name, cause: causeWord(event.cause, t) }),
          sub: t('teams.history.leftSub'),
        };
      case 'took':
        return {
          main: (
            <Trans
              i18nKey={event.isKept ? 'teams.history.tookKept' : 'teams.history.tookFresh'}
              values={escapedValues({ name: event.name })}
              components={{ b: <b /> }}
              shouldUnescape
            />
          ),
          sub: event.step
            ? t('teams.history.fromStep', { step: event.step })
            : t('teams.history.withPack'),
        };
      case 'activity':
        return activityWords(event.entry);
    }
  };
  const activityWords = (entry: TeamActivity) => {
    const worker = entry.worker?.name ?? '';
    const { what } = entry;
    switch (what.kind) {
      case 'checkpoint':
        return {
          main: what.summary,
          sub: t('teams.history.checkpointSub', {
            name: worker,
            done: what.done,
            total: what.total,
          }),
        };
      case 'reported':
        return { main: t('teams.history.reported', { summary: what.summary }), sub: worker };
      case 'asked':
        return {
          main: what.toUser
            ? t('teams.history.askedYou', { question: what.question })
            : t('teams.history.askedLead', { question: what.question }),
          sub: worker,
        };
      case 'limitWait':
        return {
          main: what.until
            ? t('teams.history.limitWait', {
                window: windowWord(what.window, t),
                time: when.clock(what.until),
              })
            : t('teams.history.limitWaitNoTime', { window: windowWord(what.window, t) }),
          sub: worker,
        };
      case 'messaged':
        return { main: what.text, sub: worker };
      case 'suggested':
        return {
          main: t('teamsDispatch.activity.suggested', {
            what: actionWords({ action: what.action }, team, t),
          }),
          sub: cardWord(what.suggestion),
        };
      case 'rerouted':
        return {
          main: reroutedWords(entry, team, t),
          sub: stepWord(what.step, { role: entry.role }, team, t),
        };
      case 'unpinned':
        return { main: t('teamsDispatch.activity.unpinned', { name: what.worker.name }), sub: '' };
      case 'crossReviewed':
      case 'escalated':
      case 'merged':
      case 'mergeStopped':
        return { main: flowActivityWords(what, t), sub: worker };
      default:
        return { main: t(`teams.history.${what.kind}` as 'teams.history.accepted'), sub: worker };
    }
  };
  const latest = events.at(-1);
  return (
    <section className={styles.history} aria-labelledby={titleId}>
      <h3 id={titleId} className={styles.sectionTitle}>
        {t('teams.history.title')}
      </h3>
      {isPartial && <p className={styles.partial}>{t('teams.history.partial')}</p>}
      <ol className={styles.events} {...motion.listProps}>
        {motion.entries.map((entry) => {
          const event = entry.item;
          const said = words(event);
          return (
            <li
              key={entry.key}
              {...motion.rowProps(entry)}
              className={styles.event}
              data-tone={toneOf(event)}
              data-latest={(event === latest && isRunning(job.state)) || undefined}
            >
              <time className={styles.eventTime} dateTime={event.at}>
                {when.clock(event.at)}
              </time>
              <span className={styles.eventDot} aria-hidden="true" />
              <div>
                <p className={styles.eventMain}>{said.main}</p>
                {said.sub && <p className={styles.eventSub}>{said.sub}</p>}
              </div>
            </li>
          );
        })}
      </ol>
    </section>
  );
}
