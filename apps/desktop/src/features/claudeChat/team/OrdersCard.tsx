import { ArrowUpRight, CirclePause, ListPlus } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { CollaboratorFace } from '@/features/team/CollaboratorFace';
import { collaboratorOf } from '@/features/team/collaborator';
import { EligibleFaces } from '@/features/team/orders/EligibleFaces';
import {
  compareQueue,
  eligibilityOf,
  hasWorker,
  isOpenToAnyone,
  roundOf,
} from '@/features/team/orders/orderModel';
import { useSetFactory } from '@/features/team/orders/orderMutations';
import { useAnswered } from '@/features/team/question/answered';
import { asksOf, asksOwner } from '@/features/team/question/question';
import { useHostAgents, useInstances, useTeamJobs, useTeamSettings } from '@/ipc/queries';
import type { InstanceId, TeamJob, TeamJobState } from '@/ipc/types';
import type { ToolItem } from '../chatModel';
import { ChatButton } from '../kit/ChatButton';
import { DotsSpinner } from '../kit/DotsSpinner';
import { ICON_SM, ICON_XS } from '../kit/icons';
import { useJustReached } from './cardHooks';
import { type Asks, JobStateIcon, useStateWord } from './JobStateChip';
import styles from './OrdersCard.module.css';
import { QuestionBlock } from './QuestionBlock';
import { TaskLines, TaskLineView } from './TaskLineView';
import { TeamRefusal } from './TeamRefusal';
import { useTaskDetail } from './taskDetail';
import { newTasks } from './teamTools';
import { createdTasksOf, type TaskLine } from './toolResult';
import { useOpenTask, useTabLeader, useTaskLookup } from './useTaskLookup';

/** Rows shown before the rest fold behind 「顯示其餘 7 個」; rows that need someone always show. */
const SHOWN = 5;
/** Past this many rows, the list scrolls inside the card. */
const SCROLLS_PAST = 10;

/**
 * Where a task goes in the card: first what needs someone (an answer, a failure, changes, a
 * review), then what moves, then the queue in its own order, then what is over.
 */
const PLACES: Readonly<Record<TeamJobState, number>> = {
  waiting_answer: 0,
  failed: 1,
  changes_requested: 2,
  review: 3,
  starting: 4,
  working: 4,
  pausing: 4,
  paused: 5,
  queued: 6,
  done: 7,
  cancelled: 8,
};

const needsSomeone = (job: TeamJob) => PLACES[job.state] <= PLACES.review;

function cardOrder(a: TeamJob, b: TeamJob): number {
  const place = PLACES[a.state] - PLACES[b.state];
  if (place !== 0) return place;
  // The person's own questions before the main account's.
  const asks = Number(asksOf(a) === 'main') - Number(asksOf(b) === 'main');
  return asks || compareQueue(a, b);
}

/** Who works on it, or who may take it when it is restricted; nothing for anyone at all. */
function Who({ job }: { job: TeamJob }) {
  const { data: instances } = useInstances();
  const { data: agents } = useHostAgents();
  if (hasWorker(job)) {
    return <CollaboratorFace collaborator={collaboratorOf(job, instances, agents)} size="tiny" />;
  }
  const eligibility = eligibilityOf(job);
  return isOpenToAnyone(eligibility) ? null : <EligibleFaces eligibility={eligibility} />;
}

function LiveRow({ job, onOpen }: { job: TeamJob; onOpen: () => void }) {
  const detail = useTaskDetail();
  const isFresh = useJustReached(job.state, 'done');
  return (
    <TaskLineView
      title={job.title}
      state={job.state}
      asks={asksOf(job)}
      priority={job.priority}
      round={roundOf(job) - 1}
      who={<Who job={job} />}
      isRisky={job.risk === 'high'}
      isActive={job.reviewing}
      isFresh={isFresh}
      detail={detail(job)}
      onOpen={onOpen}
    />
  );
}

/** How the tasks stand now, in counts: 「1 個等你回答 · 2 個進行中 · 9 個待完成」. */
function Counts({ jobs }: { jobs: readonly TeamJob[] }) {
  const { t } = useTranslation();
  const word = useStateWord();
  const counts = new Map<string, { state: TeamJobState; asks?: Asks; count: number }>();
  for (const job of [...jobs].sort(cardOrder)) {
    const state = job.state;
    const asks = asksOf(job);
    const key = `${state}:${asks ?? ''}`;
    const entry = counts.get(key) ?? { state, asks, count: 0 };
    counts.set(key, { ...entry, count: entry.count + 1 });
  }
  return (
    <p className={styles.counts}>
      {[...counts].map(([key, { state, asks, count }]) => (
        <span key={key} className={styles.count}>
          <JobStateIcon state={state} asks={asks} size="glyph" />
          <span aria-hidden="true">
            {t('teamChat.orders.count', { count, state: word(state, asks) })}
          </span>
        </span>
      ))}
    </p>
  );
}

/** The main account's factory is paused: these wait until it runs, which one press does. */
function PausedLine({ leader }: { leader: InstanceId }) {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const { data: settings } = useTeamSettings(leader);
  const start = useSetFactory({ onError: (error) => showError(error) });
  if (!settings || settings.factoryRunning) return null;
  return (
    <div className={styles.paused} role="note">
      <CirclePause {...ICON_SM} aria-hidden="true" />
      <span>{t('teamChat.orders.factoryPaused')}</span>
      <ChatButton
        size="small"
        isPending={start.isPending}
        onPress={() => start.mutate({ instance: leader, running: true })}
      >
        {t('teamChat.orders.start')}
      </ChatButton>
    </div>
  );
}

/**
 * Tasks the main account added to its queue in one call: 「已建立 12 個任務」, how they stand
 * now, what needs someone first and the queue after it, the rest a press away, each opening
 * on the 協作 page. A question for the person waits under the list until it is answered.
 */
export function OrdersCard({ tabId, tool }: { tabId: string; tool: ToolItem }) {
  const { t } = useTranslation();
  const headId = useId();
  const listId = useId();
  const open = useOpenTask();
  const find = useTaskLookup(tabId);
  const leader = useTabLeader(tabId);
  const { data: jobs } = useTeamJobs();
  const [isAll, setIsAll] = useState(false);
  const answers = useAnswered((state) => state.answers);
  const asked = newTasks(tool.input);
  const answer = tool.state === 'done' ? createdTasksOf(tool.output) : null;
  const isRunning = tool.state === 'running';
  const isRefused = !isRunning && !answer;
  const lines: TaskLine[] = answer?.tasks ?? [];
  const found = lines.map((line) => ({ line, job: line.job ? find(line.job) : undefined }));
  const live = found.flatMap((row) => (row.job ? [row.job] : [])).sort(cardOrder);
  const gone = found.flatMap((row) => (row.job ? [] : [row.line]));
  const goneCount = jobs ? gone.length : 0;
  const total = isRunning ? asked.length : lines.length;
  const folded = Math.min(total, Math.max(SHOWN, live.filter(needsSomeone).length));
  const shownCount = isAll ? total : folded;
  const hidden = total - folded;
  const questions = live.filter((job) => asksOwner(job) || answers[job.id] !== undefined);
  const head = isRunning
    ? t('teamChat.orders.adding', { count: asked.length })
    : isRefused
      ? t('teamChat.orders.refused')
      : t('teamChat.orders.added', { count: lines.length });
  if (isRefused) {
    return (
      <article className={styles.card} aria-labelledby={headId} data-state="refused">
        <TeamRefusal item={tool} headId={headId} title={head} />
      </article>
    );
  }
  return (
    <article className={styles.card} aria-labelledby={headId} data-state={tool.state}>
      <div className={styles.head}>
        <span className={styles.icon} aria-hidden="true">
          {isRunning ? <DotsSpinner isSmall /> : <ListPlus {...ICON_SM} />}
        </span>
        <span id={headId} className={styles.title}>
          {head}
        </span>
        {lines.length > 0 && (
          <ChatButton size="small" variant="ghost" onPress={() => open()}>
            <span className={styles.openWords}>{t('teamChat.orders.openBoard')}</span>
            <ArrowUpRight {...ICON_XS} />
          </ChatButton>
        )}
      </div>
      {live.length > 0 && <Counts jobs={live} />}
      {total > 0 && (
        <div id={listId}>
          <TaskLines label={t('teamChat.orders.list')} isScrolling={isAll && total > SCROLLS_PAST}>
            {isRunning
              ? asked.slice(0, shownCount).map((task, index) => (
                  <TaskLineView
                    // biome-ignore lint/suspicious/noArrayIndexKey: titles asked for may repeat.
                    key={index}
                    title={task.title}
                    state={null}
                    priority={task.priority}
                  />
                ))
              : [
                  ...live.map((job) => (
                    <LiveRow key={job.id} job={job} onOpen={() => open(job.id)} />
                  )),
                  ...gone.map((line) => (
                    <TaskLineView
                      key={line.id}
                      title={line.title}
                      state={line.state}
                      priority={line.priority}
                    />
                  )),
                ].slice(0, shownCount)}
          </TaskLines>
        </div>
      )}
      {hidden > 0 ? (
        <button
          type="button"
          className={styles.more}
          aria-expanded={isAll}
          aria-controls={listId}
          onClick={() => setIsAll((all) => !all)}
        >
          {isAll ? t('teamChat.orders.showLess') : t('teamChat.orders.showRest', { count: hidden })}
        </button>
      ) : null}
      {goneCount > 0 && (
        <p className={styles.gone}>{t('teamChat.orders.gone', { count: goneCount })}</p>
      )}
      {questions.map((job) => (
        <QuestionBlock key={job.id} job={job} helperName={job.helperName} task={job.title} />
      ))}
      {leader && live.some((job) => job.state === 'queued') && <PausedLine leader={leader} />}
    </article>
  );
}
