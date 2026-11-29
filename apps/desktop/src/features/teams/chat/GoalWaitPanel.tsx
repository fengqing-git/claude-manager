import { CirclePause, Clock, FolderX, TimerOff, UserRoundX, UsersRound } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import type { TeamGoal } from '@/ipc/types';
import { LEAD_ROLE } from '../roles/roleName';
import { useHoldWorker, useOpenGoal } from '../useTeamsMutations';
import { useTeamsNav } from '../useTeamsNav';
import { useWhen } from '../words';
import styles from './GoalWaitPanel.module.css';
import { folderName, type GoalWait } from './goalWait';
import { TalkButton } from './TalkButton';

const ICONS: Record<GoalWait['kind'], ReactNode> = {
  engine: <CirclePause size={22} strokeWidth={1.75} />,
  folder: <FolderX size={22} strokeWidth={1.75} />,
  notReady: <TimerOff size={22} strokeWidth={1.75} />,
  held: <CirclePause size={22} strokeWidth={1.75} />,
  until: <Clock size={22} strokeWidth={1.75} />,
  member: <UserRoundX size={22} strokeWidth={1.75} />,
  nobody: <UsersRound size={22} strokeWidth={1.75} />,
};

/**
 * In the conversation's place while a goal waits for 監工: why, in the person's words, and what
 * they can do about it. Each case is the daemon's own (`TeamGoal.waiting`).
 */
export function GoalWaitPanel({ goal, wait }: { goal: TeamGoal; wait: GoalWait }) {
  const { t } = useTranslation();
  const when = useWhen();
  const go = useTeamsNav();
  const showError = useErrorToast();
  const open = useOpenGoal();
  const hold = useHoldWorker();
  const toLeadRole = (
    <TalkButton onPress={() => go({ tab: 'lineup', role: LEAD_ROLE })}>
      {t('teams.wait.leadRole')}
    </TalkButton>
  );
  const retry = (
    <TalkButton
      variant="primary"
      isPending={open.isPending}
      onPress={() => open.mutate({ goal: goal.id }, { onError: (error) => showError(error) })}
    >
      {t('teams.retry')}
    </TalkButton>
  );
  let title: string;
  let body: string;
  let actions: ReactNode = toLeadRole;
  switch (wait.kind) {
    case 'engine':
      title = t('teams.wait.engine.title');
      body = t('teams.wait.engine.body');
      actions = null;
      break;
    case 'folder': {
      const name = wait.lead?.name ?? t('teams.composer.lead');
      title = wait.folder
        ? t('teams.wait.folder.title', { folder: folderName(wait.folder), name })
        : t('teams.wait.folder.titleUnnamed', { name });
      body = t('teams.wait.folder.body');
      actions = (
        <>
          <TalkButton onPress={() => go({ file: 'folders' }, { push: true })}>
            {t('teams.wait.folder.open')}
          </TalkButton>
          {retry}
        </>
      );
      break;
    }
    case 'notReady':
      title = wait.lead
        ? t('teams.wait.notReady.title', { name: wait.lead.name })
        : t('teams.wait.notReady.titleUnnamed');
      body = t('teams.wait.notReady.body');
      actions = (
        <>
          {toLeadRole}
          {retry}
        </>
      );
      break;
    case 'held':
      title = t('teams.wait.held.title', { name: wait.lead.name });
      body = t('teams.wait.held.body', { name: wait.lead.name });
      actions = (
        <>
          {toLeadRole}
          <TalkButton
            variant="primary"
            isPending={hold.isPending}
            onPress={() =>
              hold.mutate(
                { worker: wait.lead.worker, isHeld: false },
                { onError: (error) => showError(error) },
              )
            }
          >
            {t('teams.held.resume', { name: wait.lead.name })}
          </TalkButton>
        </>
      );
      break;
    case 'until':
      title = t('teams.wait.until.title', { name: wait.lead.name });
      body = t('teams.wait.until.body', { time: when.clock(wait.until) });
      break;
    case 'member':
      title = t('teams.wait.member.title', { name: wait.lead.name });
      body = t('teams.wait.member.body', { name: wait.lead.name });
      break;
    case 'nobody':
      title = t('teams.wait.nobody.title');
      body = t('teams.wait.nobody.body');
      // Adding an account is the way forward here, not one choice among others.
      actions = (
        <TalkButton variant="primary" onPress={() => go({ tab: 'lineup', role: LEAD_ROLE })}>
          {t('teams.wait.leadRole')}
        </TalkButton>
      );
      break;
  }
  return (
    <div className={styles.wait} data-wait={wait.kind} role="status">
      <span className={styles.icon} aria-hidden="true">
        {ICONS[wait.kind]}
      </span>
      <h3 className={styles.title}>{title}</h3>
      <p className={styles.body}>{body}</p>
      {wait.kind === 'folder' && wait.folder && (
        <p className={styles.folder} title={wait.folder}>
          {wait.folder}
        </p>
      )}
      {actions && <div className={styles.actions}>{actions}</div>}
    </div>
  );
}
