import { useQueryClient } from '@tanstack/react-query';
import { FolderInput } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { settleLastPlace } from '@/app/lastPlace';
import { useOpenMoves } from '@/features/accounts/disk/useOpenMoves';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { saveHeldChats } from '@/features/terminal/chatHosting';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { queryKeys } from '@/ipc/queryKeys';
import type { ApiError } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import type { ModalProps } from '@/ui/Sheet';
import { useRunningAccounts } from './useAppUpdate';

/**
 * Moving the app into the Applications folder, where it can replace itself: the shell stops
 * every account, quits, moves the app and opens it from there. Copying takes a few seconds.
 */
export function MoveToApplicationsDialog({ isOpen, onOpenChange }: ModalProps) {
  const { t } = useTranslation();
  const host = useHost();
  const queryClient = useQueryClient();
  const running = useRunningAccounts();
  const moves = useOpenMoves();
  const [isMoving, setMoving] = useState(false);
  const [error, setError] = useState<ApiError | null>(null);

  const move = async () => {
    setError(null);
    setMoving(true);
    try {
      // Drafts and waiting messages go to their hosts first: moving stops the service.
      await saveHeldChats();
      // Opened from there, the app goes back to where the person is now.
      settleLastPlace();
      // In the app the shell quits before this resolves.
      await host.moveToApplications();
      void queryClient.invalidateQueries({ queryKey: queryKeys.appLocation });
      onOpenChange(false);
    } catch (failure) {
      setError(toApiError(failure));
    } finally {
      setMoving(false);
    }
  };

  return (
    <AlertDialog
      isOpen={isOpen}
      onOpenChange={(open) => {
        if (open || !isMoving) onOpenChange(open);
      }}
      icon={<FolderInput />}
      title={t('appLocation.confirmTitle')}
      actions={(close) => (
        <>
          <Button onPress={close} isDisabled={isMoving} autoFocus>
            {t('common.cancel')}
          </Button>
          <Button
            variant={error ? 'secondary' : 'primary'}
            isPending={isMoving}
            onPress={() => void move()}
          >
            {t('appLocation.confirm')}
          </Button>
        </>
      )}
    >
      <p>{t('appLocation.confirmBody')}</p>
      {running > 0 && <p>{t('appUpdate.confirmRunning', { count: running })}</p>}
      {moves > 0 && <p>{t('disks.move.callsOff', { count: moves })}</p>}
      {isMoving && <p role="status">{t('appLocation.moving')}</p>}
      {error && <ErrorNotice error={error} />}
    </AlertDialog>
  );
}
