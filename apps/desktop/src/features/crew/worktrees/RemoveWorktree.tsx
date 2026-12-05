import { Trash2 } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useRemoveCrewWorktree } from '@/ipc/crewOpsMutations';
import { toApiError } from '@/ipc/errors';
import type { ApiError, CrewWorktreeEntry } from '@/ipc/types';
import { tildePath } from '@/lib/paths';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import { showToast } from '@/ui/Toast';
import { refusalReason } from '../useRefusal';
import styles from './Worktrees.module.css';
import { holdsUnmerged, worktreeName } from './worktreeModel';

/** Why it stayed: in plain words where the daemon names a reason, else as any error. */
function Refused({ error }: { error: ApiError }) {
  const { t } = useTranslation();
  const reason = refusalReason(error);
  const title = t('crewPanels.worktrees.notRemoved');
  // The daemon keeps whatever it cannot save; its own words say which, under the details.
  if (reason === 'not_now') {
    const details = { code: error.code, message: error.message };
    return (
      <div role="alert">
        <InlineError title={title} hint={t('crewPanels.worktrees.stays')} details={details} />
      </div>
    );
  }
  if (!reason) return <ErrorNotice error={error} title={title} />;
  return (
    <p className={styles.refused} role="alert">
      {t(`crew.refused.${reason}`)}
    </p>
  );
}

/** Asked first; work that is not merged is said so, and removed only on a second word for it. */
export function RemoveWorktree({
  project,
  entry,
  onClose,
}: {
  project: string;
  entry: CrewWorktreeEntry;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const remove = useRemoveCrewWorktree();
  const [refusal, setRefusal] = useState<ApiError | null>(null);
  const reason = refusal ? refusalReason(refusal) : null;
  // The daemon may know of unmerged work the list did not.
  const isUnmerged = holdsUnmerged(entry) || reason === 'unmerged';
  const name = worktreeName(entry);
  const confirm = () => {
    setRefusal(null);
    remove.mutate(
      { project, path: entry.path, ...(isUnmerged ? { unmerged: true } : {}) },
      {
        onSuccess: () => {
          showToast({ title: t('crewPanels.worktrees.removed', { name }), tone: 'success' });
          onClose();
        },
        onError: (error) => setRefusal(toApiError(error)),
      },
    );
  };
  return (
    <AlertDialog
      isOpen
      onOpenChange={(isOpen) => {
        if (!isOpen) onClose();
      }}
      tone="danger"
      icon={<Trash2 />}
      title={t('crewPanels.worktrees.removeAsk')}
      isDismissable={!remove.isPending}
      actions={(close) => (
        <>
          <Button autoFocus onPress={close} isDisabled={remove.isPending}>
            {t('common.cancel')}
          </Button>
          <Button
            variant="destructive"
            isPending={remove.isPending}
            isDisabled={reason === 'active'}
            onPress={confirm}
          >
            {t(isUnmerged ? 'crewPanels.worktrees.removeAnyway' : 'crewPanels.worktrees.remove')}
          </Button>
        </>
      )}
    >
      <p className={styles.removing}>
        <strong>{name}</strong>
        <code>{tildePath(entry.path)}</code>
      </p>
      <p>
        {t(isUnmerged ? 'crewPanels.worktrees.unmergedBody' : 'crewPanels.worktrees.removeBody')}
      </p>
      {refusal && <Refused error={refusal} />}
    </AlertDialog>
  );
}
