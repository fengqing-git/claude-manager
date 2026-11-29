import { TriangleAlert } from 'lucide-react';
import { useEffect, useState } from 'react';
import { Dialog, Heading, Modal, ModalOverlay } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { accountOf } from '@/features/team/collaborator';
import { toApiError } from '@/ipc/errors';
import { useTeamJobAction } from '@/ipc/mutations';
import { useTeamReport } from '@/ipc/queries';
import type { TeamJob } from '@/ipc/types';
import { Checkbox } from '@/ui/Checkbox';
import { ChatButton } from '../kit/ChatButton';
import dialogStyles from '../kit/ConfirmDialog.module.css';
import { ICON_SM } from '../kit/icons';
import styles from './CleanDialog.module.css';

/**
 * Removes a task's worktree, and its branch when asked. What would be lost is said before it is:
 * changes never committed, and a branch the leader's current branch does not hold.
 */
export function CleanDialog({
  job,
  helperName,
  isOpen,
  onOpenChange,
}: {
  job: TeamJob;
  helperName: string;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
}) {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const [deleteBranch, setDeleteBranch] = useState(false);
  // The daemon refused to delete a branch it found unmerged: ask once more, plainly.
  const [isUnmerged, setIsUnmerged] = useState(false);
  const report = useTeamReport(job.id, isOpen);
  const uncommitted = report.data?.uncommitted.length ?? 0;
  const clean = useTeamJobAction('team.clean', {
    onSuccess: () => onOpenChange(false),
    onError: (error, variables) => {
      if (
        toApiError(error).code === 'invalid_request' &&
        variables.deleteBranch &&
        !variables.force
      ) {
        setIsUnmerged(true);
        return;
      }
      showError(error, { instanceId: accountOf(job) });
    },
  });

  useEffect(() => {
    if (!isOpen) {
      setDeleteBranch(false);
      setIsUnmerged(false);
    }
  }, [isOpen]);

  // Losing work takes a second, deliberate yes: uncommitted changes, or an unmerged branch.
  const needsForce = uncommitted > 0 || isUnmerged;
  const confirm = needsForce
    ? t(isUnmerged ? 'team.clean.forceBranch' : 'team.clean.forceChanges')
    : t('team.clean.confirm');
  return (
    <ModalOverlay
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      isDismissable
      className={dialogStyles.overlay}
    >
      <Modal className={dialogStyles.frame}>
        <Dialog role="alertdialog" className={dialogStyles.dialog}>
          {({ close }) => (
            <>
              <Heading slot="title" className={dialogStyles.title}>
                {t('team.clean.title', { title: job.title })}
              </Heading>
              <p className={dialogStyles.body}>
                {t('team.clean.body', { helper: helperName, branch: job.branch })}
              </p>
              <Checkbox
                className={styles.option}
                isSelected={deleteBranch}
                isDisabled={clean.isPending}
                onChange={(next) => {
                  setDeleteBranch(next);
                  setIsUnmerged(false);
                }}
                description={t('team.clean.deleteBranchHint')}
              >
                {t('team.clean.deleteBranch', { branch: job.branch })}
              </Checkbox>
              {uncommitted > 0 && (
                <p className={styles.warning} role="alert">
                  <TriangleAlert {...ICON_SM} />
                  {t('team.clean.uncommitted', { count: uncommitted })}
                </p>
              )}
              {uncommitted > 0 && deleteBranch && !isUnmerged && (
                <p className={styles.warning}>
                  <TriangleAlert {...ICON_SM} />
                  {t('team.clean.branchCaution', { branch: job.branch })}
                </p>
              )}
              {isUnmerged && (
                <p className={styles.warning} role="alert">
                  <TriangleAlert {...ICON_SM} />
                  {t('team.clean.unmerged', { branch: job.branch })}
                </p>
              )}
              <div className={dialogStyles.actions}>
                <ChatButton onPress={close} autoFocus>
                  {t('common.cancel')}
                </ChatButton>
                <ChatButton
                  variant={needsForce ? 'danger' : 'primary'}
                  isPending={clean.isPending}
                  isDisabled={report.isPending}
                  onPress={() => clean.mutate({ job: job.id, deleteBranch, force: needsForce })}
                >
                  {confirm}
                </ChatButton>
              </div>
            </>
          )}
        </Dialog>
      </Modal>
    </ModalOverlay>
  );
}
