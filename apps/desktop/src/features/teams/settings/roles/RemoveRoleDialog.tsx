import { Trash2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { roleName } from '@/features/teams/roles/roleName';
import { toApiError } from '@/ipc/errors';
import type { Team, TeamRole } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { useTeamChange } from '../teamMutations';

/**
 * Asks before a role goes. Its members only leave the role; finished tasks, branches and
 * conversations stay. A role with unfinished tasks is kept until they end or move.
 */
export function RemoveRoleDialog({
  team,
  role,
  unfinished,
  isOpen,
  onOpenChange,
  onRemoved,
}: {
  team: Team;
  role: TeamRole;
  unfinished: number;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  onRemoved: () => void;
}) {
  const { t } = useTranslation();
  const remove = useTeamChange('teams.removeRole', {
    onSuccess: () => {
      onOpenChange(false);
      onRemoved();
    },
  });
  const name = roleName(role, t);
  const isBlocked = unfinished > 0;
  return (
    <AlertDialog
      isOpen={isOpen}
      onOpenChange={(open) => {
        if (!open) remove.reset();
        onOpenChange(open);
      }}
      tone={isBlocked ? 'neutral' : 'danger'}
      icon={<Trash2 />}
      title={t(
        isBlocked ? 'teamsSettings.role.removeBlockedTitle' : 'teamsSettings.role.removeTitle',
        {
          name,
        },
      )}
      actions={(close) =>
        isBlocked ? (
          <Button variant="primary" onPress={close}>
            {t('common.done')}
          </Button>
        ) : (
          <>
            <Button onPress={close}>{t('common.cancel')}</Button>
            <Button
              variant="destructive"
              isPending={remove.isPending}
              onPress={() => remove.mutate({ team: team.id, role: role.id })}
            >
              {t('teamsSettings.role.removeConfirm')}
            </Button>
          </>
        )
      }
    >
      <p>
        {isBlocked
          ? t('teamsSettings.role.removeBlocked', { count: unfinished })
          : t('teamsSettings.role.removeBody', { count: role.members.length })}
      </p>
      {remove.error && (
        <ErrorNotice
          error={toApiError(remove.error)}
          title={t('teamsSettings.role.removeFailed')}
        />
      )}
    </AlertDialog>
  );
}
