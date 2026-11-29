import { CirclePause } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import type { TeamMemberName, TeamRole, TeamWorkerView } from '@/ipc/types';
import { Banner } from '@/ui/Banner';
import { Button } from '@/ui/Button';
import { viewOf, workerKey } from '../model/workers';
import { useHoldWorker } from '../useTeamsMutations';
import { useTeamsNav } from '../useTeamsNav';
import styles from './HeldNotice.module.css';
import { roleName } from './roleName';

/**
 * The role's members when every one of them is paused (`teams.holdWorker`), so its tasks wait
 * for the person: none when one can still work, or the role has nobody.
 */
export function heldMembers(
  role: TeamRole | undefined,
  workers: readonly TeamWorkerView[] | undefined,
): TeamMemberName[] {
  const members = role?.members ?? [];
  const isHeld = (member: TeamRole['members'][number]) =>
    viewOf(workers, workerKey(member.worker))?.state === 'held';
  if (members.length === 0 || !members.every(isHeld)) return [];
  return members.map((member) => ({ worker: member.worker, name: member.name }));
}

/**
 * Tasks wait because the members who could take them are paused: who to resume, or that the
 * role needs another member, with the way to do either. `held` is the one member to resume,
 * or null when there are several.
 */
export function HeldNotice({
  role,
  held,
  variant,
}: {
  role: TeamRole | undefined;
  held: TeamMemberName | null;
  variant: 'task' | 'lane';
}) {
  const { t } = useTranslation();
  const go = useTeamsNav();
  const hold = useHoldWorker();
  const showError = useErrorToast();
  const name = role ? roleName(role, t) : '';
  const resume = held && (
    <Button
      size={variant === 'lane' ? 'small' : undefined}
      variant="primary"
      isPending={hold.isPending}
      onPress={() =>
        hold.mutate(
          { worker: held.worker, isHeld: false },
          { onError: (error) => showError(error) },
        )
      }
    >
      {t('teams.held.resume', { name: held.name })}
    </Button>
  );
  const toRole = role && (
    <Button
      size={variant === 'lane' ? 'small' : undefined}
      onPress={() => go({ tab: 'settings', section: 'roles', role: role.id, job: undefined })}
    >
      {t('teams.held.toRole')}
    </Button>
  );
  if (variant === 'lane') {
    return (
      <div className={styles.lane} role="status">
        <p className={styles.laneText}>
          <CirclePause size={14} strokeWidth={2} aria-hidden="true" className={styles.laneIcon} />
          {held ? t('teams.held.laneOne', { name: held.name }) : t('teams.held.laneAll')}
        </p>
        <div className={styles.laneActions}>
          {toRole}
          {resume}
        </div>
      </div>
    );
  }
  return (
    <Banner
      tone="warn"
      icon={<CirclePause />}
      actions={
        <>
          {toRole}
          {resume}
        </>
      }
    >
      {held
        ? t('teams.held.one', { name: held.name, role: name })
        : t('teams.held.anyone', { role: name })}
    </Banner>
  );
}
