import { RotateCw } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isActive } from '@/features/accounts/accountStatus';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useInstances } from '@/ipc/queries';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { showToast } from '@/ui/Toast';

export interface RestartDaemonButtonProps {
  /** The button's text; `willAsk` while running accounts make it ask first. */
  label: (willAsk: boolean) => string;
}

/**
 * Restarts the background service: at once while no account runs, otherwise after saying how
 * many accounts stop. The app starts the new one itself, in its own login.
 */
export function RestartDaemonButton({ label }: RestartDaemonButtonProps) {
  const { t } = useTranslation();
  const client = useDaemon();
  const showError = useErrorToast();
  const { data: instances } = useInstances();
  const [isConfirming, setConfirming] = useState(false);
  const [isRestarting, setRestarting] = useState(false);
  const running = (instances ?? []).filter((view) => isActive(view.status.state)).length;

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
        onPress={() => (running > 0 ? setConfirming(true) : void restart())}
      >
        {label(running > 0)}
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
        <p>{t('settings.about.restartDaemonBody', { count: running })}</p>
      </AlertDialog>
    </>
  );
}
