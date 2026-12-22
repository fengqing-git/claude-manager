import { RotateCw } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isActive } from '@/features/accounts/accountStatus';
import { useOpenMoves } from '@/features/accounts/disk/useOpenMoves';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useInstances } from '@/ipc/queries';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { showToast } from '@/ui/Toast';

export interface RestartDaemonButtonProps {
  /** The button's text; `willAsk` while running accounts or moving sandboxes make it ask first. */
  label: (willAsk: boolean) => string;
}

/**
 * Restarts the background service: at once while no account runs and no sandbox moves, otherwise
 * after saying what stops. The app starts the new one itself, in its own login.
 */
export function RestartDaemonButton({ label }: RestartDaemonButtonProps) {
  const { t } = useTranslation();
  const client = useDaemon();
  const showError = useErrorToast();
  const { data: instances } = useInstances();
  const [isConfirming, setConfirming] = useState(false);
  const [isRestarting, setRestarting] = useState(false);
  const running = (instances ?? []).filter((view) => isActive(view.status.state)).length;
  const moves = useOpenMoves();
  const willAsk = running > 0 || moves > 0;

  const restart = async () => {
    setRestarting(true);
    try {
      await client.call('system.shutdown', { force: true });
      setConfirming(false);
      showToast({ title: t('settings.about.restarted'), tone: 'success' });
    } catch (error) {
      showError(error);
    } finally {
      setRestarting(false);
    }
  };

  return (
    <>
      <Button
        size="small"
        icon={<RotateCw />}
        isPending={isRestarting && !isConfirming}
        onPress={() => (willAsk ? setConfirming(true) : void restart())}
      >
        {label(willAsk)}
      </Button>
      <AlertDialog
        isOpen={isConfirming}
        onOpenChange={setConfirming}
        icon={<RotateCw />}
        title={t('settings.about.restartDaemonTitle')}
        actions={(close) => (
          <>
            <Button onPress={close} autoFocus>
              {t('common.cancel')}
            </Button>
            <Button variant="primary" isPending={isRestarting} onPress={() => void restart()}>
              {t('settings.about.restartDaemonConfirm')}
            </Button>
          </>
        )}
      >
        {(running > 0 || moves === 0) && (
          <p>{t('settings.about.restartDaemonBody', { count: running })}</p>
        )}
        {moves > 0 && <p>{t('disks.move.callsOff', { count: moves })}</p>}
      </AlertDialog>
    </>
  );
}
