import { SlidersHorizontal } from 'lucide-react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { Team } from '@/ipc/types';
import { joinedCjk } from '@/lib/format';
import { type ListMotionRowProps, useListMotion } from '@/lib/motion/useListMotion';
import { useFormat, useNow } from '@/lib/useFormat';
import type { OpenCards } from '../dispatch/cards';
import { isPlaceable, PlaceMenu } from '../dispatch/PlaceMenu';
import { PlacementBadges } from '../dispatch/PlacementBadges';
import { dispatchWait, placementBadges, reasonSentence, roleWord } from '../dispatch/words';
import { PlatformMark } from '../learning/PlatformMark';
import { taskPlatformWords } from '../learning/platforms';
import type { PlannedTask } from '../model/plan';
import { jobWorkerKey, refOfKey, type WorkerTone } from '../model/workers';
import { MemberFace } from '../people/MemberFace';
import { RoleAvatar } from '../roles/RoleAvatar';
import { useTeamsNav } from '../useTeamsNav';
import { useWhen } from '../words';
import styles from './PlanCard.module.css';
import { awaitedRoles, type PlanRowState, planTaskState } from './planRows';

/** How a row stands: as its task does, or 沒有派出 when 監工's call was refused. */
type RowState = PlanRowState | 'refused';

const NODE: Readonly<Record<RowState, 'run' | 'wait' | 'rest' | 'done' | 'fail' | 'self'>> = {
  refused: 'fail',
  self: 'self',
  decide: 'rest',
  running: 'run',
  needsYou: 'rest',
  paused: 'rest',
  quota: 'rest',
  review: 'done',
  done: 'done',
  failed: 'fail',
  queued: 'wait',
  planned: 'wait',
};

type ChipWord =
  | 'running'
  | 'needsYou'
  | 'paused'
  | 'waiting'
  | 'review'
  | 'done'
  | 'failed'
  | 'queued'
  | 'planned';

const CHIP: Readonly<Record<RowState, { tone: string; word: ChipWord }>> = {
  refused: { tone: 'fail', word: 'failed' },
  self: { tone: 'idle', word: 'planned' },
  decide: { tone: 'rest', word: 'needsYou' },
  running: { tone: 'run', word: 'running' },
  needsYou: { tone: 'rest', word: 'needsYou' },
  paused: { tone: 'rest', word: 'paused' },
  quota: { tone: 'rest', word: 'waiting' },
  review: { tone: 'done', word: 'review' },
  done: { tone: 'done', word: 'done' },
  failed: { tone: 'fail', word: 'failed' },
  queued: { tone: 'idle', word: 'queued' },
  planned: { tone: 'idle', word: 'planned' },
};

const FACE: Partial<Record<RowState, WorkerTone>> = {
  running: 'working',
  quota: 'waiting',
  paused: 'waiting',
};

/** What every row of one plan shares. */
export interface PlanRowContext {
  /** The whole plan's tasks in flow order, whatever group a row is in. */
  tasks: readonly PlannedTask[];
  team: Team;
  open: OpenCards;
  isRefused: boolean;
  /** Some row of the plan can be moved: each row keeps room for 安排. */
  hasPlaceColumn: boolean;
  /** A task's title by its id, among the team's tasks. */
  titleOf: (job: string) => string | undefined;
}

/** Rows down one line, the node line running from the first to the last. */
export function PlanRows({
  rows,
  context,
  labelledBy,
}: {
  rows: readonly PlannedTask[];
  context: PlanRowContext;
  labelledBy?: string;
}) {
  // Tasks the plan gains open into place; what it showed with first just stands.
  const motion = useListMotion(rows, (task) => task.key);
  return (
    <ol className={styles.rows} aria-labelledby={labelledBy} {...motion.listProps}>
      {motion.entries.map((entry) => (
        <PlanRow
          key={entry.key}
          task={entry.item}
          context={context}
          rowProps={motion.rowProps(entry)}
        />
      ))}
    </ol>
  );
}

function PlanRow({
  task,
  context,
  rowProps,
}: {
  task: PlannedTask;
  context: PlanRowContext;
  rowProps: ListMotionRowProps;
}) {
  const { t } = useTranslation();
  const go = useTeamsNav();
  const { tasks, team, open, isRefused, hasPlaceColumn, titleOf } = context;
  const words = useRowWords(team, open, titleOf);
  const role = team.roles.find((one) => one.id === task.role);
  const name = roleWord(team, task.role ?? undefined, t);
  const state: RowState = isRefused ? 'refused' : planTaskState(task, open);
  const chip = CHIP[state];
  const chipWord =
    state === 'self'
      ? t('teamsDispatch.plan.doItYourself')
      : state === 'refused'
        ? t('teamsDispatch.plan.refusedChip')
        : state === 'decide'
          ? t('teams.standing.decide')
          : t(`teams.talk.chip.${chip.word}`);
  const job = task.job;
  const key = job ? jobWorkerKey(job) : null;
  const sub = words(task, tasks, state);
  // 「等…完成後監工自己做」 already says who.
  const subLine = state === 'self' && sub ? sub : [name, sub].filter(Boolean).join(' · ');
  const placement = job?.place?.placement;
  // The chip and the line above already say 監工 does it, or what its card asks or asked.
  const isSaid = state === 'self' || state === 'decide' || placement?.step === 'needs_owner';
  const reason = isSaid ? null : reasonSentence(placement, team, t, titleOf);
  const badges = isSaid ? [] : placementBadges(placement, team, t);
  const platform = taskPlatformWords(task.platform ?? undefined, t);
  const label = [
    t('teams.talk.plan.rowLabel', { title: task.title, role: name, state: sub }),
    platform,
    reason,
  ]
    .filter(Boolean)
    .join(t('teamsDispatch.reason.join'));
  return (
    <li className={styles.row} data-state={state} {...rowProps}>
      <button
        type="button"
        className={styles.main}
        disabled={!job}
        aria-label={label}
        onClick={() => job && go({ job: job.id }, { push: true })}
      >
        <span className={styles.node} data-node={NODE[state]} aria-hidden="true" />
        {role ? (
          <RoleAvatar team={team.id} role={role} size="small" />
        ) : (
          <span className={styles.noRole} aria-hidden="true" />
        )}
        <span className={styles.text}>
          <span className={styles.taskTitle}>{task.title}</span>
          <span className={styles.sub} title={subLine}>
            {subLine}
          </span>
          {(reason || badges.length > 0 || platform) && (
            <span className={styles.reason}>
              <PlatformMark platform={task.platform ?? undefined} />
              <PlacementBadges badges={badges} />
              {reason && (
                <span className={styles.reasonText} title={reason}>
                  {reason}
                </span>
              )}
            </span>
          )}
        </span>
      </button>
      <span className={styles.side}>
        {job && key ? (
          <button
            type="button"
            className={styles.who}
            aria-label={t('teams.talk.plan.watch', { name: job.helperName })}
            onClick={() => go({ who: key }, { push: true })}
          >
            <MemberFace
              worker={refOfKey(key)}
              name={job.helperName}
              size="small"
              tone={FACE[state]}
              isFaint={state === 'paused'}
              className={styles.face}
            />
            <span className={styles.chip} data-tone={chip.tone}>
              {chipWord}
            </span>
          </button>
        ) : (
          <span className={styles.who} data-static>
            <span className={styles.chip} data-tone={chip.tone}>
              {chipWord}
            </span>
          </span>
        )}
        {job && isPlaceable(job, team) ? (
          <PlaceMenu job={job} team={team}>
            <Button
              className={styles.place}
              aria-label={t('teamsDispatch.place.label', { title: task.title })}
            >
              <SlidersHorizontal aria-hidden="true" />
            </Button>
          </PlaceMenu>
        ) : (
          hasPlaceColumn && <span className={styles.placeRoom} aria-hidden="true" />
        )}
      </span>
    </li>
  );
}

/** What a row says after its role: how long it has run, or what it waits for. */
function useRowWords(team: Team, open: OpenCards, titleOf: (job: string) => string | undefined) {
  const { t } = useTranslation();
  const when = useWhen();
  const format = useFormat();
  const now = useNow(30_000);
  /** 「等 程式設計 完成」: the roles of what a task waits for in the plan, else how many. */
  const after = (
    task: PlannedTask,
    tasks: readonly PlannedTask[],
    count: number,
    self: boolean,
  ) => {
    const roles = awaitedRoles(task, tasks)
      .filter((id): id is string => id !== null)
      .map((id) => roleWord(team, id, t));
    if (roles.length > 0) {
      const key = self ? 'teamsDispatch.plan.selfAfter' : 'teams.talk.plan.after';
      return joinedCjk(t(key, { roles: format.list(roles) }));
    }
    return self
      ? t('teamsDispatch.plan.selfAfterTasks', { count })
      : t('teams.talk.plan.afterTasks', { count });
  };
  return (task: PlannedTask, tasks: readonly PlannedTask[], state: RowState): string => {
    const job = task.job;
    switch (state) {
      case 'refused':
        return '';
      case 'running': {
        const since = job?.runStartedAt ?? job?.updatedAt;
        const minutes = since ? Math.floor((now - Date.parse(since)) / 60_000) : 0;
        return minutes < 1
          ? t('teams.talk.plan.justStarted')
          : t('teams.talk.plan.minutes', { count: minutes });
      }
      case 'self': {
        // What it waits for within the plan: 監工 does it once those are done.
        const pending = tasks.filter(
          (other) => task.after.includes(other.key) && other.job?.state !== 'done',
        );
        return pending.length > 0
          ? after(task, pending, pending.length, true)
          : t('teamsDispatch.plan.doItYourselfSub');
      }
      case 'decide':
        return t('teamsDispatch.wait.needsOwner');
      case 'queued': {
        const held = job ? dispatchWait(job, t, when.clock, open, titleOf) : null;
        if (held) return held;
        if (job?.waiting?.reason !== 'dependencies') return t('teams.talk.plan.busy');
        const count = job.waiting.jobs?.length ?? job.dependsOn?.length ?? 1;
        return after(task, tasks, count, false);
      }
      case 'quota': {
        const until = job?.waiting?.until;
        return until
          ? t('teams.talk.plan.quota', { time: when.clock(until) })
          : t('teams.talk.plan.quotaNoTime');
      }
      case 'needsYou':
        return t('teams.talk.plan.asksYou');
      case 'paused':
        return t('teams.talk.plan.pausedWords');
      case 'review':
        return t('teams.talk.plan.reviewWaits');
      case 'done':
        return job
          ? t('teams.talk.plan.endedAt', { time: when.clock(job.runEndedAt ?? job.updatedAt) })
          : '';
      case 'failed':
        return t('teams.talk.plan.failedWords');
      case 'planned':
        return t('teams.talk.plan.planned');
    }
  };
}
