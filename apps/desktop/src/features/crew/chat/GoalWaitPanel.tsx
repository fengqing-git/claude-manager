import {
  CirclePause,
  Clock,
  FolderX,
  KeyRound,
  MemoryStick,
  MessagesSquare,
  TimerOff,
  UserRoundX,
  UsersRound,
} from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { useCrewProjects } from '@/ipc/crewQueries';
import type { CrewGoal, CrewGoalWaitReason } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { useGoalChange } from '../crewMutations';
import { isAccount, workerKey } from '../model/workers';
import { usePauseAll } from '../pause/usePauseAll';
import { GiveFolder } from '../project/GiveFolder';
import { EngineFixButton } from '../ui/EngineFixButton';
import { TalkButton } from '../ui/TalkButton';
import { useCrewNav } from '../useCrewNav';
import { useRefusal } from '../useRefusal';
import { useWhen } from '../useWhen';
import { useEngineOf } from '../useWorkers';
import styles from './GoalWaitPanel.module.css';
import { goalWaitDetail, goalWaitWords } from './goalWords';
import { useTakeOver } from './takeOver/useTakeOver';

const ICONS: Readonly<Record<CrewGoalWaitReason, ReactNode>> = {
  no_lead: <UsersRound />,
  seats_full: <Clock />,
  resting: <Clock />,
  signed_out: <UserRoundX />,
  needs_authorization: <KeyRound />,
  held: <CirclePause />,
  folder_not_shared: <FolderX />,
  claude_not_ready: <TimerOff />,
  unavailable: <UserRoundX />,
  paused: <CirclePause />,
  memory: <MemoryStick />,
  chats: <MessagesSquare />,
};

/** Reasons that only pass once the person, or another try, does something. */
const TRY_AGAIN: ReadonlySet<CrewGoalWaitReason> = new Set([
  'folder_not_shared',
  'claude_not_ready',
  'unavailable',
  'signed_out',
]);
const LINEUP: ReadonlySet<CrewGoalWaitReason> = new Set([
  'no_lead',
  'seats_full',
  'resting',
  'signed_out',
  'needs_authorization',
  'held',
  'unavailable',
]);

/**
 * In the conversation's place while a goal waits for 駕駛員: why, in the person's words, and what
 * they can do about it.
 */
export function GoalWaitPanel({ goal, onSettings }: { goal: CrewGoal; onSettings: () => void }) {
  const { t } = useTranslation();
  const { clock } = useWhen();
  const go = useCrewNav();
  const refuse = useRefusal();
  const open = useGoalChange('crew.openGoal');
  const anew = useTakeOver(goal);
  const { bytes } = useFormat();
  const pause = usePauseAll();
  const reason = goal.waiting?.reason ?? 'unavailable';
  const wider = goal.waiting?.wider;
  const isFolder = reason === 'folder_not_shared' && wider !== undefined;
  const detail = goalWaitDetail(goal.waiting, t);
  const worker = goal.waiting?.worker?.worker;
  const engineOf = useEngineOf();
  const { data: projects } = useCrewProjects();
  const card =
    worker &&
    projects
      ?.find((each) => each.id === goal.project)
      ?.members.find((each) => each.isLead && workerKey(each.worker) === workerKey(worker));
  // An account's sign-in, which the person gives right here.
  const signsIn =
    (reason === 'signed_out' || reason === 'needs_authorization') &&
    worker !== undefined &&
    isAccount(worker);
  const again = () => open.mutate({ goal: goal.id }, { onError: refuse });
  // Claude Code that timed out on a conversation may never take it up: a new one gets round it.
  const canStartAnew =
    reason === 'claude_not_ready' &&
    goal.waiting?.why === 'timed_out' &&
    goal.session !== undefined;
  return (
    <div className={styles.wait} data-wait={reason} role="status">
      <span className={styles.icon} aria-hidden="true">
        {ICONS[reason]}
      </span>
      <h3 className={styles.title}>{goalWaitWords(goal.waiting, clock, t, pause.state?.plugin)}</h3>
      {detail && !isFolder && <p className={styles.body}>{detail}</p>}
      {canStartAnew && (
        <p className={styles.body}>
          {goal.record
            ? t('crew.goalWait.anewLarge', { size: bytes(goal.record.bytes) })
            : t('crew.goalWait.anew')}
        </p>
      )}
      {wider && <GiveFolder project={goal.project} wider={wider} />}
      <div className={styles.actions}>
        {LINEUP.has(reason) && (
          <TalkButton
            variant={reason === 'no_lead' ? 'primary' : 'card'}
            onPress={() => go({ tab: 'lineup' })}
          >
            {t('crew.goalWait.lineup')}
          </TalkButton>
        )}
        {reason === 'folder_not_shared' && !isFolder && (
          <TalkButton onPress={onSettings}>{t('crew.goalWait.folders')}</TalkButton>
        )}
        {reason === 'paused' && (
          <TalkButton variant="primary" onPress={pause.resume}>
            {t('crew.pause.pill.resume')}
          </TalkButton>
        )}
        {canStartAnew && (
          <TalkButton
            variant="primary"
            isPending={anew.isPending}
            isDisabled={open.isPending}
            onPress={() => anew.takeOver()}
          >
            {t('crew.anew.start')}
          </TalkButton>
        )}
        {TRY_AGAIN.has(reason) && !isFolder && (
          <TalkButton
            variant={signsIn || canStartAnew ? 'card' : 'primary'}
            isPending={open.isPending}
            isDisabled={anew.isPending}
            onPress={again}
          >
            {t(canStartAnew ? 'crew.goalWait.again' : 'crew.retry')}
          </TalkButton>
        )}
        {signsIn && (
          <EngineFixButton
            account={worker.account}
            engine={reason === 'needs_authorization' ? 'desktop' : engineOf(worker, card?.engine)}
            look="primary"
            onDone={again}
          />
        )}
      </div>
    </div>
  );
}
