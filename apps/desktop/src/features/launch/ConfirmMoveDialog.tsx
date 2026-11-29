import { FolderInput } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';

export interface ConfirmMoveDialogProps {
  isOpen: boolean;
  /** Accounts the running background service stops; null for a service of another version. */
  accounts: number | null;
  onConfirm: () => void;
  onCancel: () => void;
}

/**
 * The question moving from inside the app asks, for a blocked launch: the move stops a
 * background service that runs accounts, which the shell counted since nothing here connects.
 */
export function ConfirmMoveDialog({
  isOpen,
  accounts,
  onConfirm,
  onCancel,
}: ConfirmMoveDialogProps) {
  const { t } = useTranslation();
  return (
    <AlertDialog
      isOpen={isOpen}
      onOpenChange={(open) => {
        if (!open) onCancel();
      }}
      icon={<FolderInput />}
      title={t('appLocation.confirmTitle')}
      actions={(close) => (
        <>
          <Button onPress={close} autoFocus>
            {t('common.cancel')}
          </Button>
          <Button variant="primary" onPress={onConfirm}>
            {t('appLocation.confirm')}
          </Button>
        </>
      )}
    >
      <p>{t('appLocation.confirmBody')}</p>
      <p>
        {accounts === null
          ? t('launchBlocked.confirmOtherVersion')
          : t('appUpdate.confirmRunning', { count: accounts })}
      </p>
    </AlertDialog>
  );
}
