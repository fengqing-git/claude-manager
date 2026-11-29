import { ArrowLeftRight, Pause, Play } from 'lucide-react';
import { useState } from 'react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { canPause, canResume } from '@/features/team/jobState';
import { isReassignable } from '@/features/team/orders/orderModel';
import { useTeamWorkers } from '@/ipc/teamsQueries';
import type { Team, TeamJob, TeamMember, TeamWorkerState } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { Menu, MenuItem, MenuSection } from '@/ui/Menu';
import { isEnded } from '../model/teamJobs';
import { jobWorkerKey, viewOf, workerKey } from '../model/workers';
import { MemberFace } from '../people/MemberFace';
import { useJobAction } from '../useTeamsMutations';
import { useTeamsNav } from '../useTeamsNav';
import { stateWord } from '../words';
import styles from './TaskDetailView.module.css';

/** Members the daemon won't hand a task to now (`team.reassign` with `to`). */
const UNABLE: ReadonlySet<TeamWorkerState> = new Set([
  'held',
  'signed_out',
  'five_hour_limit',
  'weekly_limit',
  'unavailable',
]);

/** What the person can do to a task from its detail: watch it, hand it on, pause, cancel. */
export function TaskActions({ job, team }: { job: TeamJob; team: Team }) {
  const { t } = useTranslation();
  const go = useTeamsNav();
  const showError = useErrorToast();
  const onError = (error: Error) => showError(error);
  const pause = useJobAction('team.pause', { onError });
  const resume = useJobAction('team.resume', { onError });
  const cancel = useJobAction('team.cancel', { onError });
  const reassign = useJobAction('team.reassign', { onError });
  const [isCancelling, setIsCancelling] = useState(false);
  const { data: workers } = useTeamWorkers();
  const current = jobWorkerKey(job);
  const others = (team.roles.find((role) => role.id === job.place?.role)?.members ?? []).filter(
    (member) => workerKey(member.worker) !== current,
  );
  // The daemon refuses a member that can't take it now: say why rather than offer it.
  const whyNot = (member: TeamMember): string | null => {
    const view = viewOf(workers, workerKey(member.worker));
    if (view && UNABLE.has(view.state)) return stateWord(view.state, t);
    if (member.running >= member.concurrency) return t('teams.task.reassignFull');
    return null;
  };
  const unable = others.filter((member) => whyNot(member) !== null).map((m) => workerKey(m.worker));
  const isOver = isEnded(job.state);
  return (
    <div className={styles.actions}>
      {current && (
        <Button
          variant="primary"
          icon={
            <span className={styles.liveDot} data-live={!isOver || undefined} aria-hidden="true" />
          }
          onPress={() => go({ who: current, job: undefined }, { push: true })}
        >
          {t('teams.task.watch')}
        </Button>
      )}
      {isReassignable(job) && others.length > 0 && (
        <MenuTrigger>
          <Button icon={<ArrowLeftRight />} isPending={reassign.isPending}>
            {t('teams.task.reassign')}
          </Button>
          <Menu
            aria-label={t('teams.task.reassignTo')}
            disabledKeys={unable}
            onAction={(key) => {
              const member = others.find((one) => workerKey(one.worker) === key);
              if (member) reassign.mutate({ job: job.id, to: member.worker });
            }}
          >
            <MenuSection title={t('teams.task.reassignTo')}>
              {others.map((member) => (
                <MenuItem
                  key={workerKey(member.worker)}
                  id={workerKey(member.worker)}
                  textValue={member.name}
                  icon={<MemberFace worker={member.worker} name={member.name} size="tiny" />}
                  detail={whyNot(member) ?? undefined}
                >
                  {member.name}
                </MenuItem>
              ))}
            </MenuSection>
          </Menu>
        </MenuTrigger>
      )}
      {canPause(job.state) && (
        <Button
          icon={<Pause />}
          isPending={pause.isPending}
          onPress={() => pause.mutate({ job: job.id })}
        >
          {t('teams.task.pause')}
        </Button>
      )}
      {canResume(job.state) && (
        <Button
          icon={<Play />}
          isPending={resume.isPending}
          onPress={() => resume.mutate({ job: job.id })}
        >
          {t('teams.task.resume')}
        </Button>
      )}
      {!isOver && !job.cancelling && (
        <Button tone="danger" onPress={() => setIsCancelling(true)}>
          {t('teams.task.cancel')}
        </Button>
      )}
      <AlertDialog
        isOpen={isCancelling}
        onOpenChange={setIsCancelling}
        tone="danger"
        title={t('teams.task.cancelTitle', { title: job.title })}
        actions={(close) => (
          <>
            <Button onPress={close}>{t('teams.task.keep')}</Button>
            <Button
              variant="destructive"
              onPress={() => {
                cancel.mutate({ job: job.id });
                close();
              }}
            >
              {t('teams.task.cancelConfirm')}
            </Button>
          </>
        )}
      >
        {t('teams.task.cancelBody')}
      </AlertDialog>
    </div>
  );
}
