import { X } from 'lucide-react';
import type { CSSProperties } from 'react';
import { useTranslation } from 'react-i18next';
import { QuestionCard } from '@/features/team/orders/QuestionCard';
import { useTeamJobs } from '@/ipc/queries';
import { useJobActivity, useJobHistory, useTeamGoals, useTeamHandoff } from '@/ipc/teamsQueries';
import type { Team } from '@/ipc/types';
import { EmptyState } from '@/ui/EmptyState';
import { IconButton } from '@/ui/IconButton';
import { JobStateChip, useStandingWord } from '../board/JobStateChip';
import { useOpenCards } from '../dispatch/useOpenCards';
import { roleWord } from '../dispatch/words';
import { FlowBlock } from '../integration/FlowBlock';
import { createdBy } from '../integration/flowModel';
import { LoadProblem } from '../LoadProblem';
import { cardStanding, standingTone } from '../model/standing';
import { HeldNotice } from '../roles/HeldNotice';
import { RoleAvatar } from '../roles/RoleAvatar';
import { roleInks } from '../roles/roleName';
import { useWhen } from '../words';
import { Executors } from './Executors';
import { HandoffPack } from './HandoffPack';
import { PlacementBlock } from './PlacementBlock';
import { TaskActions } from './TaskActions';
import styles from './TaskDetailView.module.css';
import { Timeline } from './Timeline';

/**
 * A task in the board's place: who does it and who did before, why it changed hands and who is
 * next, its handoff pack and what happened to it; the actions on it at the top.
 */
export function TaskDetailView({
  team,
  jobId,
  onClose,
}: {
  team: Team;
  jobId: string;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const { data: jobs, isPending, error: jobsError, refetch: rereadJobs } = useTeamJobs();
  const { data: goals } = useTeamGoals(team.id);
  const job = jobs?.find((one) => one.id === jobId);
  const { data: story } = useJobActivity(team.id, jobId, job?.createdAt);
  const { data: history } = useJobHistory(jobId, job !== undefined);
  const created = history?.entries.find((entry) => entry.kind === 'created');
  // Integration, review and debugging tasks are Claude Manager's own.
  const isOwn = createdBy(history?.entries) === 'check';
  const lead = isOwn
    ? t('teamsIntegration.speaker.check')
    : created?.kind === 'created'
      ? (created.lead?.name ?? null)
      : null;
  const handoff = useTeamHandoff(jobId, job !== undefined);
  const view = handoff.data;
  const isReading = !view && handoff.isPending;
  const open = useOpenCards(team.id);
  const standingWord = useStandingWord(open);

  if (!job) {
    if (isPending) return <TaskSkeleton label={t('teams.task.loading')} onClose={onClose} />;
    return (
      <div className={styles.detail}>
        <div className={styles.goneHead}>
          <IconButton label={t('common.close')} icon={<X />} onPress={onClose} />
        </div>
        <div className={styles.panel}>
          {!jobs && jobsError ? (
            <LoadProblem
              error={jobsError}
              title={t('teams.board.loadFailed')}
              onRetry={() => void rereadJobs()}
            />
          ) : (
            <EmptyState title={t('teams.task.gone')} description={t('teams.task.goneBody')} />
          )}
        </div>
      </div>
    );
  }

  const role = team.roles.find((one) => one.id === job.place?.role);
  const name = roleWord(team, job.place?.role, t);
  const goal = goals?.find((one) => one.id === job.place?.goal);
  const progress = job.place?.progress;
  const standing = cardStanding(job, open);
  const chip =
    progress && progress.total > 0 && standingTone(standing) === 'live'
      ? t('teams.task.chipStep', {
          standing: standingWord(job),
          step: Math.min(progress.done + 1, progress.total),
          total: progress.total,
        })
      : null;
  // Each fact keyed by what it is, never by its words: two can read the same.
  const facts: [kind: string, text: string][] = [];
  const addFact = (kind: string, text: string | null) => {
    if (text) facts.push([kind, text]);
  };
  addFact('role', name);
  addFact('goal', goal ? t('teams.task.goal', { title: goal.title }) : null);
  addFact(
    'dispatched',
    isOwn
      ? t('teamsIntegration.detail.byCheck', { time: when.clock(job.createdAt) })
      : lead
        ? t('teams.task.dispatchedBy', { name: lead, time: when.clock(job.createdAt) })
        : t('teams.task.dispatched', { time: when.clock(job.createdAt) }),
  );
  addFact('branch', job.branch ? t('teams.task.branch', { branch: job.branch }) : null);

  return (
    <div className={styles.detail}>
      <article
        className={styles.panel}
        style={roleInks(role) as CSSProperties}
        aria-labelledby="teams-task-title"
      >
        <header className={styles.head}>
          {role && <RoleAvatar team={team.id} role={role} size="xlarge" />}
          <div className={styles.headText}>
            <div className={styles.titleLine}>
              <h2 id="teams-task-title" className={styles.title} tabIndex={-1}>
                {job.title}
              </h2>
              {chip ? (
                <span className={styles.stepChip} data-tone="live">
                  <span className={styles.liveDot} data-live aria-hidden="true" />
                  {chip}
                </span>
              ) : (
                <JobStateChip job={job} />
              )}
            </div>
            <ul className={styles.facts}>
              {facts.map(([kind, fact]) => (
                <li key={kind} className={styles.fact}>
                  {fact}
                </li>
              ))}
            </ul>
          </div>
          <TaskActions job={job} team={team} />
          <IconButton
            label={t('common.close')}
            icon={<X />}
            onPress={onClose}
            className={styles.close}
          />
        </header>
        {job.state === 'waiting_answer' && job.question && (
          <div className={styles.question}>
            <QuestionCard job={job} helperName={job.helperName} />
          </div>
        )}
        {job.state === 'queued' &&
          job.waiting?.reason === 'worker_resting' &&
          job.waiting.rest === 'held' && (
            <div className={styles.question}>
              <HeldNotice role={role} held={job.waiting.worker ?? null} variant="task" />
            </div>
          )}
        {job.place?.team && !job.place.isLegacy && <PlacementBlock job={job} team={team} />}
        {job.place?.team && !job.place.isLegacy && (
          <FlowBlock job={job} team={team} history={history?.entries} />
        )}
        {!view && handoff.error ? (
          <div className={styles.handoffProblem}>
            <LoadProblem
              error={handoff.error}
              title={t('teams.task.handoffFailed')}
              onRetry={() => void handoff.refetch()}
              isCompact
            />
          </div>
        ) : (
          <Executors view={view} job={job} isReading={isReading} />
        )}
        <div className={styles.columns}>
          <HandoffPack handoff={view?.handoff} job={job} isReading={isReading} />
          <Timeline
            job={job}
            team={team}
            view={view}
            activity={story?.entries}
            lead={lead}
            isPartial={story?.isComplete === false}
          />
        </div>
      </article>
    </div>
  );
}

/** The sheet's shape while the task is read for the first time: its head, its hands, its pack. */
function TaskSkeleton({ label, onClose }: { label: string; onClose: () => void }) {
  const { t } = useTranslation();
  return (
    <div className={styles.detail}>
      <div className={styles.panel}>
        <div className={styles.head}>
          <div className={styles.skeleton} role="status" aria-label={label}>
            <span className={styles.skelAvatar} />
            <span className={styles.skelLines}>
              <span className={styles.skelLine} data-size="title" style={{ width: '62%' }} />
              <span className={styles.skelLine} style={{ width: '38%' }} />
            </span>
          </div>
          <IconButton
            label={t('common.close')}
            icon={<X />}
            onPress={onClose}
            className={styles.close}
          />
        </div>
        <div className={styles.skelWell} aria-hidden="true" />
      </div>
    </div>
  );
}
