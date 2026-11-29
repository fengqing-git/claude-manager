import type { TFunction } from 'i18next';
import { ArrowRight, Repeat2 } from 'lucide-react';
import { type CSSProperties, type ReactNode, useId } from 'react';
import { useTranslation } from 'react-i18next';
import { commandOf } from '@/features/accounts/accountStatus';
import { kindLabel } from '@/features/team/agentKind';
import { useSeenWhenVisible } from '@/features/team/attention/useSeenWhenVisible';
import { needsYouReason } from '@/features/team/boardModel';
import { CollaboratorFace } from '@/features/team/CollaboratorFace';
import { type Collaborator, collaboratorNamed, collaboratorOf } from '@/features/team/collaborator';
import { effortLabel } from '@/features/team/effortLabel';
import { isWorking } from '@/features/team/jobState';
import { JobLivePanel } from '@/features/team/live/JobLivePanel';
import { EligibleFaces } from '@/features/team/orders/EligibleFaces';
import { OrderStatus } from '@/features/team/orders/OrderStatus';
import { eligibilityOf, roundOf } from '@/features/team/orders/orderModel';
import { PriorityChip } from '@/features/team/orders/PriorityChip';
import { taskName } from '@/features/team/orders/taskTitle';
import { asksOf } from '@/features/team/question/question';
import { useHostAgents, useInstances } from '@/ipc/queries';
import type { TeamJob } from '@/ipc/types';
import { DotsSpinner } from '../kit/DotsSpinner';
import { ICON_XS } from '../kit/icons';
import { TaskRun } from '../tasks/TaskRun';
import { type TaskRunWords, useTaskRun } from '../tasks/useTaskRun';
import { Elapsed, useJustReached, useReveal, useStateAnnouncement } from './cardHooks';
import type { CardView } from './cardModel';
import { type ChipState, JobStateChip } from './JobStateChip';
import { LatestStep } from './LatestStep';
import { QuestionBlock } from './QuestionBlock';
import { ReviewButtons } from './ReviewButtons';
import { JobFacts, JobReport, TaskBrief } from './TeamCardParts';
import { TeamJobActions } from './TeamJobActions';
import styles from './TeamTaskCard.module.css';
import type { DelegateInput } from './teamTools';
import { useOpenTask } from './useTaskLookup';

/** A collaborator's face with a thin ring of its own color: an account's, or an agent's mark. */
function Face({ collaborator }: { collaborator: Collaborator }) {
  const hue =
    collaborator.kind === 'account' ? `var(--hue-${collaborator.view.instance.color})` : undefined;
  return (
    <span
      className={styles.face}
      style={hue ? ({ '--face-hue': hue } as CSSProperties) : undefined}
    >
      <CollaboratorFace collaborator={collaborator} />
    </span>
  );
}

/** What a collaborator is, after its name: `claude3`, or the kind of agent. */
function Detail({ collaborator }: { collaborator: Collaborator }) {
  const { t } = useTranslation();
  if (collaborator.kind === 'account') {
    return <span className={styles.command}>{commandOf(collaborator.view)}</span>;
  }
  if (collaborator.kind === 'agent' && collaborator.agent) {
    return <span className={styles.kindLabel}>{kindLabel(collaborator.agent, t)}</span>;
  }
  return null;
}

/** The effort in the words the 協作 page uses (「高」), not the model menu's. */
function localEffort(
  run: TaskRunWords | null,
  effort: string | null,
  t: TFunction,
): TaskRunWords | null {
  if (!run?.effort || !effort) return run;
  const word = effortLabel(effort, t);
  return {
    ...run,
    effort: word,
    short: `${run.model} · ${word}`,
    full: t('chat.tasks.runWithEffort', { model: run.model, effort: word }),
  };
}

/** The state the chip shows, also before there is a task to follow. */
function chipOf(view: CardView, job: TeamJob | null): ChipState {
  if (job) return job.state;
  if (view.kind === 'refused') return 'refused';
  return view.kind === 'sending' || view.kind === 'waiting' ? 'starting' : 'unknown';
}

/**
 * One task for another account, wherever it shows: in the leader's conversation and on the
 * board. The helper's color runs down its edge; its state has a look of its own; under the
 * facts sits the one set of actions every place shares.
 */
export function JobCard({
  view,
  input,
  tabId = '',
  showLeader = false,
  actions,
}: {
  view: CardView;
  /** What the leader asked for, when the card stands in for the call that asked. */
  input: DelegateInput | null;
  /** The conversation whose model menu names the model; none on the board. */
  tabId?: string;
  /** The board shows who handed the task to whom. */
  showLeader?: boolean;
  /** More ways to go somewhere, beside the shared actions. */
  actions?: ReactNode;
}) {
  const { t } = useTranslation();
  const titleId = useId();
  const openTask = useOpenTask();
  const { data: instances } = useInstances();
  const { data: agents } = useHostAgents();
  const job = view.kind === 'job' ? view.job : null;
  const reply = 'reply' in view ? view.reply : null;
  const helper = job
    ? collaboratorOf(job, instances, agents)
    : collaboratorNamed(input?.account ?? '', instances, agents);
  const leaderView =
    job && showLeader
      ? instances?.find((candidate) => candidate.instance.id === job.leader)
      : undefined;
  const helperName = helper.name || t('team.card.untitled');
  const title = job?.title || input?.title || t('team.card.untitled');
  const effort = job?.effort ?? input?.effort ?? null;
  const run = localEffort(
    useTaskRun(tabId)({ model: job?.model ?? input?.model ?? null, effort }),
    effort,
    t,
  );
  const { element, cardRef, isFlashing } = useReveal(reply?.job ?? null);
  const isFresh = useJustReached(job?.state ?? null, 'done');
  useSeenWhenVisible(element, { id: job?.id ?? '', state: job?.state ?? 'starting' });

  const chip = chipOf(view, job);
  // A task still in the queue has no one on it yet: who may take it stands in for the worker.
  const isUnassigned = job !== null && !job.helper && !job.agent;
  const round = job ? roundOf(job) : 0;
  const announcement = useStateAnnouncement(
    job?.state ?? null,
    t('team.card.announce', {
      helper: helperName,
      title,
      state: job ? t(`team.state.${job.state}`) : '',
    }),
  );
  const note =
    view.kind === 'refused'
      ? view.reason
      : view.kind === 'unreadable'
        ? t('team.card.unreadable')
        : view.kind === 'cleared'
          ? t('team.card.cleared')
          : (job?.note ?? null);
  const step = job && isWorking(job.state) ? job.step : null;
  const hue =
    helper.kind === 'account'
      ? ({ '--accent-hue': `var(--hue-${helper.view.instance.color})` } as CSSProperties)
      : undefined;

  return (
    <article
      ref={cardRef}
      className={styles.card}
      style={hue}
      data-state={chip}
      data-fresh={isFresh || undefined}
      data-flash={isFlashing || undefined}
      aria-labelledby={titleId}
      // The log around the card would read every tick of the clock; the status below speaks.
      aria-live="off"
      tabIndex={-1}
    >
      <div className={styles.head}>
        {leaderView && (
          <span
            className={styles.flow}
            role="img"
            aria-label={t('team.board.flow', {
              leader: leaderView.instance.name,
              helper: helperName,
            })}
          >
            <Face
              collaborator={{
                kind: 'account',
                key: leaderView.instance.id,
                name: leaderView.instance.name,
                view: leaderView,
              }}
            />
            <ArrowRight {...ICON_XS} aria-hidden="true" />
          </span>
        )}
        {isUnassigned ? (
          <span className={styles.helper}>
            <EligibleFaces eligibility={eligibilityOf(job)} withNames />
          </span>
        ) : (
          <>
            <Face collaborator={helper} />
            <span className={styles.helper}>{helperName}</span>
            <Detail collaborator={helper} />
          </>
        )}
        <span className={styles.spacer} />
        <JobStateChip
          state={chip}
          asks={job ? asksOf(job) : undefined}
          isFresh={isFresh}
          isActive={job?.reviewing}
          label={
            view.kind === 'refused'
              ? t('team.card.refused')
              : job?.cancelling
                ? t('teamOrders.detail.cancelling')
                : undefined
          }
        />
        {job && <Elapsed job={job} />}
      </div>
      <p className={styles.title}>
        <span id={titleId} className="visually-hidden">
          {t('team.card.label', { helper: helperName, title })}
        </span>
        {job ? (
          // The title leads to the task on the 協作 page, as a task's name does everywhere.
          <button
            type="button"
            className={styles.titleLink}
            aria-label={t('teamChat.task.open', { task: taskName(t, title) })}
            onClick={() => openTask(job.id)}
          >
            {title}
          </button>
        ) : (
          <span aria-hidden="true">{title}</span>
        )}
      </p>
      {(run || (job && (job.priority !== 'normal' || round > 1))) && (
        <p className={styles.meta}>
          {job && job.priority !== 'normal' && <PriorityChip priority={job.priority} />}
          {round > 1 && (
            <span className={styles.round}>
              <Repeat2 aria-hidden="true" />
              {t('teamChat.task.round', { round })}
            </span>
          )}
          {run && <TaskRun run={run} className={styles.run} />}
        </p>
      )}
      {view.kind === 'sending' && (
        <p className={styles.step}>
          <DotsSpinner isSmall />
          <span>{t('team.card.handingOver', { helper: helperName })}</span>
        </p>
      )}
      {step && <LatestStep step={step} />}
      {job && <OrderStatus job={job} needs={needsYouReason(job)} />}
      {job && <QuestionBlock job={job} helperName={helperName} />}
      {note && (
        <p className={styles.note} data-tone={chip}>
          {note}
        </p>
      )}
      {job?.state === 'done' && job.summary && <JobReport summary={job.summary} />}
      {(job || reply) && (
        <JobFacts branch={job?.branch ?? reply?.branch ?? ''} changedFiles={job?.changedFiles} />
      )}
      {input && <TaskBrief task={input.task} />}
      {job && <JobLivePanel job={job} />}
      {job && (
        <TeamJobActions
          job={job}
          title={title}
          collaborator={helper}
          card={element}
          lead={<ReviewButtons job={job} />}
        >
          {actions}
        </TeamJobActions>
      )}
      <div className="visually-hidden" role="status">
        {announcement}
      </div>
    </article>
  );
}
